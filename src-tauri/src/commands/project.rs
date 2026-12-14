use std::path::PathBuf;

use tauri::{AppHandle, State};

use crate::project::{
    append_log, create_project, list_project_tree, open_project, read_project_text,
    recover_generated_artifact_transaction, save_generated_artifact_bundle, save_manifest,
    validate_generated_artifacts, write_project_text, GeneratedArtifactsValidation, ProjectInfo,
    ProjectManifest, TreeNode, PROJECT_FILE,
};

use crate::server_proc::server_status;
use crate::visual::compiler::backend::PawnGeneratedSource;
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
    // Отмена до lock позволяет worker-ам остановиться и освободить lifecycle.
    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    // Повторная отмена закрывает гонку с задачей, поставленной одновременно.
    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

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
    // Отмена до lock позволяет worker-ам остановиться и освободить lifecycle.
    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    // Повторная отмена закрывает гонку с задачей, поставленной одновременно.
    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

    ensure_server_stopped()?;

    // ------------------------------------------------------------------------
    // CRASH RECOVERY
    // ------------------------------------------------------------------------
    //
    // До чтения Manifest восстанавливаем незавершённую транзакцию.
    // Это важно: Manifest и артефакты должны относиться к одной revision.
    //

    let requested_root = PathBuf::from(&root);

    recover_generated_artifact_transaction(&requested_root)?;

    // ------------------------------------------------------------------------
    // OPEN PROJECT
    // ------------------------------------------------------------------------

    let info = open_project(&requested_root)?;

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
pub fn close_active_project(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    // Отмена до lock позволяет остановить активный pawncc child process.
    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    state.inner().jobs.cancel_scope(&app, BackgroundJobScope::Project)?;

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

// ============================================================================
// GENERATED ARTIFACT BUNDLE COMMANDS
// ============================================================================

/// Сохраняет согласованный набор:
/// - Visual Graph;
/// - Rust Generated Pawn;
/// - Generated SourceMap.
///
/// Backend повторно генерирует Pawn из полученного Graph
/// и сравнивает результат с данными Frontend.
/// Это не позволяет сохранить несовместимые Graph / Pawn / SourceMap.
#[tauri::command]
pub fn save_visual_artifact_bundle(
    root: String,
    graph_content: String,
    generated_source: PawnGeneratedSource,
    state: State<'_, AppState>,
) -> Result<GeneratedArtifactsValidation, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    // ------------------------------------------------------------------------
    // BACKEND CODEGEN VERIFICATION
    // ------------------------------------------------------------------------

    let verified_source =
        crate::commands::visual::generate_pawn_with_source_map_from_json(graph_content.clone())?;

    if verified_source != generated_source {
        return Err(
            "Сохранение отклонено: Generated Pawn или SourceMap не соответствуют Visual Graph."
                .into(),
        );
    }

    // ------------------------------------------------------------------------
    // SAVE BUNDLE
    // ------------------------------------------------------------------------

    save_generated_artifact_bundle(&active_root, &graph_content, &generated_source)
}

/// Проверяет актуальность сохранённых Generated Artifacts.
#[tauri::command]
pub fn validate_visual_artifact_bundle(
    root: String,
    state: State<'_, AppState>,
) -> Result<GeneratedArtifactsValidation, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    validate_generated_artifacts(&active_root, None, None)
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
