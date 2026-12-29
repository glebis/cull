use crate::db_core::models::{MediaAsset, MediaFile, PdfPage};
use crate::AppState;
use tauri::State;

#[tauri::command]
pub async fn list_media_assets(
    state: State<'_, AppState>,
    media_type: Option<String>,
    limit: u32,
    offset: u32,
) -> Result<Vec<MediaAsset>, String> {
    state
        .db
        .list_media_assets(media_type.as_deref(), limit, offset)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_media_asset(
    state: State<'_, AppState>,
    media_asset_id: String,
) -> Result<Option<MediaAsset>, String> {
    state
        .db
        .media_asset(&media_asset_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_media_asset_for_image(
    state: State<'_, AppState>,
    image_id: String,
) -> Result<Option<MediaAsset>, String> {
    state
        .db
        .media_asset_for_image(&image_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_media_files(
    state: State<'_, AppState>,
    media_asset_id: String,
) -> Result<Vec<MediaFile>, String> {
    state
        .db
        .list_media_files(&media_asset_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_pdf_pages(
    state: State<'_, AppState>,
    media_asset_id: String,
) -> Result<Vec<PdfPage>, String> {
    let pages = state
        .db
        .list_pdf_pages(&media_asset_id)
        .map_err(|e| e.to_string())?;
    // Legacy imports on Macs without PDFium have no page records.
    #[cfg(target_os = "macos")]
    if pages.is_empty() {
        let db = state.db.clone();
        let data = state.app_data_dir.clone();
        return tauri::async_runtime::spawn_blocking(move || {
            recover_pdf_pages(&db, &media_asset_id, &data)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(pages)
}

#[cfg(target_os = "macos")]
fn recover_pdf_pages(
    db: &crate::db_core::db::Database,
    id: &str,
    data: &std::path::Path,
) -> Result<Vec<PdfPage>, String> {
    let Ok((asset, path)) = pdf_source(db, id) else {
        return Ok(Vec::new());
    };
    crate::db_core::import::persist_pdf_media_metadata(db, &path, &asset.primary_image_id)?;
    let pages = db.list_pdf_pages(id).map_err(|e| e.to_string())?;
    // A previous ImageIO preview may have the wrong crop or orientation.
    if !pages.is_empty() && uuid::Uuid::parse_str(&asset.primary_image_id).is_ok() {
        if let Ok(cover) =
            crate::db_core::image_decode::decode_pdf_preview_with_platform(&path, 1200)
        {
            let _ = crate::db_core::thumbnails::generate_thumbnail_from_image(
                &cover,
                data,
                &asset.primary_image_id,
            );
        }
    }
    Ok(pages)
}

#[cfg(target_os = "macos")]
fn pdf_source(
    db: &crate::db_core::db::Database,
    id: &str,
) -> Result<(MediaAsset, std::path::PathBuf), String> {
    let asset = db
        .media_asset(id)
        .map_err(|e| e.to_string())?
        .filter(|a| a.media_type == "pdf")
        .ok_or("Unknown PDF asset")?;
    let path = db
        .list_media_files(id)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|file| file.missing_at.is_none())
        .map(|file| std::path::PathBuf::from(file.path))
        .find(|path| path.is_file())
        .ok_or("PDF unavailable")?;
    Ok((asset, path))
}

#[tauri::command]
pub async fn render_pdf_page(
    state: State<'_, AppState>,
    media_asset_id: String,
    page_index: u32,
    edge: u32,
) -> Result<tauri::ipc::Response, String> {
    #[cfg(target_os = "macos")]
    {
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let permit = SLOTS.acquire().await.map_err(|e| e.to_string())?;
        let db = state.db.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            let (_, path) = pdf_source(&db, &media_asset_id)?;
            crate::db_core::pdf::render(&path, page_index, edge).map(tauri::ipc::Response::new)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    Err("Native PDF rendering unavailable".into())
}

#[cfg(test)]
mod tests {
    use crate::db_core::db::Database;
    use crate::db_core::models::Image;
    use tempfile::tempdir;

    #[cfg(target_os = "macos")]
    #[test]
    fn pdf_loupe_import_and_legacy_recovery_render_each_page() {
        use crate::db_core::{import::import_file, pdf::render};
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/pdf/mixed-3-pages.pdf");
        let before = std::fs::read(&source).unwrap();
        let image = import_file(&db, &source, dir.path()).unwrap().unwrap();
        let asset = db.media_asset_for_image(&image).unwrap().unwrap();
        assert_eq!(asset.page_count, Some(3));
        assert_eq!(db.list_pdf_pages(&asset.id).unwrap().len(), 3);
        db.clear_pdf_pages(&asset.id).unwrap();
        let pages = super::recover_pdf_pages(&db, &asset.id, dir.path()).unwrap();
        assert_eq!(pages.len(), 3);
        let (_, path) = super::pdf_source(&db, &asset.id).unwrap();
        for (page, (w, h)) in pages.iter().zip([(480., 320.), (320., 480.), (550., 180.)]) {
            assert_eq!((page.width_points, page.height_points), (Some(w), Some(h)));
            let img =
                image::load_from_memory(&render(&path, page.page_index, 1024).unwrap()).unwrap();
            assert!((img.width() as f64 / img.height() as f64 - w / h).abs() < 0.01);
        }
        assert!(render(&path, 3, 1024).is_err());
        assert_eq!(std::fs::read(source).unwrap(), before);
    }

    #[test]
    fn media_queries_roundtrip() {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("media.db")).unwrap();

        db.insert_image(&Image {
            id: "image-1".to_string(),
            sha256_hash: "sha256".to_string(),
            width: 640,
            height: 480,
            format: "png".to_string(),
            file_size: 42,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            imported_at: "2026-01-01T00:00:00Z".to_string(),
            ai_prompt: None,
            raw_metadata: None,
        })
        .unwrap();

        let media_asset_id = "ma_image-1";
        db.insert_media_asset(&crate::db_core::models::MediaAsset {
            id: media_asset_id.to_string(),
            media_type: "image".to_string(),
            primary_image_id: "image-1".to_string(),
            sha256_hash: "sha256".to_string(),
            format: "png".to_string(),
            file_size: 42,
            page_count: None,
            title: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            imported_at: "2026-01-01T00:00:00Z".to_string(),
        })
        .unwrap();

        db.insert_media_file(&crate::db_core::models::MediaFile {
            id: "mf_image-1".to_string(),
            media_asset_id: media_asset_id.to_string(),
            path: "/tmp/image.png".to_string(),
            last_seen_at: "2026-01-01T00:00:00Z".to_string(),
            missing_at: None,
            last_seen_size: None,
            last_seen_mtime: None,
        })
        .unwrap();

        db.upsert_pdf_page(&crate::db_core::models::PdfPage {
            id: "pp_image-1_0".to_string(),
            media_asset_id: media_asset_id.to_string(),
            page_index: 0,
            width_points: Some(612.0),
            height_points: Some(792.0),
            thumbnail_path: None,
            preview_path: None,
            extracted_text: None,
            text_extracted_at: None,
        })
        .unwrap();

        assert_eq!(db.list_media_assets(None, 10, 0).unwrap().len(), 1);
        assert_eq!(
            db.media_asset(media_asset_id).unwrap().unwrap().media_type,
            "image"
        );
        assert_eq!(
            db.media_asset_for_image("image-1").unwrap().unwrap().id,
            media_asset_id
        );
        assert_eq!(db.list_media_files(media_asset_id).unwrap().len(), 1);
        assert_eq!(db.list_pdf_pages(media_asset_id).unwrap().len(), 1);
    }
}
