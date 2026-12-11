use crate::server_proc::{
    read_server_log, server_metrics, server_status, start_server, stop_server, ServerMetrics,
    ServerStatus,
};
use crate::AppState;
use tauri::State;

/// Запускает SA-MP сервер активного проекта.
#[tauri::command]
pub fn start_samp_server(root: String, state: State<'_, AppState>) -> Result<ServerStatus, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    start_server(&active_root)
}

/// Останавливает SA-MP сервер.
#[tauri::command]
pub fn stop_samp_server(state: State<'_, AppState>) -> Result<ServerStatus, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    stop_server()
}

/// Возвращает текущее состояние SA-MP сервера.
#[tauri::command]
pub fn get_server_status() -> ServerStatus {
    server_status()
}

/// Возвращает показатели нагрузки SA-MP сервера.
#[tauri::command]
pub fn get_server_metrics() -> ServerMetrics {
    server_metrics()
}

/// Читает лог активного проекта.
#[tauri::command]
pub fn get_server_log(
    root: String,
    max_bytes: Option<usize>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    read_server_log(&active_root, max_bytes.unwrap_or(64_000))
}
