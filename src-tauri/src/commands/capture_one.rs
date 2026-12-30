//! Referenced import. Never open the proprietary database or write to a session folder.
use crate::db_core::{
    db::Database,
    image_decode,
    import::hash_file_cancellable,
    models::{Image, ImageFile},
    path_policy::{validate_path, PathMode},
    queries::images::{insert_image_and_media_asset_tx, insert_image_file_tx},
    thumbnails,
};
use anyhow::{ensure, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use walkdir::WalkDir;

#[derive(Deserialize)]
#[serde(rename = "IMG")]
struct Settings {
    #[serde(rename = "VAR")]
    variants: Vec<Variant>,
}
#[derive(Deserialize)]
struct Variant {
    #[serde(rename = "AL", default)]
    applied: Option<Applied>,
}
#[derive(Deserialize)]
struct Applied {
    #[serde(rename = "E", default)]
    fields: Vec<Field>,
}
#[derive(Deserialize)]
struct Field {
    #[serde(rename = "@K")]
    key: String,
    #[serde(rename = "@V", default)]
    value: String,
}

fn rating(xml: &str) -> Result<(Option<u8>, usize)> {
    ensure!(
        !xml.contains("<!")
            && xml
                .trim_start_matches('\u{feff}')
                .trim_start()
                .split_once("<IMG>")
                .is_some(),
        "Unknown settings format"
    );
    let doc: Settings = quick_xml::de::from_str(xml)?;
    let mut values = HashSet::new();
    for v in &doc.variants {
        let mut stars = None;
        if let Some(a) = &v.applied {
            for field in &a.fields {
                if field.key == "Basic_Rating" {
                    ensure!(
                        stars.is_none() && field.value.len() == 1,
                        "Ambiguous rating"
                    );
                    let n = field.value.parse::<u8>()?;
                    ensure!(n <= 5, "Invalid rating");
                    stars = Some(n);
                }
            }
        }
        values.insert(stars);
    }
    ensure!(values.len() == 1, "Conflicting variant ratings");
    Ok((values.into_iter().next().flatten(), doc.variants.len()))
}

#[derive(Serialize, Default)]
struct Asset {
    path: PathBuf,
    size: u64,
    modified: u128,
    sidecars: Vec<PathBuf>,
    cos_hash: Option<String>,
    rating: Option<u8>,
    variants: usize,
    versions: super::capture_versions::Versions,
}
#[derive(Serialize)]
pub struct Preview {
    root: PathBuf,
    originals: usize,
    rated: usize,
    settings: usize,
    trash: usize,
    outputs: usize,
    linked: usize,
    drafts: usize,
    masks: usize,
    warnings: Vec<String>,
    token: String,
}
#[derive(Serialize)]
pub struct Receipt {
    collection: String,
    added: usize,
    existing: usize,
    cache_errors: usize,
}

fn scan(input: &str) -> Result<(Preview, Vec<Asset>)> {
    let selected = validate_path(input, PathMode::UserPicked).map_err(anyhow::Error::msg)?;
    ensure!(!Path::new(input).is_symlink(), "Select the actual session");
    for part in selected.ancestors() {
        let name = part
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        ensure!(
            ![".cocatalog", ".cocatalogdb", ".eip"]
                .iter()
                .any(|ext| name.ends_with(ext))
                && !matches!(name.as_str(), "captureone" | "trash" | "output"),
            "Choose a Session, not a Catalog, EIP, Trash, Output or settings folder"
        );
    }
    let root = if selected.is_file() {
        ensure!(
            extension(&selected) == "cosessiondb",
            "Select a .cosessiondb file"
        );
        selected.parent().unwrap().to_owned()
    } else {
        selected
    };
    let capture = root.join("Capture");
    let mut folders = vec![];
    if capture.is_dir() {
        for name in ["Capture", "Selects", "Trash", "Output"] {
            let p = root.join(name);
            ensure!(!p.is_symlink(), "Linked session folder: {name}");
            if p.is_dir() {
                folders.push((name, p));
            }
        }
    } else {
        ensure!(
            root.join("CaptureOne").is_dir()
                || root
                    .file_name()
                    .is_some_and(|s| s == "Capture" || s == "Selects"),
            "Choose a standard Session or a Capture folder with CaptureOne settings"
        );
        folders.push(("Capture", root.clone()));
    }
    let mut preview = Preview {
        root,
        originals: 0,
        rated: 0,
        settings: 0,
        trash: 0,
        outputs: 0,
        linked: 0,
        drafts: 0,
        masks: 0,
        warnings: vec![],
        token: String::new(),
    };
    let mut outputs = std::collections::BTreeSet::new();
    let mut assets = BTreeMap::new();
    let mut settings: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut stems = HashSet::new();
    let mut entries = 0;
    if capture.is_dir() {
        for child in fs::read_dir(&preview.root)? {
            let child = child?;
            let name = child.file_name().to_string_lossy().to_string();
            if child.file_type()?.is_dir()
                && !name.starts_with('.')
                && !matches!(
                    name.as_str(),
                    "Capture" | "Selects" | "Output" | "Trash" | "CaptureOne"
                )
            {
                preview
                    .warnings
                    .push(format!("Custom folder skipped: {name}"));
            }
        }
        preview.warnings.sort();
    }
    for (role, folder) in folders {
        for entry in WalkDir::new(folder)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                !name.starts_with('.')
                    && !matches!(
                        extension(e.path()).as_str(),
                        "cocatalog" | "app" | "photoslibrary" | "bundle"
                    )
                    && !(e
                        .path()
                        .parent()
                        .and_then(Path::file_name)
                        .is_some_and(|n| n == "CaptureOne")
                        && !name.starts_with("Settings"))
            })
        {
            let entry = entry?;
            entries += 1;
            ensure!(entries <= 50000, "Choose a smaller session folder");
            let p = entry.path();
            let ext = extension(p);
            if entry.file_type().is_symlink() || ext == "eip" || ext == "xmp" {
                preview
                    .warnings
                    .push(format!("Skipped link, EIP or XMP: {}", p.display()));
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            #[cfg(target_os = "macos")]
            {
                use std::os::macos::fs::MetadataExt;
                if entry.metadata()?.st_flags() & 0x40000000 != 0 {
                    preview
                        .warnings
                        .push(format!("Offline file skipped: {}", p.display()));
                    continue;
                }
            }
            let media = matches!(
                ext.as_str(),
                "raf" | "jpg" | "jpeg" | "tif" | "tiff" | "png"
            );
            if role == "Trash" {
                preview.trash += media as usize;
                continue;
            }
            if role == "Output" {
                preview.outputs += media as usize;
                if matches!(ext.as_str(), "jpg" | "jpeg") {
                    outputs.insert(p.to_owned());
                }
                continue;
            }
            if p.components().any(|c| c.as_os_str() == "CaptureOne") {
                if p.ancestors()
                    .nth(2)
                    .and_then(Path::file_name)
                    .is_some_and(|s| s == "CaptureOne")
                {
                    settings
                        .entry(p.ancestors().nth(3).unwrap().join(p.file_stem().unwrap()))
                        .or_default()
                        .push(p.to_owned());
                }
                continue;
            }
            if !media {
                preview
                    .warnings
                    .push(format!("Unsupported file: {}", p.display()));
                continue;
            }
            ensure!(p.to_str().is_some(), "Invalid path");
            if !stems.insert(p.with_extension("").to_string_lossy().to_lowercase()) {
                preview
                    .warnings
                    .push(format!("Shared name, separate ratings: {}", p.display()));
            }
            let meta = entry.metadata()?;
            assets.insert(
                p.to_owned(),
                Asset {
                    path: p.to_owned(),
                    size: meta.len(),
                    modified: meta
                        .modified()?
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_nanos(),
                    ..Default::default()
                },
            );
        }
    }
    for (path, files) in settings {
        let Some(asset) = assets.get_mut(&path) else {
            preview
                .warnings
                .push(format!("Missing original for {}", path.display()));
            continue;
        };
        asset.sidecars = files;
        let cos: Vec<_> = asset
            .sidecars
            .iter()
            .filter(|p| extension(p) == "cos")
            .collect();
        if cos.len() != 1 || fs::metadata(cos[0])?.len() > 8_000_000 {
            preview.warnings.push(format!(
                "Missing, oversized or ambiguous settings: {}",
                path.display()
            ));
            continue;
        }
        let bytes = fs::read(cos[0])?;
        asset.cos_hash = Some(hex::encode(Sha256::digest(&bytes)));
        preview.settings += 1;
        match std::str::from_utf8(&bytes)
            .map_err(anyhow::Error::from)
            .and_then(rating)
        {
            Ok((stars, n)) => {
                let matching: Vec<_> = asset
                    .sidecars
                    .iter()
                    .filter(|p| extension(p) == "comask")
                    .collect();
                let mask = if matching.len() == 1 && matching[0].parent() == cos[0].parent() {
                    Some(matching[0].as_path())
                } else {
                    None
                };
                match super::capture_versions::extract_with_mask(
                    &bytes,
                    &preview.root,
                    &outputs,
                    mask,
                ) {
                    Ok(v) => asset.versions = v,
                    Err(_) => preview
                        .warnings
                        .push(format!("Cannot decode adjustments: {}", path.display())),
                }
                asset.rating = stars;
                asset.variants = n;
                preview.rated += usize::from(stars.unwrap_or(0) > 0);
            }
            Err(_) => preview.warnings.push(format!(
                "Unsupported or conflicting rating: {}",
                path.display()
            )),
        }
    }
    let mut claims: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for a in assets.values() {
        for e in &a.versions.exports {
            *claims.entry(e.path.clone()).or_default() += 1
        }
    }
    for a in assets.values_mut() {
        a.versions.root = preview.root.clone();
        let v = &mut a.versions;
        v.exports.retain(|e| claims[&e.path] == 1);
        for issue in &v.issues {
            preview.warnings.push(format!(
                "{} · {}",
                a.path.file_name().unwrap_or_default().to_string_lossy(),
                issue
            ));
        }
        preview.linked += v.exports.len();
        preview.drafts += usize::from(!v.edits.is_empty());
        preview.masks += usize::from(v.masks.is_some());
    }
    if claims.values().any(|n| *n > 1) {
        preview
            .warnings
            .push("Ambiguous shared exports skipped".into());
    }
    let data: Vec<_> = assets.into_values().collect();
    preview.originals = data.len();
    preview.token = hex::encode(Sha256::digest(serde_json::to_vec(&(&preview, &data))?));
    Ok((preview, data))
}
fn extension(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

// Only add new images. Reuse an unchanged file without ever re-applying its
// rating, even when the user has since cleared it. Fail closed on aliases.
fn apply(
    db: &Database,
    cache: &Path,
    input: &str,
    token: &str,
    progress: impl Fn(usize),
) -> Result<Receipt> {
    let (preview, assets) = scan(input)?;
    ensure!(
        preview.token == token && !assets.is_empty(),
        "Source changed or empty. Preview again."
    );
    ensure!(
        !cache.starts_with(&preview.root),
        "Choose a separate library"
    );
    let collection = format!(
        "capture-one-{}",
        hex::encode(Sha256::digest(preview.root.to_string_lossy().as_bytes()))
    );
    let temp = tempfile::Builder::new()
        .prefix("c1-thumbs-")
        .tempdir_in(cache)?;
    let mut staged = Vec::new();
    let now = chrono::Utc::now().to_rfc3339();
    let mut hashes = HashSet::new();
    for (index, a) in assets.iter().enumerate() {
        progress(index + 1);
        let p = &a.path;
        ensure!(fs::canonicalize(p)? == *p, "Source path changed");
        let hash = hash_file_cancellable(p, &|| false).map_err(anyhow::Error::msg)?;
        ensure!(
            hashes.insert(hash.clone()),
            "Duplicate content. Review {}",
            p.display()
        );
        let prior=db.conn.lock().query_row("SELECT i.id FROM images i JOIN image_files f ON i.id=f.image_id WHERE f.path=?1 AND i.sha256_hash=?2 AND f.missing_at IS NULL AND f.library_member=1",params![p.to_str().unwrap(),hash],|row|row.get::<_,String>(0)).optional()?;
        let decoded = if prior.is_none() {
            Some(image_decode::decode_image(p, true).map_err(anyhow::Error::msg)?)
        } else {
            None
        };
        let id = Uuid::new_v4().to_string();
        let (width, height) = decoded
            .as_ref()
            .map(|decoded| {
                decoded
                    .raw_metadata
                    .as_ref()
                    .map(|m| (m.sensor_width, m.sensor_height))
                    .filter(|(w, h)| *w > 0 && *h > 0)
                    .unwrap_or((decoded.image.width(), decoded.image.height()))
            })
            .unwrap_or_default();
        if let Some(d) = &decoded {
            thumbnails::generate_thumbnail_from_image(&d.image, temp.path(), &id)
                .map_err(anyhow::Error::msg)?;
        }
        let raw = decoded
            .and_then(|d| d.raw_metadata)
            .map(|m| serde_json::to_string(&m))
            .transpose()?;
        let image = Image {
            id: id.clone(),
            sha256_hash: hash,
            width,
            height,
            format: extension(p),
            file_size: a.size,
            created_at: now.clone(),
            imported_at: now.clone(),
            ai_prompt: None,
            raw_metadata: raw,
        };
        let file = ImageFile {
            id: Uuid::new_v4().to_string(),
            image_id: id,
            path: p.to_str().unwrap().to_string(),
            last_seen_at: now.clone(),
            missing_at: None,
            last_seen_size: Some(a.size),
            last_seen_mtime: fs::metadata(p)?
                .modified()
                .ok()
                .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()),
        };
        staged.push((image, file, a));
    }
    ensure!(
        scan(input)?.0.token == token,
        "Source changed. Preview again."
    );
    let mut added = 0;
    let mut new_ids = Vec::new();
    {
        let mut conn = db.conn.lock();
        let tx = conn.transaction()?;
        let name = format!(
            "Capture One · {}",
            preview
                .root
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        );
        tx.execute("INSERT INTO projects(id,name,collection_type,created_at) VALUES(?1,?2,'manual',?3) ON CONFLICT(id) DO NOTHING",params![collection,name,now])?;
        let mut pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position),-1)+1 FROM collection_items WHERE collection_id=?1",
            [&collection],
            |r| r.get(0),
        )?;
        for (img, file, a) in &staged {
            let found:Option<(String,String)>=tx.query_row("SELECT i.id,i.sha256_hash FROM image_files f JOIN images i ON i.id=f.image_id WHERE f.path=?1 AND f.missing_at IS NULL AND f.library_member=1",[&file.path],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
            let id = if let Some((existing, digest)) = found {
                ensure!(
                    digest == img.sha256_hash,
                    "Existing path changed: {}",
                    file.path
                );
                existing
            } else {
                let occupied:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM image_files WHERE path=?1 UNION ALL SELECT 1 FROM media_files WHERE path=?1)",[&file.path],|r|r.get(0))?;
                ensure!(
                    img.width > 0 && !occupied && insert_image_and_media_asset_tx(&tx, img)?,
                    "Path or duplicate content conflict: {}",
                    file.path
                );
                insert_image_file_tx(&tx, file, true)?;
                if let Some(stars) = a.rating.filter(|s| *s > 0) {
                    tx.execute(
                        "INSERT INTO selections(image_id,star_rating) VALUES(?1,?2)",
                        params![img.id, stars],
                    )?;
                }
                tx.execute(
                    "UPDATE images SET raw_metadata=?1 WHERE id=?2",
                    params![img.raw_metadata, img.id],
                )?;
                tx.execute("INSERT INTO image_metadata(image_id,key,value,source) VALUES(?1,'capture_one',?2,'capture_one')",params![img.id,serde_json::to_string(a)?])?;
                added += 1;
                new_ids.push((&img.id, &a.path));
                img.id.clone()
            };
            tx.execute("INSERT INTO image_metadata(image_id,key,value,source) VALUES(?1,'c1.versions',?2,?3) ON CONFLICT(image_id,key,source) DO UPDATE SET value=excluded.value",params![id,serde_json::to_string(&a.versions)?,collection])?;
            pos+=tx.execute("INSERT INTO collection_items(collection_id,image_id,position) VALUES(?1,?2,?3) ON CONFLICT(collection_id,image_id) DO NOTHING",params![collection,id,pos])? as i64;
        }
        tx.commit()?;
    }
    // Publish only thumbnails of committed rows. Never replace an existing cache file.
    let mut cache_errors = 0;
    for (id, _) in new_ids {
        for size in thumbnails::THUMBNAIL_SIZES {
            let source = thumbnails::sized_thumbnail_path(temp.path(), id, size);
            let dest = thumbnails::sized_thumbnail_path(cache, id, size);
            if fs::hard_link(source, dest).is_err() {
                cache_errors += 1;
            }
        }
    }
    Ok(Receipt {
        collection,
        added,
        existing: assets.len() - added,
        cache_errors,
    })
}

