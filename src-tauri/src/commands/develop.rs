use crate::AppState;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tauri::{Manager, State};

#[cfg(target_os = "macos")]
fn apple(path: &Path, lens: bool, linear: bool) -> Result<Vec<u8>, String> {
    use std::ffi::{c_char, c_void, CString};
    extern "C" {
        fn cull_apple_preview(
            path: *const c_char,
            lens: bool,
            linear: bool,
            size: *mut usize,
        ) -> *mut u8;
        fn cull_release_preview(ptr: *mut c_void);
    }
    let name = CString::new(path.to_str().ok_or("Unsupported path")?).map_err(|e| e.to_string())?;
    let mut length = 0;
    // Adapter returns an owned allocation of exactly length bytes or NULL.
    unsafe {
        let ptr = cull_apple_preview(name.as_ptr(), lens, linear, &mut length);
        if ptr.is_null() {
            return Err("Apple Core Image unavailable for this RAF".into());
        }
        let result = std::slice::from_raw_parts(ptr, length).to_vec();
        cull_release_preview(ptr.cast());
        Ok(result)
    }
}

#[cfg(target_os = "macos")]
mod preview {
    use super::*;
    use std::{
        os::unix::fs::MetadataExt,
        sync::{Mutex, Once},
    };

    // Shared only for the life of this process. No edited or export rasters.
    static START: Once = Once::new();
    pub(super) fn prepare(dir: Option<&Path>, path: &Path, lens: bool) {
        if START.is_completed()
            || crate::raw::preview_cache::Packet::new(dir, path, "apple", lens)
                .is_some_and(|p| p.matches_header())
        {
            return;
        }
        START.call_once(|| {
            extern "C" {
                fn cull_prepare_apple(path: *const std::ffi::c_char);
            }
            if let Ok(name) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) {
                unsafe { cull_prepare_apple(name.as_ptr()) };
            }
        });
    }

    #[derive(PartialEq)]
    struct Key {
        path: PathBuf,
        lens: bool,
        device: u64,
        inode: u64,
        len: u64,
        modified: (i64, i64),
        changed: (i64, i64),
    }
    static LAST: Mutex<Option<(Key, Vec<u8>)>> = Mutex::new(None);

    pub(super) fn render(
        dir: Option<&Path>,
        path: &Path,
        lens: bool,
        linear: bool,
    ) -> Result<Vec<u8>, String> {
        // If a real render gets here first, skip speculative work entirely.
        if linear {
            START.call_once(|| {});
            return apple(path, lens, true);
        }
        let stamp = || -> Result<Key, String> {
            let m = path.metadata().map_err(|e| e.to_string())?;
            Ok(Key {
                path: path.into(),
                lens,
                device: m.dev(),
                inode: m.ino(),
                len: m.len(),
                modified: (m.mtime(), m.mtime_nsec()),
                changed: (m.ctime(), m.ctime_nsec()),
            })
        };
        let key = stamp()?;
        // SENSOR_RENDER_SLOT already serializes the producers.
        if let Some((old, packet)) = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            if *old == key {
                return Ok(packet.clone());
            }
        }
        let cache = crate::raw::preview_cache::Packet::new(dir, path, "apple", lens);
        let bytes = if let Some(packet) = cache.as_ref().and_then(|d| d.read()) {
            packet
        } else {
            START.call_once(|| {});
            let data = apple(path, lens, false)?;
            if let Some(d) = cache {
                let _ = d.write(&data);
            }
            data
        };
        if stamp()? != key {
            return Err("RAF changed during rendering".into());
        }
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, bytes.clone()));
        Ok(bytes)
    }
}

