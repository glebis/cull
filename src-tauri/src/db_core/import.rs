use chrono::Utc;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use uuid::Uuid;

use super::color;
use super::db::Database;
use super::models::*;
use super::perceptual_hash;
use super::queries::images::ImageFileLink;
use super::sidecar;
use super::source_detection::{detect_source, read_png_text_chunks};
use super::thumbnails;

/// RAW support is enabled by default in v1; only an explicit "false" disables it.
pub fn is_module_raw_enabled(db: &Database) -> bool {
    db.get_setting("module_raw")
        .ok()
        .flatten()
        .map(|v| v == "true")
        .unwrap_or(true)
}

#[derive(Debug)]
pub enum SyncOutcome {
    Unchanged,
    Restored,
    Promoted { image_id: String },
    ContentChanged { image_id: String },
    NewImport { image_id: String },
    Registered,
    Skipped,
}

pub fn sync_file(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
) -> Result<SyncOutcome, String> {
    sync_file_cancellable(db, file_path, app_data_dir, &|| false)
}

pub fn sync_file_cancellable<C>(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
    should_cancel: &C,
) -> Result<SyncOutcome, String>
where
    C: Fn() -> bool + ?Sized,
{
    sync_file_cancellable_with_membership(db, file_path, app_data_dir, should_cancel, true)
}

pub(crate) fn sync_referenced_file_cancellable<C>(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
    should_cancel: &C,
) -> Result<SyncOutcome, String>
where
    C: Fn() -> bool + ?Sized,
{
    sync_file_cancellable_with_membership(db, file_path, app_data_dir, should_cancel, false)
}