#[tauri::command]
pub async fn preview_capture_one(path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scan(&path).map(|(p, _)| p).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn import_capture_one(
    state: tauri::State<'_, crate::AppState>,
    path: String,
    token: String,
    progress: tauri::ipc::Channel<usize>,
) -> Result<Receipt, String> {
    let db = state.db.clone();
    let cache = state.app_data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        apply(&db, &cache, &path, &token, |n| {
            let _ = progress.send(n);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_readonly_and_repeat() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Shoot");
        let folder = root.join("Capture");
        let settings = folder.join("CaptureOne/Settings1670");
        fs::create_dir_all(&settings).unwrap();
        let marker = root.join("Shoot.cosessiondb");
        fs::write(&marker, b"opaque").unwrap();
        let path = marker.to_str().unwrap();
        let img = folder.join("one.png");
        image::RgbImage::new(20, 16).save(&img).unwrap();
        let mut perms = fs::metadata(&img).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&img, perms).unwrap();
        let xml = r#"<IMG><VAR><DL><E K="Basic_Rating" V="1"/></DL><AL><E K="Basic_Rating" V="4"/></AL></VAR></IMG>"#;
        fs::write(settings.join("one.png.cos"), xml).unwrap();
        fs::create_dir(root.join("Trash")).unwrap();
        fs::write(root.join("Trash/x.raf"), []).unwrap();
        let db = Database::open(&tmp.path().join("test.db")).unwrap();
        let p = scan(path).unwrap().0;
        assert_eq!((p.originals, p.rated, p.trash), (1, 1, 1));
        assert_eq!(db.image_count().unwrap(), 0);
        assert!(apply(&db, tmp.path(), path, "stale", |_| {}).is_err());
        let r = apply(&db, tmp.path(), path, &p.token, |_| {}).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(
            db.conn
                .lock()
                .execute(
                    "UPDATE selections SET star_rating=2 WHERE star_rating=4",
                    []
                )
                .unwrap(),
            1
        );
        assert_eq!(
            apply(&db, tmp.path(), path, &p.token, |_| {})
                .unwrap()
                .existing,
            1
        );
        assert_eq!(
            db.conn
                .lock()
                .query_row("SELECT star_rating FROM selections", [], |r| r
                    .get::<_, i32>(0))
                .unwrap(),
            2
        );
        fs::copy(&img, folder.join("duplicate.png")).unwrap();
        assert!(apply(&db, tmp.path(), path, &scan(path).unwrap().0.token, |_| {}).is_err());
        assert_eq!(db.image_count().unwrap(), 1);
        fs::remove_file(&marker).unwrap();
        assert!(scan(path).is_err());
    }
    #[test]
    fn conflicts() {
        assert!(rating(r#"<IMG><VAR><AL><E K="Basic_Rating" V="2"/></AL></VAR><VAR><AL><E K="Basic_Rating" V="4"/></AL></VAR></IMG>"#).is_err());
        assert!(rating("<IMG><VAR><AL><E K=\"Basic_Rating\" V=\"8\"/></AL></VAR></IMG>").is_err());
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("Capture");
        let settings = folder.join("CaptureOne/Settings1670");
        fs::create_dir_all(&settings).unwrap();
        for (name, value) in [("same.RAF", 1), ("same.JPG", 4)] {
            fs::write(folder.join(name), []).unwrap();
            fs::write(
                settings.join(format!("{name}.cos")),
                format!(r#"<IMG><VAR><AL><E K="Basic_Rating" V="{value}"/></AL></VAR></IMG>"#),
            )
            .unwrap();
        }
        fs::write(folder.join("same.xmp"), "unchanged").unwrap();
        let (p, a) = scan(folder.to_str().unwrap()).unwrap();
        assert_eq!((a[0].rating, a[1].rating), (Some(4), Some(1)));
        assert_eq!(p.warnings.len(), 2);
    }
}

#[cfg(test)]
#[test]
#[ignore = "local October session rehearsal"]
fn capture_october_counts() {
    let (p, a) = scan(&std::env::var("CULL_OCTOBER").unwrap()).unwrap();
    assert_eq!(
        (p.originals, p.rated, p.trash, p.outputs, p.linked, p.drafts),
        (19, 5, 10, 6, 6, 3)
    );
    let last = a.iter().find(|x| x.path.ends_with("DSCF6668.RAF")).unwrap();
    assert_eq!(last.versions.exports.len(), 4);
    assert_eq!(p.masks, 2);
    assert!(last.versions.edits.contains_key("GradationCurve"));
    assert!(last.versions.edits.contains_key("Crop"));
    let smile = a.iter().find(|x| x.path.ends_with("DSCF6656.RAF")).unwrap();
    assert!(
        smile.versions.masks.is_some(),
        "{:?}",
        smile.versions.issues
    );
    assert!(last.versions.masks.is_some(), "{:?}", last.versions.issues);
    assert_eq!(a.iter().filter(|x| x.versions.masks.is_some()).count(), 2);
    assert!(last
        .versions
        .issues
        .iter()
        .any(|x| x.contains("spot removal")));
}

#[cfg(test)]
#[test]
#[ignore = "private local RAFs, requires a new output directory outside the copied session"]
fn capture_october_render_inputs() {
    use super::capture_pixels::Sensor;
    use std::io::Write;
    let (preview, assets) =
        scan(&std::env::var("CULL_OCTOBER").expect("Use a copied session")).unwrap();
    let out = std::path::PathBuf::from(
        std::env::var_os("CULL_STUDY_DEST").expect("Set an unused output path"),
    );
    let parent = out.parent().unwrap().canonicalize().unwrap();
    assert!(!parent.starts_with(&preview.root));
    fs::create_dir(&out).unwrap();
    let write = |p: &str, bytes: &[u8]| {
        fs::File::create_new(out.join(p))
            .unwrap()
            .write_all(bytes)
            .unwrap();
    };
    for file in [
        "DSCF6651.RAF",
        "DSCF6656.RAF",
        "DSCF6665.RAF",
        "DSCF6668.RAF",
    ] {
        let Some(a) = assets.iter().find(|x| x.path.ends_with(file)) else {
            continue;
        };
        let hash = hash_file_cancellable(&a.path, &|| false).unwrap();
        let data = Sensor::read(&a.path, &hash).unwrap();
        println!(
            "{file} {}×{} reference count {} masks {}",
            data.frame.width,
            data.frame.height,
            a.versions.exports.len(),
            a.versions.masks.is_some()
        );
        assert_eq!((data.frame.width, data.frame.height), (11648, 8736));
        let png = data.preview().unwrap();
        let small = image::load_from_memory(&png[8..]).unwrap();
        assert_eq!((small.width(), small.height()), (1600, 1200));
        write(&format!("{file}.png"), &png[8..]);
        write(
            &format!("{file}.json"),
            &serde_json::to_vec(&a.versions).unwrap(),
        );
    }
}
