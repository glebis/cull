use tauri::AppHandle;

use crate::dictation;

#[tauri::command]
pub async fn start_dictation(
    app: AppHandle,
    locale: Option<String>,
    today: Option<bool>,
    session: Option<u32>,
) -> Result<(), String> {
    let locale = locale.unwrap_or_else(|| "en-US".to_string());
    dictation::start_dictation_native(&app, &locale, today.unwrap_or(false), session)
}

#[tauri::command]
pub async fn stop_dictation(session: Option<u32>, discard: Option<bool>) -> Result<(), String> {
    dictation::stop_dictation_native(session, discard.unwrap_or(false))
}