#[tauri::command]
pub async fn develop_source(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    image_id: String,
    route: String,
    lens: bool,
) -> Result<tauri::ipc::Response, String> {
    let path = PathBuf::from(super::files::resolve_image_original_path_for_db(
        &state.db, &image_id,
    )?);
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "raf" && !crate::db_core::import::is_module_raw_enabled(&state.db) {
        return Err("RAW support disabled".into());
    }
    #[cfg(target_os = "macos")]
    let dir = app.path().app_cache_dir().ok();
    #[cfg(target_os = "macos")]
    if ext == "raf" && matches!(route.as_str(), "apple" | "linear") {
        super::raw::LATEST_SENSOR_REQUEST.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if super::raw::SENSOR_RENDER_SLOT.try_lock().is_err()
            && path.metadata().is_ok_and(|m| m.len() <= 256 * 1024 * 1024)
        {
            let preparing = path.clone();
            let cache_dir = dir.clone();
            tauri::async_runtime::spawn_blocking(move || {
                preview::prepare(cache_dir.as_deref(), &preparing, lens)
            });
        }
    }
    // Reading the metadata prefix and preparing the filter produce no sensor raster.
    let _guard = if matches!(route.as_str(), "film" | "prepare") {
        None
    } else {
        Some(super::raw::SENSOR_RENDER_SLOT.lock().await)
    };
    tauri::async_runtime::spawn_blocking(move || {
        if path.metadata().map_err(|e| e.to_string())?.len() > 256 * 1024 * 1024 {
            return Err("File too large".to_string());
        }
        let bytes = match (ext.as_str(), route.as_str()) {
            #[cfg(target_os = "macos")]
            ("raf", "prepare") => {
                preview::prepare(dir.as_deref(), &path, lens);
                Vec::new()
            }
            #[cfg(target_os = "macos")]
            ("raf", "apple" | "linear") => {
                preview::render(dir.as_deref(), &path, lens, route == "linear")?
            }
            ("raf", "libraw-highlights") => super::capture_pixels::Sensor::develop(&path)
                .and_then(|sensor| sensor.develop_preview())
                .map_err(|e| e.to_string())?,
            ("raf", "film") => crate::raw::fuji::camera_jpeg_prefix(&path, 256 * 1024)?,
            ("raf", "camera") => crate::raw::fuji::camera_jpeg(&path)?,
            ("jpg" | "jpeg", "jpeg") => std::fs::read(&path).map_err(|e| e.to_string())?,
            _ => return Err("Unsupported source".into()),
        };
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn save_copy(dir: &Path, name: &str, bytes: &[u8]) -> Result<String, String> {
    if name.trim().is_empty()
        || name.starts_with('.')
        || name.len() > 160
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("Invalid copy name".into());
    }
    let dest = dir.join(format!("{name}.png"));
    if bytes.len() > 24 * 1024 * 1024 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Invalid PNG".into());
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    if !matches!(
        img.color(),
        image::ColorType::Rgb8 | image::ColorType::Rgba8
    ) {
        return Err("Expected RGB8".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist_noclobber(&dest).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "Name taken. Choose another copy name.".to_string()
        } else {
            e.error.to_string()
        }
    })?;
    Ok(dest.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn develop_export(
    app: tauri::AppHandle,
    name: String,
    png: String,
    folder: Option<String>,
) -> Result<String, String> {
    if png.len() > 32 * 1024 * 1024 {
        return Err("Copy too large".into());
    }
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        super::develop_folder::export_in(&dir, folder.as_deref(), &name, "png", |out| {
            save_copy(
                out,
                &name,
                &STANDARD.decode(png).map_err(|e| e.to_string())?,
            )
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[test]
fn develop_export_no_clobber() {
    let dir = tempfile::tempdir().unwrap();
    let mut buf = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(12, 8)
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    let png = buf.into_inner();
    let path = save_copy(dir.path(), "test", &png).unwrap();
    assert!(save_copy(dir.path(), "test", &png).is_err());
    assert!(save_copy(dir.path(), "../outside", &png).is_err());
    assert!(save_copy(dir.path(), "invalid", &png[..10]).is_err());
    assert_eq!(std::fs::read(path).unwrap(), png);
}

// Isolated test adapter. Only reads a fixture and writes new files in the supplied scratch folder.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires CULL_DEVELOP_FIXTURE and an isolated CULL_DEVELOP_OUT directory"]
fn develop_fixture() {
    let path = PathBuf::from(std::env::var_os("CULL_DEVELOP_FIXTURE").unwrap());
    let out = PathBuf::from(std::env::var_os("CULL_DEVELOP_OUT").unwrap());
    let kind = std::env::var("CULL_DEVELOP_ROUTE").unwrap();
    let t = std::time::Instant::now();
    if kind == "export" {
        let data = std::fs::read(out.join("canvas.png")).unwrap();
        save_copy(&out, &std::env::var("CULL_DEVELOP_NAME").unwrap(), &data).unwrap();
    } else {
        let bytes = match kind.as_str() {
            "apple" | "off" | "linear" => apple(&path, kind != "off", kind == "linear").unwrap(),
            "compat" => crate::raw::sensor::render_raf(&path).unwrap(),
            "camera" => crate::raw::fuji::camera_jpeg(&path).unwrap(),
            _ => panic!("unknown fixture route"),
        };
        let mut f = std::fs::File::create_new(out.join("preview.bin")).unwrap();
        f.write_all(&bytes).unwrap();
    }
    println!("fixture {} {:.6}", kind, t.elapsed().as_secs_f64());
}

// Receives only a bounded, already-oriented canvas snapshot, never a path.
#[tauri::command]
pub async fn detect_portrait_turn(preview: String) -> Result<Option<u8>, String> {
    if preview.len() > 4 * 1024 * 1024 {
        return Err("Preview too large".into());
    }
    #[cfg(target_os = "macos")]
    {
        static SLOT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _slot = SLOT
            .try_lock()
            .map_err(|_| "Orientation check in progress")?;
        tauri::async_runtime::spawn_blocking(move || {
            let bytes = STANDARD.decode(preview).map_err(|_| "Invalid preview")?;
            if !bytes.starts_with(&[255, 216, 255]) {
                return Err("Expected JPEG preview".into());
            }
            extern "C" {
                fn cull_portrait_turn(bytes: *const u8, count: usize) -> i32;
            }
            // SAFETY: the synchronous request copies bytes before returning.
            match unsafe { cull_portrait_turn(bytes.as_ptr(), bytes.len()) } {
                -1 => Ok(None),
                n @ 0..=3 => Ok(Some(n as u8)),
                _ => Err("Could not check orientation".into()),
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    Err("Portrait detection requires macOS".into())
}
