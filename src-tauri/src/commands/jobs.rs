//! Управление фоновыми заданиями приложения.

use tauri::State;

use crate::jobs::BackgroundJobSnapshot;
use crate::AppState;

/// Возвращает список активных и недавно завершённых заданий.
#[tauri::command]
pub fn list_background_jobs(
    state: State<'_, AppState>,
) -> Result<Vec<BackgroundJobSnapshot>, String> {
    state.inner().jobs.list()
}

/// Возвращает актуальное состояние одного задания.
#[tauri::command]
pub fn get_background_job(
    id: String,
    state: State<'_, AppState>,
) -> Result<BackgroundJobSnapshot, String> {
    state.inner().jobs.get(&id)
}

/// Запрашивает безопасную отмену задания.
#[tauri::command]
pub fn cancel_background_job(
    id: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    state.inner().jobs.cancel(&app, &id)
}

/// Удаляет только завершённые задания из истории.
#[tauri::command]
pub fn clear_finished_background_jobs(
    state: State<'_, AppState>,
) -> Result<usize, String> {
    state.inner().jobs.clear_finished()
}

/// Подтверждает получение результата и освобождает его из памяти JobManager.
#[tauri::command]
pub fn acknowledge_background_job_result(
    id: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<BackgroundJobSnapshot, String> {
    state.inner().jobs.acknowledge_result(&app, &id)
}