fn sync_file_cancellable_with_membership<C>(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
    should_cancel: &C,
    library_member: bool,
) -> Result<SyncOutcome, String>
where
    C: Fn() -> bool + ?Sized,
{
    if should_cancel() {
        return Err("Import cancelled".to_string());
    }
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    let module_raw = is_module_raw_enabled(db);
    if !crate::extensions::supported_extensions(module_raw).contains(&ext.as_str()) {
        return Ok(SyncOutcome::Skipped);
    }

    let metadata = fs::metadata(file_path).map_err(|e| format!("Stat error: {}", e))?;
    let file_size = metadata.len();

    // Refuse to read pathologically large files into memory; skip rather than
    // risk a memory cliff during normal import.
    if !import_size_within_limit(file_size) {
        crate::safe_eprintln!(
            "[import] skipping oversized file ({} bytes > {} limit): {}",
            file_size,
            MAX_IMPORT_FILE_BYTES,
            file_path.display()
        );
        return Ok(SyncOutcome::Skipped);
    }
    let mtime = metadata
        .modified()
        .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
        .unwrap_or_default();

    let path_str = file_path.to_string_lossy().to_string();
    let can_decode = crate::extensions::is_decodable(&ext, module_raw);
    let is_document = crate::extensions::is_document_extension(&ext);

    if let Some(existing_file) = db
        .get_image_file_by_path(&path_str)
        .map_err(|e| e.to_string())?
    {
        let size_match = existing_file
            .last_seen_size
            .map_or(false, |s| s == file_size);
        let mtime_match = existing_file
            .last_seen_mtime
            .as_deref()
            .map_or(false, |m| m == mtime);

        if size_match && mtime_match && existing_file.missing_at.is_none() {
            db.touch_image_file(&existing_file.id, file_size, &mtime)
                .map_err(|e| e.to_string())?;
            let promoted =
                promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
            return Ok(if promoted {
                SyncOutcome::Promoted {
                    image_id: existing_file.image_id,
                }
            } else {
                SyncOutcome::Unchanged
            });
        }

        if existing_file.missing_at.is_some() && size_match && mtime_match {
            db.touch_image_file(&existing_file.id, file_size, &mtime)
                .map_err(|e| e.to_string())?;
            let promoted =
                promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
            return Ok(if promoted {
                SyncOutcome::Promoted {
                    image_id: existing_file.image_id,
                }
            } else {
                SyncOutcome::Restored
            });
        }

        let hash = hash_file_cancellable(file_path, should_cancel)?;
        verify_import_source(file_path, &metadata, should_cancel)?;

        if let Some(img) = db.find_by_hash(&hash).map_err(|e| e.to_string())? {
            if img.id == existing_file.image_id {
                db.touch_image_file(&existing_file.id, file_size, &mtime)
                    .map_err(|e| e.to_string())?;
                let promoted =
                    promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
                return Ok(if existing_file.missing_at.is_some() {
                    if promoted {
                        SyncOutcome::Promoted {
                            image_id: existing_file.image_id,
                        }
                    } else {
                        SyncOutcome::Restored
                    }
                } else if promoted {
                    SyncOutcome::Promoted {
                        image_id: existing_file.image_id,
                    }
                } else {
                    SyncOutcome::Unchanged
                });
            }
            if can_decode {
                db.repoint_image_file(&existing_file.id, &img.id, file_size, &mtime)
                    .map_err(|e| e.to_string())?;
                if should_cancel() {
                    promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
                    return Ok(SyncOutcome::ContentChanged { image_id: img.id });
                }
                match crate::db_core::image_decode::decode_image(file_path, module_raw) {
                    Ok(decoded) => {
                        if !should_cancel() {
                            let _ = thumbnails::generate_thumbnail_from_image(
                                &decoded.image,
                                app_data_dir,
                                &img.id,
                            );
                        }
                    }
                    Err(e) => {
                        crate::safe_eprintln!("Thumbnail decode failed for {}: {}", path_str, e)
                    }
                }
            } else if is_document {
                if should_cancel() {
                    return Ok(SyncOutcome::ContentChanged { image_id: img.id });
                }
                validate_pdf_import(file_path)?;
                db.repoint_image_file(&existing_file.id, &img.id, file_size, &mtime)
                    .map_err(|e| e.to_string())?;
                let _ = thumbnails::generate_document_thumbnail(file_path, app_data_dir, &img.id);
                persist_pdf_media_metadata(db, file_path, &img.id)?;
            }
            promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
            return Ok(SyncOutcome::ContentChanged { image_id: img.id });
        }

        if is_document {
            validate_pdf_import(file_path)?;
        }
        let (image, decoded) = stage_image_record(
            file_path,
            &hash,
            &ext,
            file_size,
            can_decode,
            module_raw,
            should_cancel,
        )?;
        verify_import_source(file_path, &metadata, should_cancel)?;
        // The new image + media asset and the repoint of this file row commit
        // together; a failure leaves the previous image linkage untouched.
        let image_id = db
            .register_image_with_file_link(
                &image,
                ImageFileLink::RepointFile {
                    file_id: existing_file.id.clone(),
                    size: file_size,
                    mtime: mtime.clone(),
                },
            )
            .map_err(|e| e.to_string())?;
        if can_decode {
            enrich_image(
                db,
                file_path,
                app_data_dir,
                &image_id,
                &ext,
                decoded.as_ref(),
            );
        } else if is_document {
            let _ = thumbnails::generate_document_thumbnail(file_path, app_data_dir, &image_id);
            persist_pdf_media_metadata(db, file_path, &image_id)?;
        }
        promote_existing_file_if_requested(db, &existing_file.id, library_member)?;
        return Ok(SyncOutcome::ContentChanged { image_id });
    }

    // New path
    let hash = hash_file_cancellable(file_path, should_cancel)?;
    verify_import_source(file_path, &metadata, should_cancel)?;

    if let Some(existing_img) = db.find_by_hash(&hash).map_err(|e| e.to_string())? {
        let file_record = ImageFile {
            id: Uuid::new_v4().to_string(),
            image_id: existing_img.id.clone(),
            path: path_str,
            last_seen_at: Utc::now().to_rfc3339(),
            missing_at: None,
            last_seen_size: Some(file_size),
            last_seen_mtime: Some(mtime),
        };
        db.insert_image_file_with_library_membership(&file_record, library_member)
            .map_err(|e| e.to_string())?;
        return Ok(SyncOutcome::NewImport {
            image_id: existing_img.id,
        });
    }

    if is_document {
        validate_pdf_import(file_path)?;
    }

    let (image, decoded) = stage_image_record(
        file_path,
        &hash,
        &ext,
        file_size,
        can_decode,
        module_raw,
        should_cancel,
    )?;
    verify_import_source(file_path, &metadata, should_cancel)?;
    let file_record = ImageFile {
        id: Uuid::new_v4().to_string(),
        // Replaced with the canonical image id inside the registration
        // transaction (SHA-256 dedup may resolve to an existing image).
        image_id: String::new(),
        path: path_str,
        last_seen_at: Utc::now().to_rfc3339(),
        missing_at: None,
        last_seen_size: Some(file_size),
        last_seen_mtime: Some(mtime),
    };
    // The new image + media asset and its first file row commit together.
    let image_id = db
        .register_image_with_file_link(
            &image,
            ImageFileLink::InsertFile {
                file: file_record,
                library_member,
            },
        )
        .map_err(|e| e.to_string())?;

    if can_decode {
        enrich_image(
            db,
            file_path,
            app_data_dir,
            &image_id,
            &ext,
            decoded.as_ref(),
        );
        Ok(SyncOutcome::NewImport { image_id })
    } else if is_document {
        let _ = thumbnails::generate_document_thumbnail(file_path, app_data_dir, &image_id);
        persist_pdf_media_metadata(db, file_path, &image_id)?;
        Ok(SyncOutcome::NewImport { image_id })
    } else {
        Ok(SyncOutcome::Registered)
    }
}

