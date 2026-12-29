use crate::AppState;
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub async fn backfill_raw_previews(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<u32, String> {
    let db = &state.db;
    let app_data_dir = &state.app_data_dir;

    let raw_exts: Vec<String> = crate::extensions::RAW_EXTENSIONS
        .iter()
        .map(|e| format!("'{}'", e))
        .collect();
    let in_clause = raw_exts.join(",");

    let images: Vec<(String, String)> = {
        let conn = db.conn.lock();
        let query = format!(
            "SELECT i.id, f.path FROM images i
             JOIN image_files f ON f.image_id = i.id AND f.missing_at IS NULL
             WHERE i.format IN ({}) AND i.width = 0
             GROUP BY i.id",
            in_clause
        );
        let mut stmt = conn.prepare(&query).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.filter_map(|r| r.ok()).collect()
    };

    let total = images.len() as u32;
    let mut backfilled = 0u32;

    for (i, (image_id, path_str)) in images.iter().enumerate() {
        let path = std::path::Path::new(path_str);
        if !path.exists() {
            continue;
        }

        match crate::raw::decode_raw_preview(path) {
            Ok(preview) => {
                let w = preview.image.width();
                let h = preview.image.height();
                let _ = crate::db_core::thumbnails::generate_thumbnail_from_image(
                    &preview.image,
                    app_data_dir,
                    image_id,
                );
                {
                    let conn = db.conn.lock();
                    let _ = conn.execute(
                        "UPDATE images SET width = ?1, height = ?2 WHERE id = ?3",
                        rusqlite::params![w, h, image_id],
                    );
                }
                if let Ok(meta_json) = serde_json::to_string(&preview.metadata) {
                    let _ = db.update_raw_metadata(image_id, &meta_json);
                }
                backfilled += 1;
            }
            Err(e) => {
                crate::safe_eprintln!("[backfill] Failed for {}: {}", path_str, e);
            }
        }

        let _ = app.emit(
            "backfill-progress",
            serde_json::json!({
                "current": i + 1, "total": total
            }),
        );
    }

    Ok(backfilled)
}

type SensorPreviewCache =
    std::collections::VecDeque<((std::path::PathBuf, u64, std::time::SystemTime), Vec<u8>)>;
pub(super) static SENSOR_RENDER_SLOT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static SENSOR_PREVIEWS: std::sync::Mutex<SensorPreviewCache> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
pub(super) static LATEST_SENSOR_REQUEST: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[tauri::command]
pub async fn get_raf_sensor_preview(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    image_id: String,
) -> Result<tauri::ipc::Response, String> {
    use std::sync::atomic::Ordering;
    if !crate::db_core::import::is_module_raw_enabled(&state.db) {
        return Err("RAW support is disabled".into());
    }
    let request = LATEST_SENSOR_REQUEST
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1);
    let _slot = SENSOR_RENDER_SLOT.lock().await;
    if request != LATEST_SENSOR_REQUEST.load(Ordering::SeqCst) {
        return Err("RAW preview request was superseded".into());
    }
    let path = std::path::PathBuf::from(super::files::resolve_image_original_path_for_db(
        &state.db, &image_id,
    )?);
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("raf"))
    {
        return Err("Sensor preview currently supports Fuji RAF only".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let stamp = || -> Result<_, String> {
            let metadata = std::fs::metadata(&path).map_err(|e| format!("Cannot stat RAF: {e}"))?;
            Ok((
                path.clone(),
                metadata.len(),
                metadata.modified().map_err(|e| e.to_string())?,
            ))
        };
        let key = stamp()?;
        {
            let mut cache = SENSOR_PREVIEWS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = cache.iter().position(|(existing, _)| existing == &key) {
                let entry = cache.remove(index).expect("cache index just validated");
                let response = tauri::ipc::Response::new(entry.1.clone());
                cache.push_front(entry);
                return Ok(response);
            }
        }
        #[cfg(target_os = "macos")]
        let disk = {
            use tauri::Manager;
            crate::raw::preview_cache::Packet::new(
                app.path().app_cache_dir().ok().as_deref(),
                &path,
                "sensor",
                false,
            )
        };
        #[cfg(target_os = "macos")]
        if let Some(packet) = disk.as_ref().and_then(|d| d.read()) {
            if stamp()? == key {
                return Ok(tauri::ipc::Response::new(packet));
            }
            return Err("RAF changed during cache read".into());
        }
        let bytes = crate::raw::sensor::render_until(&path, || {
            request != LATEST_SENSOR_REQUEST.load(Ordering::SeqCst)
        })?;
        #[cfg(target_os = "macos")]
        if let Some(d) = disk {
            let _ = d.write(&bytes);
        }
        if stamp()? != key {
            return Err("RAF changed during rendering".into());
        }
        let mut cache = SENSOR_PREVIEWS.lock().unwrap_or_else(|e| e.into_inner());
        cache.push_front((key, bytes.clone()));
        cache.truncate(2);
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| format!("RAW preview worker failed: {e}"))?
}
