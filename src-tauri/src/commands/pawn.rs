use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::inc_parser::{index_include_dirs, parse_inc_file, IncFileInfo, IncIndex};
use crate::{filesystem, resource_include_dir, AppState};

/// Разбирает отдельный Pawn include-файл.
#[tauri::command]
pub fn parse_include_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<IncFileInfo, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state
        .inner()
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    let path =
        filesystem::resolve_absolute_file_path(&active_root, PathBuf::from(path).as_path(), false)?;

    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("inc"))
    {
        return Err("Ожидается файл с расширением .inc".into());
    }

    parse_inc_file(&path)
}

/// Индексирует Pawn include-директории проекта.
#[tauri::command]
pub fn index_includes(
    dirs: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<IncIndex, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state.inner().active_project_root()?;
    let mut paths: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        let root = active_root
            .as_ref()
            .ok_or_else(|| "Сначала открой проект".to_string())?;

        let path =
            filesystem::resolve_absolute_directory_path(root, PathBuf::from(dir).as_path(), true)?;

        if path.is_dir() && !paths.contains(&path) {
            paths.push(path);
        }
    }

    // Встроенные include приложения не принадлежат проекту,
    // поэтому добавляем их отдельно.
    if let Some(bundled) = resource_include_dir(&app) {
        paths.insert(0, bundled);
    }

    Ok(index_include_dirs(&paths))
}