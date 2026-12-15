use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::project::{
    append_log, create_project, list_project_tree, open_project, read_project_text,
    recover_generated_artifact_transaction, save_generated_artifact_bundle, save_manifest,
    validate_generated_artifacts, write_project_text, GeneratedArtifactsValidation, ProjectInfo,
    ProjectManifest, TreeNode, PROJECT_FILE,
};

use crate::jobs::BackgroundJobScope;
use crate::server_proc::server_status;
use crate::visual::compiler::backend::{PawnGeneratedSource, PawnWriter};
use crate::{resource_include_dir, resource_root_dir, AppState, ProjectSessionSnapshot};

/// Проверяет fencing token для новых session-aware IPC-вызовов.
///
/// Option сохраняет совместимость с прежними Tauri clients, которые ещё
/// не передают session_id.
fn verify_project_session(state: &AppState, session_id: Option<&str>) -> Result<(), String> {
    if let Some(session_id) = session_id {
        state.require_project_session(session_id)?;
    }

    Ok(())
}

/// Сравнивает только артефакты, которые реально сохраняются на диск.
///
/// Diagnostics и OptimizationReport являются метаданными ответа IPC.
/// Они не входят в Generated Artifact Bundle и не должны блокировать
/// сохранение правильной пары Pawn Source + SourceMap.
fn generated_artifacts_match(
    verified: &PawnGeneratedSource,
    submitted: &PawnGeneratedSource,
) -> bool {
    verified.source_map_version == submitted.source_map_version
        && verified.code == submitted.code
        && verified.source_map == submitted.source_map
}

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

/// Результат атомарного открытия проекта и создания Project Session.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSessionOpenResult {
    pub project: ProjectInfo,
    pub session: ProjectSessionSnapshot,
}