fn promote_existing_file_if_requested(
    db: &Database,
    file_id: &str,
    library_member: bool,
) -> Result<bool, String> {
    if !library_member {
        return Ok(false);
    }
    db.promote_image_file_to_library(file_id)
        .map_err(|error| error.to_string())
}

fn validate_pdf_import(file_path: &Path) -> Result<(), String> {
    let mut file =
        std::fs::File::open(file_path).map_err(|e| format!("Invalid PDF file: {}", e))?;
    let mut buffer = [0u8; 1024];
    let bytes_read = std::io::Read::read(&mut file, &mut buffer)
        .map_err(|e| format!("Invalid PDF file: {}", e))?;

    if bytes_read < b"%PDF-".len()
        || !buffer[..bytes_read]
            .windows(b"%PDF-".len())
            .any(|window| window == b"%PDF-")
    {
        return Err("Invalid PDF file: missing PDF header".to_string());
    }

    Ok(())
}

pub(crate) fn persist_pdf_media_metadata(
    db: &Database,
    file_path: &Path,
    image_id: &str,
) -> Result<(), String> {
    let media_asset = match db
        .media_asset_for_image(image_id)
        .map_err(|e| e.to_string())?
    {
        Some(asset) => asset,
        None => return Ok(()),
    };

    let metrics = match thumbnails::read_pdf_page_metrics(file_path) {
        Ok(metrics) => metrics,
        // On macOS the count uses the same worker, so don't retry a timed-out PDF.
        #[cfg(target_os = "macos")]
        Err(_) => return Ok(()),
        #[cfg(not(target_os = "macos"))]
        Err(_) => match thumbnails::read_pdf_page_count(file_path) {
            Ok(count) => (0..count).map(|i| (i, None, None)).collect(),
            Err(_) => return Ok(()),
        },
    };
    let mut page_texts: std::collections::HashMap<_, _> =
        thumbnails::read_pdf_page_texts(file_path)
            .unwrap_or_default()
            .into_iter()
            .collect();
    let media_title = thumbnails::read_pdf_title(file_path).unwrap_or(None);
    let mut pages = Vec::with_capacity(metrics.len());
    for (page_index, width_points, height_points) in metrics {
        let text_extracted_at = page_texts
            .contains_key(&page_index)
            .then(|| Utc::now().to_rfc3339());
        let extracted_text = page_texts.remove(&page_index).flatten();
        let page = crate::db_core::models::PdfPage {
            id: format!("pp_{}_{}", media_asset.id, page_index),
            media_asset_id: media_asset.id.clone(),
            page_index,
            width_points,
            height_points,
            thumbnail_path: None,
            preview_path: None,
            extracted_text,
            text_extracted_at,
        };
        pages.push(page);
    }
    db.replace_pdf_pages(&media_asset.id, media_title.as_deref(), &pages)
        .map_err(|e| e.to_string())
}

