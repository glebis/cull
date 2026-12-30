//! Collection-scoped Session exports. The IPC supplies an asset ID and a
//! leaf name, never an arbitrary read/write path or any Capture One settings.
use super::{
    capture_pixels::{encode, Recipe, Sensor},
    capture_versions::{fetch, Versions},
    raw::SENSOR_RENDER_SLOT,
};
use crate::db_core::{
    db::Database,
    import::{hash_file_cancellable, is_module_raw_enabled},
};
use anyhow::{bail, ensure, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

fn original(
    db: &Database,
    collection: &str,
    image_id: &str,
) -> Result<(Versions, PathBuf, String)> {
    ensure!(is_module_raw_enabled(db), "RAW support is disabled");
    let v = fetch(db, collection, image_id)?;
    let conn = db.conn.lock();
    let mut query = conn.prepare(
        "SELECT f.path,i.sha256_hash FROM image_files f JOIN images i ON f.image_id=i.id
        WHERE f.image_id=?1 AND f.missing_at IS NULL AND f.library_member=1",
    )?;
    let list = query
        .query_map([image_id], |r| {
            Ok((
                PathBuf::from(r.get::<_, String>(0)?),
                r.get::<_, String>(1)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(query);
    drop(conn);
    let mut files = list.into_iter().filter(|(p, _)| {
        let Some(rel) = p.strip_prefix(&v.root).ok() else {
            return false;
        };
        (matches!(
            rel.iter().next().and_then(|s| s.to_str()),
            Some("Capture" | "Selects")
        ) || (!v.root.join("Capture").is_dir()
            && !rel
                .iter()
                .any(|q| q == "Trash" || q == "Output" || q == "CaptureOne")))
            && p.extension().is_some_and(|s| s.eq_ignore_ascii_case("raf"))
    });
    let (path, hash) = files
        .next()
        .context("Original RAF is unavailable in this Session")?;
    ensure!(
        files.next().is_none(),
        "Multiple matching RAW files in this Session"
    );
    ensure!(
        path.canonicalize()? == path && path.is_file(),
        "Original path changed"
    );
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        ensure!(
            path.metadata()?.st_flags() & 0x40000000 == 0,
            "Original is offline"
        );
    }
    Ok((v, path, hash))
}

/// Verify the Session's real active frame before accepting local brush edits.
/// Catalog thumbnail dimensions are not a mask or Heal coordinate system.
pub(crate) async fn active_frame(
    db: Database,
    collection: String,
    image_id: String,
) -> Result<[usize; 2], String> {
    let _slot = SENSOR_RENDER_SLOT.lock().await;
    tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        let (_, path, hash) = original(&db, &collection, &image_id)?;
        // One digest and two dimensions, no retained photos. Recheck the
        // actual Session path on repeated dry runs, then skip the demosaic.
        type Entry = (String, [usize; 2]);
        static LAST: parking_lot::Mutex<Option<Entry>> = parking_lot::Mutex::new(None);
        let prior = LAST
            .lock()
            .as_ref()
            .filter(|(key, _)| *key == hash)
            .map(|(_, size)| *size);
        if let Some(size) = prior {
            ensure!(
                hash_file_cancellable(&path, &|| false).map_err(anyhow::Error::msg)? == hash,
                "Original changed. Reimport to verify."
            );
            return Ok(size);
        }
        let frame = Sensor::read_for(&path, &hash, true)?.frame;
        let size = [frame.width, frame.height];
        *LAST.lock() = Some((hash, size));
        Ok(size)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inspection {
    recipe: String,
    area: [u32; 4],
}

#[tauri::command]
pub async fn capture_sensor(
    state: tauri::State<'_, crate::AppState>,
    collection: String,
    image_id: String,
    protect_highlights: Option<bool>,
    inspection: Option<Inspection>,
) -> Result<tauri::ipc::Response, String> {
    let db = state.db.clone();
    let _slot = SENSOR_RENDER_SLOT.lock().await;
    tauri::async_runtime::spawn_blocking(move || -> Result<_> {
        let (versions, path, hash) = original(&db, &collection, &image_id)?;
        let protected = protect_highlights.unwrap_or(false);
        if let Some(view) = inspection {
            let recipe = Recipe::read(&view.recipe)?;
            ensure!(protected == recipe.protected(), "RAW setting changed");
            let sensor = Sensor::read_for(&path, &hash, protected)?;
            let local = super::capture_masks::prepare(&versions, &recipe, sensor.frame)?;
            let result = sensor.detail(
                &recipe,
                local
                    .as_ref()
                    .map(|x| x as &dyn super::capture_pixels::Layer),
                view.area,
            )?;
            return Ok(tauri::ipc::Response::new(result));
        }
        let sensor = Sensor::read_for(&path, &hash, protected)?;
        Ok(tauri::ipc::Response::new(sensor.preview()?))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    name: String,
    format: String,
    quality: u8,
    destination: String,
}

impl Output {
    fn leaf(&self) -> Result<String> {
        let s = &self.name;
        ensure!(
            !s.is_empty()
                && s.len() <= 160
                && s.trim() == s
                && !s.starts_with('.')
                && !s.ends_with('.')
                && !s
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':')),
            "Use a file name without a path"
        );
        ensure!(
            matches!(self.format.as_str(), "tif" | "jpg") && (70..=100).contains(&self.quality),
            "Invalid format or quality"
        );
        Ok(format!("{}.{}", s, self.format))
    }
    fn target(&self, dir: &Path, root: &Path) -> Result<PathBuf> {
        let dir = dir.canonicalize()?;
        let protected = if matches!(
            root.file_name().and_then(|v| v.to_str()),
            Some("Capture" | "Selects")
        ) {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        ensure!(
            dir.is_dir() && !dir.starts_with(protected),
            "Choose a destination outside the Capture One Session"
        );
        let p = dir.join(self.leaf()?);
        match fs::symlink_metadata(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(p),
            Err(e) => Err(e.into()),
            Ok(_) => bail!("File exists. Choose a different name."),
        }
    }
}

#[cfg(target_os = "macos")]
fn space(dir: &Path, needed: u64) -> Result<()> {
    let dir = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes())?;
    let mut out = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: CString is alive for the call. Only access the initialized result on success.
    if unsafe { libc::statvfs(dir.as_ptr(), out.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let stat = unsafe { out.assume_init() };
    let free = (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64);
    ensure!(
        free >= needed + 512 * 1024 * 1024,
        "Not enough space to write safely. Choose a different volume."
    );
    Ok(())
}
#[cfg(not(target_os = "macos"))]
fn space(_: &Path, _: u64) -> Result<()> {
    bail!("Session export currently requires macOS and its sRGB profile")
}

fn publish(tmp: tempfile::NamedTempFile, target: &Path) -> Result<u64> {
    tmp.as_file().sync_all()?;
    let n = tmp.as_file().metadata()?.len();
    ensure!(n > 0, "Empty output");
    tmp.persist_noclobber(target)
        .map_err(|e| e.error)
        .context("Cannot create file without overwriting an existing copy")?;
    Ok(n)
}

fn export(
    db: &Database,
    collection: &str,
    image_id: &str,
    text: &str,
    output: Output,
    dir: &Path,
) -> Result<serde_json::Value> {
    let started = std::time::Instant::now();
    let recipe = Recipe::read(text)?;
    let (versions, path, hash) = original(db, collection, image_id)?;
    let target = output.target(dir, &versions.root)?;
    let dir = target.parent().context("No output folder")?;
    let profile = fs::read("/System/Library/ColorSync/Profiles/sRGB Profile.icc")
        .context("The system sRGB profile is unavailable")?;
    space(dir, 4 * 1024 * 1024)?;
    let mut file = tempfile::Builder::new()
        .prefix(".cull-render-")
        .tempfile_in(dir)?;
    let sensor = Sensor::read_for(&path, &hash, recipe.protected())?;
    let f = sensor.frame.crop(recipe.crop)?;
    let bytes = f.width as u64 * f.height as u64;
    // Bound the TIFF byte count and reserve a conservative allowance for JPEG.
    space(
        dir,
        bytes * (if output.format == "tif" { 6 } else { 5 }) + 4 * 1024 * 1024,
    )?;
    let local = super::capture_masks::prepare(&versions, &recipe, sensor.frame)?;
    let image = sensor.finish(
        &recipe,
        local
            .as_ref()
            .map(|x| x as &dyn super::capture_pixels::Layer),
    )?;
    drop(sensor);
    encode(
        file.as_file_mut(),
        &image,
        &output.format,
        output.quality,
        &profile,
    )?;
    drop(image);
    ensure!(
        path.canonicalize()? == path
            && hash_file_cancellable(&path, &|| false).map_err(anyhow::Error::msg)? == hash,
        "Original changed during export. No file was published."
    );
    ensure!(
        output.target(dir, &versions.root)? == target,
        "Output folder changed"
    );
    let n = publish(file, &target)?;
    Ok(
        serde_json::json!({"path":target,"width":f.width,"height":f.height,"bytes":n,
        "milliseconds":started.elapsed().as_millis() as u64}),
    )
}

#[tauri::command]
pub async fn export_capture_draft(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    collection: String,
    image_id: String,
    recipe: String,
    output: Output,
) -> Result<Option<serde_json::Value>, String> {
    let db = state.db.clone();
    output.leaf().map_err(|e| e.to_string())?;
    let dir = match output.destination.as_str() {
        "downloads" => app.path().download_dir().map_err(|e| e.to_string())?,
        "choose" => {
            let Some(folder) = app
                .dialog()
                .file()
                .set_title("Export a Cull copy")
                .blocking_pick_folder()
            else {
                return Ok(None);
            };
            folder.into_path().map_err(|e| e.to_string())?
        }
        _ => return Err("Unknown destination".into()),
    };
    let _slot = SENSOR_RENDER_SLOT.lock().await;
    tauri::async_runtime::spawn_blocking(move || {
        export(&db, &collection, &image_id, &recipe, output, &dir)
    })
    .await
    .map_err(|e| e.to_string())?
    .map(Some)
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Read a SQLite .backup, never a live catalog. Exercise the exact same
    // renderer, original verification, ICC encoder and collision guard as IPC.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires an isolated SQLite backup, copied Session and new destination"]
    fn saved_retouch_master() {
        let fixture = PathBuf::from(std::env::var_os("CULL_RETOUCH_BACKUP").unwrap())
            .canonicalize()
            .unwrap();
        let dir = PathBuf::from(std::env::var_os("CULL_RETOUCH_DIR").unwrap());
        let scratch = tempfile::tempdir().unwrap();
        let staged = scratch.path().join("validation.db");
        fs::copy(fixture, &staged).unwrap();
        let db = Database::open(&staged).unwrap();
        let (collection, id, text): (String, String, String) = {
            let conn = db.conn.lock();
            conn.query_row("SELECT source, image_id, value FROM image_metadata WHERE key='c1.draft' AND json_type(value,'$.retouch')='object' LIMIT 1",[], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
        };
        let (info, _, _) = original(&db, &collection, &id).unwrap();
        let parent = dir.parent().unwrap().canonicalize().unwrap();
        assert!(!parent.starts_with(&info.root));
        fs::create_dir(&dir).unwrap();
        let settings = || Output {
            name: "Retouch check".into(),
            format: "tif".into(),
            quality: 98,
            destination: "choose".into(),
        };
        let result = export(&db, &collection, &id, &text, settings(), &dir).unwrap();
        assert!(export(&db, &collection, &id, &text, settings(), &dir)
            .unwrap_err()
            .to_string()
            .contains("exists"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        println!("{}", result);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "isolated Session backup, matching exported TIFF and active-area rectangle"]
    fn saved_master_inspection() {
        let fixture = PathBuf::from(std::env::var_os("CULL_RETOUCH_BACKUP").unwrap())
            .canonicalize()
            .unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let staged = scratch.path().join("validation.db");
        fs::copy(fixture, &staged).unwrap();
        let db = Database::open(&staged).unwrap();
        let (collection, id, text): (String, String, String) = {
            let conn = db.conn.lock();
            conn.query_row("SELECT source, image_id, value FROM image_metadata WHERE key='c1.draft' AND json_type(value,'$.retouch')='object' LIMIT 1",[], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
        };
        let started = std::time::Instant::now();
        let (v, path, hash) = original(&db, &collection, &id).unwrap();
        let r = Recipe::read(&text).unwrap();
        let sensor = Sensor::read_for(&path, &hash, r.protected()).unwrap();
        let local = super::super::capture_masks::prepare(&v, &r, sensor.frame).unwrap();
        let area: [u32; 4] =
            serde_json::from_str(&std::env::var("CULL_DETAIL_AREA").unwrap()).unwrap();
        let f = sensor.frame.crop(r.crop).unwrap();
        let dx = f.left - sensor.frame.left;
        let dy = f.top - sensor.frame.top;
        let packet = sensor
            .detail(
                &r,
                local
                    .as_ref()
                    .map(|x| x as &dyn super::super::capture_pixels::Layer),
                area,
            )
            .unwrap();
        let millis = started.elapsed().as_millis();
        drop(sensor);
        let mut reader = image::ImageReader::open(std::env::var_os("CULL_TEST_TIFF").unwrap())
            .unwrap()
            .with_guessed_format()
            .unwrap();
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(2 * 1024 * 1024 * 1024);
        reader.limits(limits);
        let file = reader.decode().unwrap().into_rgb16();
        assert_eq!(file.dimensions(), (f.width as u32, f.height as u32));
        assert_eq!(&packet[..4], b"CDT1");
        for (i, n) in area.iter().enumerate() {
            assert_eq!(n.to_le_bytes(), packet[4 + i * 4..8 + i * 4]);
        }
        let [x, y, w, h] = area;
        let expected =
            image::imageops::crop_imm(&file, x - dx as u32, y - dy as u32, w, h).to_image();
        let data = expected.as_raw();
        assert_eq!(packet.len(), 20 + data.len() * 2);
        let master = &packet[20 + data.len()..];
        let n = data
            .iter()
            .zip(master)
            .filter(|(p, d)| ((**p as u32 + 128) / 257) as u8 != **d)
            .count();
        println!(
            "master inspection {area:?}, {} channels, {n} mismatches, {millis} ms",
            data.len()
        );
        assert_eq!(n, 0);
    }

    #[test]
    fn only_a_new_file_outside_session() {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path().canonicalize().unwrap();
        let root = base.join("Session");
        fs::create_dir(&root).unwrap();
        let mut output = Output {
            name: "Frame 1".into(),
            format: "tif".into(),
            quality: 96,
            destination: "choose".into(),
        };
        assert!(output.target(&root, &root).is_err());
        #[cfg(unix)]
        {
            let alias = base.join("alias");
            std::os::unix::fs::symlink(&root, &alias).unwrap();
            assert!(output.target(&alias, &root).is_err());
        }
        let p = output.target(&base, &root).unwrap();
        let tmp = tempfile::NamedTempFile::new_in(&base).unwrap();
        fs::write(tmp.path(), b"new").unwrap();
        fs::write(&p, b"existing").unwrap();
        assert!(publish(tmp, &p).is_err());
        assert_eq!(fs::read(&p).unwrap(), b"existing");
        assert!(output.target(&base, &root).is_err());
        for v in [
            "x/y",
            "",
            "a:b",
            "a\\b",
            "test\n",
            "../escape",
            ".hidden",
            "end ",
        ] {
            output.name = v.into();
            assert!(output.leaf().is_err());
        }
        output.name = "new".into();
        output.format = "cos".into();
        assert!(output.leaf().is_err());
    }
}
