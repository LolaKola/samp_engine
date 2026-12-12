use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::project::{
    append_log, create_project, list_project_tree, open_project, read_project_text, save_manifest,
    write_project_text, ProjectInfo, ProjectManifest, TreeNode, PROJECT_FILE,
};
use crate::server_proc::server_status;
use crate::{resource_include_dir, resource_root_dir, AppState};

/// Запрещает переключение проекта при работающем SA-MP сервере.
fn ensure_server_stopped() -> Result<(), String> {
    if server_status().running {
        return Err(
            "Сначала остановите SA-MP сервер, прежде чем закрывать или переключать проект".into(),
        );
    }

    Ok(())
}

/// Формирует список каталогов, в которых Pawn Include Index
/// должен искать подключаемые .inc-файлы.
fn pawn_include_dirs(info: &ProjectInfo, app: &AppHandle) -> Vec<PathBuf> {
    let root = PathBuf::from(&info.root);

    let mut directories = Vec::new();

    for configured_path in &info.manifest.settings.include_paths {
        if configured_path.trim().is_empty() {
            continue;
        }

        let path = PathBuf::from(configured_path);

        let resolved = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };

        if !directories.contains(&resolved) {
            directories.push(resolved);
        }
    }

    // Встроенные include приложения не принадлежат проекту,
    // поэтому добавляем их отдельным разрешённым каталогом.
    if let Some(bundled) = resource_include_dir(app) {
        if !directories.contains(&bundled) {
            directories.insert(0, bundled);
        }
    }

    directories.sort();
    directories.dedup();

    directories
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

    state.inner().initialize_pawn_workspace(
        &info.root,
        pawn_include_dirs(&info, &app),
        app.clone(),
    )?;

    Ok(info)
}

#[tauri::command]
pub fn open_existing_project(
    root: String,
    app: AppHandle,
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

    state.inner().initialize_pawn_workspace(
        &info.root,
        pawn_include_dirs(&info, &app),
        app.clone(),
    )?;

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

/// Сохраняет manifest активного проекта.
#[tauri::command]
pub fn save_project_manifest(
    root: String,
    manifest: ProjectManifest,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    save_manifest(&active_root, &manifest)
}

/// Читает файл активного проекта.
#[tauri::command]
pub fn read_project_file(
    root: String,
    relative_path: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    read_project_text(&active_root, &relative_path)
}

/// Записывает файл активного проекта.
#[tauri::command]
pub fn write_project_file(
    root: String,
    relative_path: String,
    content: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    write_project_text(&active_root, &relative_path, &content)
}

/// Возвращает дерево файлов активного проекта.
#[tauri::command]
pub fn project_tree(
    root: String,
    max_depth: Option<u32>,
    state: State<'_, AppState>,
) -> Result<Vec<TreeNode>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    // Не позволяем запросить чрезмерно глубокий обход дерева.
    let max_depth = max_depth.unwrap_or(5).min(10);

    list_project_tree(&active_root, max_depth)
}

/// Добавляет запись в журнал активного проекта.
#[tauri::command]
pub fn log_message(
    root: String,
    file: String,
    message: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    append_log(&active_root, &file, &message)
}

/// Возвращает имя manifest-файла проекта.
#[tauri::command]
pub fn project_file_name() -> String {
    PROJECT_FILE.into()
}