pub fn import_file(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
) -> Result<Option<String>, String> {
    import_file_cancellable(db, file_path, app_data_dir, &|| false)
}

pub fn import_file_cancellable<C>(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
    should_cancel: &C,
) -> Result<Option<String>, String>
where
    C: Fn() -> bool + ?Sized,
{
    match sync_file_cancellable(db, file_path, app_data_dir, should_cancel)? {
        SyncOutcome::NewImport { image_id }
        | SyncOutcome::ContentChanged { image_id }
        | SyncOutcome::Promoted { image_id } => Ok(Some(image_id)),
        _ => Ok(None),
    }
}

/// Decode and measure a new file into an `Image` row without touching the
/// database. The DB write happens later in `register_image_with_file_link`, so
/// hashing, decoding, and cancellation checks never hold the database mutex and
/// the image + file rows always commit together.
fn stage_image_record(
    file_path: &Path,
    hash: &str,
    ext: &str,
    file_size: u64,
    can_decode: bool,
    module_raw: bool,
    should_cancel: &(impl Fn() -> bool + ?Sized),
) -> Result<(Image, Option<crate::db_core::image_decode::DecodedImage>), String> {
    if should_cancel() {
        return Err("Import cancelled".to_string());
    }
    let decoded = if can_decode {
        Some(crate::db_core::image_decode::decode_image(
            file_path, module_raw,
        )?)
    } else {
        None
    };
    if should_cancel() {
        return Err("Import cancelled".to_string());
    }
    let (width, height) = if crate::extensions::is_document_extension(ext) {
        (DOCUMENT_PREVIEW_DIMENSION, DOCUMENT_PREVIEW_DIMENSION)
    } else {
        decoded
            .as_ref()
            .map(|d| (d.image.width(), d.image.height()))
            .unwrap_or((0, 0))
    };

    let image_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let image = Image {
        id: image_id,
        sha256_hash: hash.to_string(),
        width,
        height,
        format: ext.to_string(),
        file_size,
        created_at: now.clone(),
        imported_at: now,
        ai_prompt: None,
        raw_metadata: None,
    };
    Ok((image, decoded))
}

/// Whole-buffer SHA-256, retained as a test reference for `hash_file`'s streaming
/// implementation. Production import paths hash via `hash_file` (streaming IO).
#[cfg(test)]
fn compute_hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

const DOCUMENT_PREVIEW_DIMENSION: u32 = 1200;

/// Upper bound on files we will read fully into memory during import. Pathological
/// or malicious TIFF/PSD/RAW/GIF can be enormous; reject them up front rather than
/// risking a memory cliff. Generous enough for legitimate high-resolution art.
const MAX_IMPORT_FILE_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB

fn import_size_within_limit(size: u64) -> bool {
    size <= MAX_IMPORT_FILE_BYTES
}

/// Stream a file through SHA-256 in fixed-size chunks so the whole file never
/// needs to live in a single `Vec<u8>` just to compute its content hash.
#[cfg(test)]
fn hash_file(path: &Path) -> std::io::Result<String> {
    hash_file_cancellable(path, &|| false).map_err(std::io::Error::other)
}

