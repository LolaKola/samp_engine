use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::project::{create_project, open_project, ProjectInfo};
use crate::server_proc::server_status;
use crate::{resource_root_dir, AppState};

/// Запрещает переключение проекта при работающем SA-MP сервере.
fn ensure_server_stopped() -> Result<(), String> {
    if server_status().running {
        return Err(
            "Сначала остановите SA-MP сервер, прежде чем закрывать или переключать проект".into(),
        );
    }

    Ok(())
}

#[tauri::command]
pub fn create_new_project(
    parent_dir: String,
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    let res = resource_root_dir(&app);
    let parent = PathBuf::from(parent_dir);

    let info = create_project(&parent, &name, res.as_deref())?;

    state.inner().set_active_project_root(&info.root)?;

    Ok(info)
}

#[tauri::command]
pub fn open_existing_project(
    root: String,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    let info = open_project(PathBuf::from(&root).as_path())?;

    state.inner().set_active_project_root(&info.root)?;

    Ok(info)
}

/// Возвращает путь активного проекта или None, если проект не открыт.
#[tauri::command]
pub fn get_active_project(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let root = state.inner().active_project_root()?;

    Ok(root.map(|path| path.to_string_lossy().into_owned()))
}

/// Закрывает активный проект.
#[tauri::command]
pub fn close_active_project(state: State<'_, AppState>) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    ensure_server_stopped()?;

    state.inner().clear_active_project_root()
}
