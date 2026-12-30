use std::sync::Arc;

use review::ReviewError;
use review::app::{App, OpenMr, SettingsView};
use review::host::{Decision, LineSide};
use review::progress::Progress;
use review::store::{MrKey, PendingComment, RecentMr};
use tauri::State;

pub type AppState = Arc<App>;

/// Git and HTTP calls block, so they run off the thread that serves the window.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ReviewError> + Send + 'static,
) -> Result<T, ReviewError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| ReviewError::Invalid(format!("background task failed: {e}")))?
}

#[tauri::command]
pub async fn get_settings(app: State<'_, AppState>) -> Result<SettingsView, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.get_settings()).await
}

#[tauri::command]
pub async fn save_settings(
    app: State<'_, AppState>,
    server_url: String,
    token: Option<String>,
) -> Result<(), ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.save_settings(&server_url, token.as_deref())).await
}

#[tauri::command]
pub async fn open_mr(app: State<'_, AppState>, url: String) -> Result<OpenMr, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.open_mr(&url)).await
}

#[tauri::command]
pub async fn recent(app: State<'_, AppState>) -> Result<Vec<RecentMr>, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.recent()).await
}

#[tauri::command]
pub async fn list_comments(
    app: State<'_, AppState>,
    key: MrKey,
) -> Result<Vec<PendingComment>, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.list_comments(&key)).await
}

#[tauri::command]
pub async fn set_reviewed(
    app: State<'_, AppState>,
    key: MrKey,
    change_id: String,
    reviewed: bool,
) -> Result<Progress, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.set_reviewed(&key, &change_id, reviewed)).await
}

#[tauri::command]
pub async fn add_line_comment(
    app: State<'_, AppState>,
    key: MrKey,
    change_id: String,
    side: LineSide,
    line: u32,
    body: String,
) -> Result<i64, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.add_line_comment(&key, &change_id, side, line, &body)).await
}

#[tauri::command]
pub async fn set_general_comment(
    app: State<'_, AppState>,
    key: MrKey,
    body: String,
) -> Result<(), ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.set_general_comment(&key, &body)).await
}

#[tauri::command]
pub async fn edit_comment(
    app: State<'_, AppState>,
    id: i64,
    body: String,
) -> Result<(), ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.edit_comment(id, &body)).await
}

#[tauri::command]
pub async fn delete_comment(app: State<'_, AppState>, id: i64) -> Result<(), ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.delete_comment(id)).await
}

#[tauri::command]
pub async fn submit(
    app: State<'_, AppState>,
    key: MrKey,
    decision: Decision,
) -> Result<(), ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.submit(&key, decision)).await
}

#[tauri::command]
pub async fn read_file(
    app: State<'_, AppState>,
    key: MrKey,
    path: String,
) -> Result<String, ReviewError> {
    let a = app.inner().clone();
    blocking(move || a.read_file(&key, &path)).await
}