pub(crate) fn hash_file_cancellable(
    path: &Path,
    should_cancel: &(impl Fn() -> bool + ?Sized),
) -> Result<String, String> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|error| format!("Read error: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        if should_cancel() {
            return Err("Import cancelled".to_string());
        }
        let n = file
            .read(&mut buf)
            .map_err(|error| format!("Read error: {error}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

// The hash pass already streamed the entire file. Decoders read from the path,
// so materializing another full RAF just to obtain its length wastes both I/O
// and memory. Check after hashing and again after decoding, before registration.
fn verify_import_source(
    path: &Path,
    original: &fs::Metadata,
    should_cancel: &(impl Fn() -> bool + ?Sized),
) -> Result<(), String> {
    if should_cancel() {
        return Err("Import cancelled".to_string());
    }
    let current = fs::metadata(path).map_err(|error| format!("Stat error: {error}"))?;
    #[cfg(unix)]
    let replaced = {
        use std::os::unix::fs::MetadataExt;
        current.dev() != original.dev()
            || current.ino() != original.ino()
            || current.ctime() != original.ctime()
            || current.ctime_nsec() != original.ctime_nsec()
    };
    #[cfg(not(unix))]
    let replaced = false;
    if replaced
        || current.len() != original.len()
        || current.modified().ok() != original.modified().ok()
    {
        return Err("Source changed during import".to_string());
    }
    Ok(())
}

fn enrich_image(
    db: &Database,
    file_path: &Path,
    app_data_dir: &Path,
    image_id: &str,
    ext: &str,
    decoded: Option<&crate::db_core::image_decode::DecodedImage>,
) {
    // Once the image/file rows are committed, finish this image's enrichment as
    // one logical unit. Cancellation is observed before that commit and again
    // before the next file, avoiding a permanently half-enriched unchanged row.
    if let Some(decoded) = decoded {
        let _ = thumbnails::generate_thumbnail_from_image(&decoded.image, app_data_dir, image_id);
        if let Some(metadata) = &decoded.raw_metadata {
            if let Ok(meta_json) = serde_json::to_string(metadata) {
                let _ = db.update_raw_metadata(image_id, &meta_json);
            }
        }
    } else {
        let _ = thumbnails::generate_thumbnail(file_path, app_data_dir, image_id);
    }

    let decoded_dims = decoded.map(|decoded| (decoded.image.width(), decoded.image.height()));
    run_source_detection(db, file_path, image_id, ext, decoded_dims);
    run_sidecar_detection(db, file_path, image_id);
    run_perceptual_hash(
        db,
        file_path,
        image_id,
        decoded.map(|decoded| &decoded.image),
    );
    run_color_metrics(
        db,
        file_path,
        image_id,
        decoded.map(|decoded| &decoded.image),
    );
}

fn run_source_detection(
    db: &Database,
    file_path: &Path,
    image_id: &str,
    ext: &str,
    override_dims: Option<(u32, u32)>,
) {
    let (width, height) = override_dims.unwrap_or_else(|| {
        super::image_decode::open_oriented(file_path)
            .map(|i| (i.width(), i.height()))
            .unwrap_or((0, 0))
    });

    if crate::extensions::is_raw_extension(ext) {
        let aspect_ratio = width as f64 / height.max(1) as f64;
        let orientation = if (aspect_ratio - 1.0).abs() < 0.05 {
            "square"
        } else if aspect_ratio > 1.0 {
            "landscape"
        } else {
            "portrait"
        };
        let megapixels = (width as f64 * height as f64) / 1_000_000.0;
        let _ = db.update_source_detection(
            image_id,
            Some("camera"),
            1.0,
            &serde_json::json!({"method": "raw_format"}).to_string(),
            Some(false),
            None,
            aspect_ratio,
            orientation,
            megapixels,
        );
        return;
    }

    let filename = file_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let png_chunks = if ext == "png" {
        read_png_text_chunks(file_path).unwrap_or_default()
    } else {
        vec![]
    };
    let detection = detect_source(filename, &png_chunks, file_path);

    let aspect_ratio = width as f64 / height.max(1) as f64;
    let orientation = if (aspect_ratio - 1.0).abs() < 0.05 {
        "square"
    } else if aspect_ratio > 1.0 {
        "landscape"
    } else {
        "portrait"
    };
    let megapixels = (width as f64 * height as f64) / 1_000_000.0;

    let _ = db.update_source_detection(
        image_id,
        detection.source_label.as_deref(),
        detection.confidence,
        &detection.to_evidence_json(),
        detection.is_ai_generated,
        detection.ai_prompt.as_deref(),
        aspect_ratio,
        orientation,
        megapixels,
    );
}

fn run_sidecar_detection(db: &Database, file_path: &Path, image_id: &str) {
    if let Some(sidecar_path) = sidecar::find_sidecar(file_path) {
        let _ = sidecar::link_sidecar_to_image(db, image_id, file_path, &sidecar_path, "sidecar");
    }
}

fn run_perceptual_hash(
    db: &Database,
    file_path: &Path,
    image_id: &str,
    preview: Option<&image::DynamicImage>,
) {
    let result = match preview {
        Some(img) => Ok(perceptual_hash::analyze_dynamic_image_perceptual_hash(
            image_id, img,
        )),
        None => perceptual_hash::analyze_image_perceptual_hash(image_id, file_path),
    };

    if let Ok(hash) = result {
        let _ = db.store_image_perceptual_hash(&hash);
    }
}

fn run_color_metrics(
    db: &Database,
    file_path: &Path,
    image_id: &str,
    preview: Option<&image::DynamicImage>,
) {
    let result = match preview {
        Some(img) => Ok(color::analyze_dynamic_image_color_metrics(image_id, img)),
        None => color::analyze_image_color_metrics(image_id, file_path),
    };

    if let Ok(metrics) = result {
        let _ = db.store_image_color_metrics(&metrics);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn raw_module_default_is_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();

        // module_raw defaults to enabled when the setting is absent (v1 un-gate),
        // and an explicit user override to "false" still disables it.
        assert!(is_module_raw_enabled(&db));
        db.set_setting("module_raw", "false").unwrap();
        assert!(!is_module_raw_enabled(&db));
        db.set_setting("module_raw", "true").unwrap();
        assert!(is_module_raw_enabled(&db));
    }

    #[test]
    fn hash_file_matches_in_memory_hash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob.bin");
        let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::File::create(&path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();

        // Streaming hash must equal the whole-buffer hash for the same content.
        assert_eq!(hash_file(&path).unwrap(), compute_hash(&bytes));
    }

    #[test]
    fn hash_file_handles_empty_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.bin");
        std::fs::File::create(&path).unwrap();
        assert_eq!(hash_file(&path).unwrap(), compute_hash(&[]));
    }

    #[test]
    fn streaming_hash_stops_between_chunks_when_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.bin");
        std::fs::write(&path, vec![7_u8; 256 * 1024]).unwrap();
        let checks = AtomicUsize::new(0);

        let result = hash_file_cancellable(&path, &|| checks.fetch_add(1, Ordering::SeqCst) >= 1);

        assert_eq!(result.unwrap_err(), "Import cancelled");
        assert_eq!(checks.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn import_rechecks_cancellation_and_changed_files_after_hashing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.raf");
        std::fs::write(&path, [7; 128]).unwrap();
        let metadata = fs::metadata(&path).unwrap();
        verify_import_source(&path, &metadata, &|| false).unwrap();
        assert_eq!(
            verify_import_source(&path, &metadata, &|| true).unwrap_err(),
            "Import cancelled"
        );
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(12345),
        )
        .unwrap();
        assert_eq!(
            verify_import_source(&path, &metadata, &|| false).unwrap_err(),
            "Source changed during import"
        );
        drop(file);
        let metadata = fs::metadata(&path).unwrap();
        std::fs::write(&path, [7; 256]).unwrap();
        assert_eq!(
            verify_import_source(&path, &metadata, &|| false).unwrap_err(),
            "Source changed during import"
        );
    }

    #[test]
    fn staged_image_registers_to_the_canonical_id_after_a_hash_race() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let existing = Image {
            id: "canonical-image".to_string(),
            sha256_hash: "shared-hash".to_string(),
            width: 16,
            height: 16,
            format: "jpg".to_string(),
            file_size: 4,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            imported_at: "2026-01-01T00:00:00Z".to_string(),
            ai_prompt: None,
            raw_metadata: None,
        };
        db.insert_image(&existing).unwrap();

        let (staged, _) = stage_image_record(
            &dir.path().join("duplicate.jpg"),
            &existing.sha256_hash,
            "jpg",
            4,
            false,
            true,
            &|| false,
        )
        .unwrap();
        assert_ne!(staged.id, existing.id);

        let file_record = ImageFile {
            id: "race-file".to_string(),
            image_id: staged.id.clone(),
            path: "/library/duplicate.jpg".to_string(),
            last_seen_at: "2026-01-01T00:00:00Z".to_string(),
            missing_at: None,
            last_seen_size: Some(4),
            last_seen_mtime: None,
        };
        let image_id = db
            .register_image_with_file_link(
                &staged,
                ImageFileLink::InsertFile {
                    file: file_record,
                    library_member: true,
                },
            )
            .unwrap();

        assert_eq!(image_id, existing.id);
        // The deduped insert must not leave a second image or media asset row.
        let conn = db.conn.lock();
        let images: i64 = conn
            .query_row("SELECT COUNT(*) FROM images", [], |row| row.get(0))
            .unwrap();
        let media_assets: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_assets", [], |row| row.get(0))
            .unwrap();
        let file_image_id: String = conn
            .query_row(
                "SELECT image_id FROM image_files WHERE id = 'race-file'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        drop(conn);
        assert_eq!(images, 1);
        assert_eq!(media_assets, 1);
        assert_eq!(file_image_id, existing.id);
    }

    /// Realistic full-migration DB with a RAISE(ABORT) trigger on
    /// `image_files` inserts to inject a mid-transaction constraint failure.
    fn db_with_failing_image_file_insert() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        {
            let conn = db.conn.lock();
            conn.execute_batch(
                "CREATE TRIGGER fail_image_file_insert
                 BEFORE INSERT ON image_files
                 BEGIN
                     SELECT RAISE(ABORT, 'forced image file failure');
                 END;",
            )
            .unwrap();
        }
        (dir, db)
    }

    fn write_png(path: &Path, seed: u8) {
        let img = image::RgbImage::from_fn(8, 8, |x, y| {
            image::Rgb([seed.wrapping_add(x as u8), seed.wrapping_add(y as u8), 255])
        });
        image::DynamicImage::ImageRgb8(img)
            .save_with_format(path, image::ImageFormat::Png)
            .unwrap();
    }

    fn count_rows(db: &Database, sql: &str) -> i64 {
        db.conn.lock().query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn failed_file_link_leaves_no_orphaned_image_rows() {
        let (dir, db) = db_with_failing_image_file_insert();
        let app_data_dir = dir.path().join("app-data");
        let png_path = dir.path().join("orphan-check.png");
        write_png(&png_path, 1);

        let result = import_file(&db, &png_path, &app_data_dir);

        assert!(result.is_err());
        // The image, its media asset, and the file row must commit together
        // or not at all: no orphaned image row without a file link.
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM images"), 0);
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM media_assets"), 0);
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM image_files"), 0);
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM media_files"), 0);
    }

    #[test]
    fn failed_repoint_leaves_the_previous_image_linkage_intact() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");
        let png_path = dir.path().join("changing.png");
        write_png(&png_path, 2);

        let original_id = import_file(&db, &png_path, &app_data_dir).unwrap().unwrap();

        // New content at the same path: a repoint to a replacement image.
        write_png(&png_path, 3);
        {
            let conn = db.conn.lock();
            conn.execute_batch(
                "CREATE TRIGGER fail_image_file_update
                 BEFORE UPDATE ON image_files
                 BEGIN
                     SELECT RAISE(ABORT, 'forced repoint failure');
                 END;",
            )
            .unwrap();
        }

        let result = sync_file(&db, &png_path, &app_data_dir);

        assert!(result.is_err());
        // The replacement image must not survive the failed repoint, and the
        // file row must still reference the original image.
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM images"), 1);
        assert_eq!(count_rows(&db, "SELECT COUNT(*) FROM media_assets"), 1);
        let path_string = png_path.to_string_lossy().to_string();
        let linked_image_id: String = db
            .conn
            .lock()
            .query_row(
                "SELECT image_id FROM image_files WHERE path = ?1",
                params![path_string],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(linked_image_id, original_id);
    }

    #[test]
    fn failed_touch_is_surfaced_instead_of_reporting_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");
        let png_path = dir.path().join("touchy.png");
        write_png(&png_path, 4);

        import_file(&db, &png_path, &app_data_dir).unwrap().unwrap();

        {
            let conn = db.conn.lock();
            conn.execute_batch(
                "CREATE TRIGGER fail_image_file_touch
                 BEFORE UPDATE ON image_files
                 BEGIN
                     SELECT RAISE(ABORT, 'forced touch failure');
                 END;",
            )
            .unwrap();
        }

        // The file is unchanged, so the sync would normally report Ok(Changed
        // -> Unchanged) after touching the row; the failed write must be
        // surfaced instead of silently claiming success.
        let result = sync_file(&db, &png_path, &app_data_dir);
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("forced touch failure"));
    }

    #[test]
    fn pdf_import_returns_image_id() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");

        let pdf_path = dir.path().join("report.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.4 minimal").unwrap();

        let image_id = import_file(&db, &pdf_path, &app_data_dir).unwrap().unwrap();
        let items = db.list_images(10, 0).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].image.id, image_id);
        assert_eq!(items[0].image.format, "pdf");
        assert_eq!(items[0].image.width, 1200);
        assert_eq!(items[0].image.height, 1200);
    }

    #[test]
    fn pdf_import_generates_preview_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");

        let pdf_path = dir.path().join("previewable.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.7 preview").unwrap();

        let image_id = import_file(&db, &pdf_path, &app_data_dir).unwrap().unwrap();

        assert!(crate::db_core::thumbnails::thumbnail_path(&app_data_dir, &image_id).exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn changed_pdf_content_generates_a_preview_for_the_replacement_image() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");
        let pdf_path = dir.path().join("changing.pdf");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdf/sample_two_page.pdf");
        std::fs::copy(&fixture, &pdf_path).unwrap();

        let original_id = import_file(&db, &pdf_path, &app_data_dir).unwrap().unwrap();
        let mut changed = std::fs::read(&fixture).unwrap();
        changed.extend_from_slice(b"\n% changed content\n");
        std::fs::write(&pdf_path, changed).unwrap();

        let outcome = sync_file(&db, &pdf_path, &app_data_dir).unwrap();
        let replacement_id = match outcome {
            SyncOutcome::ContentChanged { image_id } => image_id,
            other => panic!("expected changed PDF content, got {other:?}"),
        };

        assert_ne!(replacement_id, original_id);
        assert!(
            crate::db_core::thumbnails::thumbnail_path(&app_data_dir, &replacement_id).exists()
        );
    }

    #[test]
    fn pdf_import_populates_media_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");

        let pdf_path = dir.path().join("manual.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.4 manual test").unwrap();

        let image_id = import_file(&db, &pdf_path, &app_data_dir).unwrap().unwrap();
        let media_asset_id = db.media_asset_id_for_image_id(&image_id).unwrap().unwrap();
        assert!(media_asset_id.starts_with("ma_"));

        let (media_type, media_asset_path_count): (String, u32) = {
            let conn = db.conn.lock();
            let media_type: String = conn
                .query_row(
                    "SELECT media_type FROM media_assets WHERE id = ?1",
                    params![&media_asset_id],
                    |row| row.get(0),
                )
                .unwrap();
            let media_asset_path_count: u32 = conn
                .query_row(
                    "SELECT COUNT(*) FROM media_files WHERE media_asset_id = ?1",
                    params![&media_asset_id],
                    |row| row.get(0),
                )
                .unwrap();
            (media_type, media_asset_path_count)
        };

        assert_eq!(media_type, "pdf");
        assert_eq!(media_asset_path_count, 1);
    }

    #[test]
    fn pdf_import_rejects_invalid_pdf_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let app_data_dir = dir.path().join("app-data");

        let pdf_path = dir.path().join("broken.pdf");
        std::fs::write(&pdf_path, b"not-a-pdf").unwrap();

        let result = import_file(&db, &pdf_path, &app_data_dir);
        assert!(result.is_err());

        let items = db.list_images(10, 0).unwrap();
        assert_eq!(items.len(), 0);
    }

    #[test]
    fn import_size_within_limit_boundary() {
        assert!(import_size_within_limit(0));
        assert!(import_size_within_limit(MAX_IMPORT_FILE_BYTES));
        assert!(!import_size_within_limit(MAX_IMPORT_FILE_BYTES + 1));
    }
}
