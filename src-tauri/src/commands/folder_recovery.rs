use crate::{
    services::folder_recovery::{self, Preview, Request},
    AppState,
};
use tauri::{AppHandle, Manager};

#[tauri::command]
pub async fn preview_folder_recovery(app: AppHandle, request: Request) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        folder_recovery::preview(&app.state::<AppState>().db, &request)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn apply_folder_recovery(
    app: AppHandle,
    request: Request,
    token: String,
) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        folder_recovery::apply(&state.db, &state.action_manager, &request, &token)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn recovery_folders(
    state: tauri::State<'_, AppState>,
    source_id: String,
) -> Result<Vec<String>, String> {
    let c = state.db.conn.lock();
    let mut stmt = c
        .prepare("SELECT relative_path FROM referenced_files WHERE source_id=?1")
        .map_err(|e| e.to_string())?;
    let paths = stmt
        .query_map([source_id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut folders = std::collections::BTreeSet::new();
    for path in paths {
        let path = path.map_err(|e| e.to_string())?;
        for (i, _) in path.match_indices('/') {
            folders.insert(path[..i].to_owned());
        }
    }
    Ok(folders.into_iter().collect())
}