/// Общая реализация создания проекта для legacy и session-aware IPC.
fn create_project_session_internal(
    parent_dir: &str,
    name: &str,
    app: &AppHandle,
    state: &AppState,
) -> Result<ProjectSessionOpenResult, String> {
    // Запрашиваем отмену до lifecycle lock, чтобы остановить pawncc.
    state.jobs.cancel_scope(app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    // Повторная отмена закрывает гонку с задачей, поставленной одновременно.
    state.jobs.cancel_scope(app, BackgroundJobScope::Project)?;
    ensure_server_stopped()?;

    let resources = resource_root_dir(app);
    let parent = PathBuf::from(parent_dir);
    let project = create_project(&parent, name, resources.as_deref())?;

    state.set_active_project_root(&project.root)?;

    if let Err(error) = state.initialize_pawn_workspace(
        &project.root,
        pawn_include_dirs(&project, app),
        app.clone(),
    ) {
        let _ = state.clear_active_project_root();
        return Err(error);
    }

    let session = state.project_session_snapshot()?;

    Ok(ProjectSessionOpenResult { project, session })
}

/// Общая реализация открытия проекта и восстановления его транзакций.
fn open_project_session_internal(
    root: &str,
    app: &AppHandle,
    state: &AppState,
) -> Result<ProjectSessionOpenResult, String> {
    // Запрашиваем отмену до lifecycle lock, чтобы остановить pawncc.
    state.jobs.cancel_scope(app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    // Повторная отмена закрывает гонку с задачей, поставленной одновременно.
    state.jobs.cancel_scope(app, BackgroundJobScope::Project)?;
    ensure_server_stopped()?;

    // До чтения Manifest восстанавливаем незавершённую транзакцию.
    let requested_root = PathBuf::from(root);
    recover_generated_artifact_transaction(&requested_root)?;

    let project = open_project(&requested_root)?;
    state.set_active_project_root(&project.root)?;

    if let Err(error) = state.initialize_pawn_workspace(
        &project.root,
        pawn_include_dirs(&project, app),
        app.clone(),
    ) {
        let _ = state.clear_active_project_root();
        return Err(error);
    }

    let session = state.project_session_snapshot()?;

    Ok(ProjectSessionOpenResult { project, session })
}

/// Legacy API: возвращает только ProjectInfo.
#[tauri::command]
pub fn create_new_project(
    parent_dir: String,
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    create_project_session_internal(&parent_dir, &name, &app, state.inner())
        .map(|result| result.project)
}

/// Session-aware API: возвращает ProjectInfo и fencing token одним ответом.
#[tauri::command]
pub fn create_new_project_with_session(
    parent_dir: String,
    name: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectSessionOpenResult, String> {
    create_project_session_internal(&parent_dir, &name, &app, state.inner())
}

/// Legacy API: возвращает только ProjectInfo.
#[tauri::command]
pub fn open_existing_project(
    root: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectInfo, String> {
    open_project_session_internal(&root, &app, state.inner()).map(|result| result.project)
}

/// Session-aware API: возвращает ProjectInfo и fencing token одним ответом.
#[tauri::command]
pub fn open_existing_project_with_session(
    root: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectSessionOpenResult, String> {
    open_project_session_internal(&root, &app, state.inner())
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

/// Возвращает авторитетный snapshot текущей Project Session.
#[tauri::command]
pub fn get_project_session(state: State<'_, AppState>) -> Result<ProjectSessionSnapshot, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    state.inner().project_session_snapshot()
}

/// Закрывает активный проект.
#[tauri::command]
pub fn close_active_project(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ProjectSessionSnapshot, String> {
    // Отмена до lock позволяет остановить активный pawncc child process.
    state
        .inner()
        .jobs
        .cancel_scope(&app, BackgroundJobScope::Project)?;

    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    state
        .inner()
        .jobs
        .cancel_scope(&app, BackgroundJobScope::Project)?;

    ensure_server_stopped()?;

    state.inner().clear_active_project_root()?;
    state.inner().project_session_snapshot()
}

/// Сохраняет manifest активного проекта.
#[tauri::command]
pub fn save_project_manifest(
    root: String,
    manifest: ProjectManifest,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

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
    app: AppHandle,
    root: String,
    graph_content: String,
    generated_source: PawnGeneratedSource,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<GeneratedArtifactsValidation, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    // ------------------------------------------------------------------------
    // BACKEND CODEGEN VERIFICATION
    // ------------------------------------------------------------------------

    let verified_source =
        crate::commands::visual::generate_pawn_with_source_map_from_json(
            app,
            graph_content.clone(),
        )?;

    if !generated_artifacts_match(&verified_source, &generated_source) {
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
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<GeneratedArtifactsValidation, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    validate_generated_artifacts(&active_root, None, None)
}

/// Читает файл активного проекта.
#[tauri::command]
pub fn read_project_file(
    root: String,
    relative_path: String,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    read_project_text(&active_root, &relative_path)
}

/// Записывает файл активного проекта.
#[tauri::command]
pub fn write_project_file(
    root: String,
    relative_path: String,
    content: String,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

    let active_root = state.inner().require_active_project_root(&root)?;

    write_project_text(&active_root, &relative_path, &content)
}

/// Возвращает дерево файлов активного проекта.
#[tauri::command]
pub fn project_tree(
    root: String,
    max_depth: Option<u32>,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<TreeNode>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    verify_project_session(state.inner(), session_id.as_deref())?;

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


#[cfg(test)]
mod generated_artifact_verification_tests {
    use super::generated_artifacts_match;
    use crate::visual::compiler::backend::{PawnGeneratedSource, PawnSourceMapping, PawnWriter};
    use crate::visual::compiler::ir::OperationId;

    fn generated_source() -> PawnGeneratedSource {
        PawnWriter::new().finish()
    }

    fn mapping(source_node_id: &str) -> PawnSourceMapping {
        PawnSourceMapping {
            generated_line_start: 1,
            generated_line_end: 1,
            generated_column_start: 0,
            generated_column_end: 1,
            operation_id: OperationId {
                graph_id: "eventGraph".to_string(),
                node_id: source_node_id.to_string(),
                ordinal: 0,
            },
            source_graph_id: "eventGraph".to_string(),
            source_node_id: source_node_id.to_string(),
        }
    }

    #[test]
    fn ignores_non_persisted_diagnostics_and_optimization_metadata() {
        let mut verified = generated_source();
        let mut submitted = generated_source();

        verified.code = "public OnGameModeInit() {}\n".to_string();
        submitted.code = verified.code.clone();

        verified.optimization_report.folded_expressions = 7;
        submitted.optimization_report.folded_expressions = 0;
        verified.optimization_report.dependency_analysis_work_items = 128;
        submitted.optimization_report.dependency_analysis_work_items = 0;

        assert!(generated_artifacts_match(&verified, &submitted));
    }

    #[test]
    fn rejects_different_generated_pawn() {
        let mut verified = generated_source();
        let mut submitted = generated_source();

        verified.code = "public OnGameModeInit() {}\n".to_string();
        submitted.code = "public OnGameModeExit() {}\n".to_string();

        assert!(!generated_artifacts_match(&verified, &submitted));
    }

    #[test]
    fn rejects_different_source_map_even_when_code_matches() {
        let mut verified = generated_source();
        let mut submitted = generated_source();

        verified.code = "public OnGameModeInit() {}\n".to_string();
        submitted.code = verified.code.clone();
        verified.source_map.push(mapping("event_init"));
        submitted.source_map.push(mapping("different_event"));

        assert!(!generated_artifacts_match(&verified, &submitted));
    }
}
