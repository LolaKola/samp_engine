use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, State};

use crate::compile::{compile_pwn, compile_pwn_with_cancel, file_path_to_uri, CompileResult};
use crate::jobs::{BackgroundJobKind, BackgroundJobScope, JobContext};
use crate::project::{
    append_log, find_pawncc_near, resolve_pawncc, resolve_project_directory_path,
    resolve_project_file_path, validate_generated_artifacts,
};
use crate::{resource_include_dir, AppState};

use crate::visual::compiler::backend::PawnGeneratedSource;

// ============================================================================
// SOURCE MAP VALIDATION
// ============================================================================

/// Проверяет, что SourceMap действительно относится к переданному .pwn.
///
/// Защищает от ситуации, когда:
/// - Pawn Source уже изменился;
/// - SourceMap остался от предыдущей генерации;
/// - диагностике присваивается неправильный Visual Node.
fn validate_generated_source_for_compile(
    source_path: &Path,
    generated_source: &PawnGeneratedSource,
) -> Result<(), String> {
    let line_count = generated_source.code.lines().count();

    // ------------------------------------------------------------------------
    // SOURCE MAP RANGE VALIDATION
    // ------------------------------------------------------------------------

    for (index, mapping) in generated_source.source_map.iter().enumerate() {
        if mapping.generated_line_start == 0
            || mapping.generated_line_end < mapping.generated_line_start
            || mapping.generated_line_end > line_count
        {
            return Err(format!(
                "SourceMap содержит недопустимый диапазон #{}: {}..{} при {} строках",
                index, mapping.generated_line_start, mapping.generated_line_end, line_count,
            ));
        }

        // OperationId и Source Origin должны описывать один исходный Node.
        if mapping.operation_id.graph_id != mapping.source_graph_id
            || mapping.operation_id.node_id != mapping.source_node_id
        {
            return Err(format!(
                "SourceMap содержит несовпадающий OperationId для Node {}",
                mapping.source_node_id,
            ));
        }

        if mapping.source_graph_id.trim().is_empty() || mapping.source_node_id.trim().is_empty() {
            return Err(format!(
                "SourceMap содержит пустой Graph или Node ID в диапазоне #{}",
                index,
            ));
        }
    }

    // ------------------------------------------------------------------------
    // GENERATED SOURCE VALIDATION
    // ------------------------------------------------------------------------

    let current_source = std::fs::read(source_path).map_err(|error| {
        format!(
            "Не удалось проверить актуальность Generated Pawn Source: {}: {}",
            source_path.display(),
            error,
        )
    })?;

    if current_source.as_slice() != generated_source.code.as_bytes() {
        return Err("Pawn Source изменился после генерации SourceMap. \
             Повторно сгенерируй код перед компиляцией с SourceMap."
            .to_string());
    }

    Ok(())
}

/// Обогащает диагностики pawncc данными Visual Graph.
///
/// Исходная Pawn location сохраняется.
/// В diagnostic добавляются graph_id и node_id.
fn attach_visual_source_map(
    result: &mut CompileResult,
    source_path: &Path,
    generated_source: &PawnGeneratedSource,
) -> Result<(), String> {
    let source_path = source_path.to_string_lossy();

    let generated_uri = file_path_to_uri(&source_path).ok_or_else(|| {
        format!(
            "Не удалось создать file URI для Generated Pawn Source: {}",
            source_path,
        )
    })?;

    let diagnostics = std::mem::take(&mut result.diagnostics);

    result.diagnostics = generated_source.map_diagnostics_to_visual(diagnostics, &generated_uri);

    Ok(())
}

/// Компилирует Pawn-исходник через pawncc.
///
/// Существующий API сохраняет прежнее поведение:
/// CompileResult содержит обычные Compiler Diagnostics.
#[tauri::command]
pub fn compile_script(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CompileResult, String> {
    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: компиляция запрещена".to_string());
    }

    compile_script_internal(
        &root,
        &source_rel,
        &pawncc_path,
        &include_paths,
        &extra_args,
        &app,
        state.inner(),
        None,
        None,
        None,
    )
}

/// Компилирует Pawn-исходник с обратной привязкой Compiler Diagnostics
/// к исходным Visual Graph Nodes.
///
/// generated_source должен быть результатом
/// generate_pawn_with_source_map_from_json.
///
/// Команда дополнительно проверяет, что исходный файл на диске
/// совпадает с generated_source.code.
///
/// Если файл изменился после генерации, компиляция отклоняется:
/// устаревший SourceMap нельзя использовать для подсветки Nodes.
#[tauri::command]
pub fn compile_script_with_source_map(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    generated_source: PawnGeneratedSource,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CompileResult, String> {
    if state.inner().shutdown_request_pending() {
        return Err("Приложение завершает работу: компиляция запрещена".to_string());
    }

    compile_script_internal(
        &root,
        &source_rel,
        &pawncc_path,
        &include_paths,
        &extra_args,
        &app,
        state.inner(),
        Some(&generated_source),
        None,
        None,
    )
}

/// Ставит обычную Pawn-компиляцию в общий Job System.
#[tauri::command]
pub fn start_compile_script(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    spawn_compile_job(
        root,
        source_rel,
        pawncc_path,
        include_paths,
        extra_args,
        None,
        app,
        state.inner(),
    )
}

/// Ставит компиляцию Rust Visual Compiler результата в общий Job System.
#[tauri::command]
pub fn start_compile_script_with_source_map(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    generated_source: PawnGeneratedSource,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    spawn_compile_job(
        root,
        source_rel,
        pawncc_path,
        include_paths,
        extra_args,
        Some(generated_source),
        app,
        state.inner(),
    )
}

fn spawn_compile_job(
    root: String,
    source_rel: String,
    pawncc_path: String,
    include_paths: Vec<String>,
    extra_args: Vec<String>,
    generated_source: Option<PawnGeneratedSource>,
    app: AppHandle,
    state: &AppState,
) -> Result<String, String> {
    if state.shutdown_request_pending() {
        return Err("Приложение завершает работу: новая компиляция запрещена".to_string());
    }

    // Захватываем session identity до постановки задания в очередь.
    // Это не позволяет принять запрос, относящийся к уже закрытому проекту.
    let _lifecycle = state
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    state.require_active_project_root(&root)?;

    let session_id = state
        .project_session_snapshot()?
        .id
        .ok_or_else(|| "Активная Project Session отсутствует".to_string())?;

    let job_session_id = session_id.clone();
    let jobs = state.jobs.clone();
    let worker_app = app.clone();

    jobs.spawn(
        app,
        BackgroundJobKind::PawnCompile,
        BackgroundJobScope::Project,
        Some(session_id),
        move |context: JobContext| {
            context.report_progress(
                "validating",
                "Проверка активного проекта и параметров pawncc",
                Some(0),
                Some(3),
            );
            context.checkpoint()?;

            let worker_state = worker_app.state::<AppState>();
            let is_cancelled = || context.is_cancelled();

            context.report_progress(
                "compiling",
                "Rust backend запускает Pawn Compiler",
                Some(1),
                Some(3),
            );

            let result = compile_script_internal(
                &root,
                &source_rel,
                &pawncc_path,
                &include_paths,
                &extra_args,
                &worker_app,
                worker_state.inner(),
                generated_source.as_ref(),
                Some(&is_cancelled),
                Some(&job_session_id),
            )?;

            context.checkpoint()?;
            context.report_progress(
                "collecting_diagnostics",
                "Сбор Compiler Diagnostics и SourceMap",
                Some(3),
                Some(3),
            );

            serde_json::to_value(result)
                .map_err(|error| format!("Не удалось сериализовать результат компиляции: {error}"))
        },
    )
}

// ============================================================================
// SHARED COMPILE PIPELINE
// ============================================================================

/// Общий pipeline для обычной компиляции и компиляции с SourceMap.
///
/// Сохраняет единые проверки:
/// - активный проект;
/// - безопасный путь к исходнику;
/// - безопасный путь к AMX;
/// - include-директории;
/// - встроенные include приложения;
/// - путь к pawncc;
/// - аргументы компилятора;
/// - журнал компиляции.
///
/// SourceMap является опциональным дополнительным слоем.
fn compile_script_internal(
    root: &str,
    source_rel: &str,
    pawncc_path: &str,
    include_paths: &[String],
    extra_args: &[String],
    app: &AppHandle,
    state: &AppState,
    generated_source: Option<&PawnGeneratedSource>,
    cancel_check: Option<&dyn Fn() -> bool>,
    expected_session_id: Option<&str>,
) -> Result<CompileResult, String> {
    let _lifecycle = state
        .project_lifecycle
        .lock()
        .map_err(|error| error.to_string())?;

    if let Some(session_id) = expected_session_id {
        state.require_project_session(session_id)?;
    }

    // ------------------------------------------------------------------------
    // ACTIVE PROJECT
    // ------------------------------------------------------------------------

    let root_pb = state.require_active_project_root(root)?;

    // ------------------------------------------------------------------------
    // SOURCE FILE
    // ------------------------------------------------------------------------

    let source = resolve_project_file_path(&root_pb, source_rel, false)?;

    // ------------------------------------------------------------------------
    // SOURCE MAP CONSISTENCY
    // ------------------------------------------------------------------------
    //
    // Проверяем карту до запуска pawncc.
    // Это не позволяет сопоставить ошибки с устаревшими Visual Nodes.
    //

    if let Some(generated_source) = generated_source {
        // ------------------------------------------------------------------------
        // GENERATED ARTIFACT BUNDLE VALIDATION
        // ------------------------------------------------------------------------
        //
        // Сначала проверяем сохранённые fingerprints:
        // Graph + Generated Pawn + SourceMap должны принадлежать одной revision.
        //
        // Затем дополнительно проверяем переданный GeneratedSource.
        //

        let validation =
            validate_generated_artifacts(&root_pb, Some(source_rel), Some(generated_source))?;

        if validation.status != "current" {
            return Err(format!(
                "Компиляция отменена: Generated Artifact Bundle имеет статус '{}'. Несоответствия: {}",
                validation.status,
                validation.mismatches.join(", "),
            ));
        }

        // ------------------------------------------------------------------------
        // SOURCE MAP CONSISTENCY
        // ------------------------------------------------------------------------

        validate_generated_source_for_compile(&source, generated_source)?;
    }

    // ------------------------------------------------------------------------
    // OUTPUT FILE
    // ------------------------------------------------------------------------

    let output_rel = PathBuf::from(source_rel).with_extension("amx");

    let output_rel = output_rel
        .to_str()
        .ok_or_else(|| "Некорректный путь выходного AMX".to_string())?;

    let _output = resolve_project_file_path(&root_pb, output_rel, true)?;

    // ------------------------------------------------------------------------
    // INCLUDE DIRECTORIES
    // ------------------------------------------------------------------------

    let mut incs: Vec<PathBuf> = Vec::new();

    let mut requested_includes = vec!["pawno/include".to_string()];

    requested_includes.extend(include_paths.iter().cloned());

    requested_includes.push("includes".to_string());

    for relative in requested_includes {
        let path = resolve_project_directory_path(&root_pb, &relative, true)?;

        // Несуществующие конечные каталоги пропускаем.
        if path.is_dir() && !incs.contains(&path) {
            incs.push(path);
        }
    }

    // ------------------------------------------------------------------------
    // BUNDLED INCLUDE DIRECTORIES
    // ------------------------------------------------------------------------

    if let Some(bundled) = resource_include_dir(app) {
        let bundled = bundled
            .canonicalize()
            .map_err(|error| format!("Ошибка bundled includes: {error}"))?;

        if !bundled.is_dir() {
            return Err("Bundled include path не является папкой".into());
        }

        if !incs.contains(&bundled) {
            incs.push(bundled);
        }
    }

    // ------------------------------------------------------------------------
    // PAWN COMPILER
    // ------------------------------------------------------------------------

    let requested_pawncc = PathBuf::from(pawncc_path);

    let pawncc_candidate = resolve_pawncc(&root_pb, pawncc_path);

    let pawncc = pawncc_candidate
        .canonicalize()
        .map_err(|error| format!("Не удалось найти pawncc: {error}"))?;

    if !requested_pawncc.is_absolute() && !pawncc.starts_with(&root_pb) {
        return Err("Относительный путь pawncc должен находиться внутри проекта".into());
    }

    if !pawncc.is_file() {
        return Err(format!("Файл pawncc не найден: {}", pawncc.display(),));
    }

    // ------------------------------------------------------------------------
    // COMPILATION
    // ------------------------------------------------------------------------

    let mut result = if let Some(is_cancelled) = cancel_check {
        compile_pwn_with_cancel(&pawncc, &source, &incs, extra_args, || is_cancelled())?
    } else {
        compile_pwn(&pawncc, &source, &incs, extra_args)?
    };

    // ------------------------------------------------------------------------
    // SOURCE MAP RESOLUTION
    // ------------------------------------------------------------------------

    if let Some(generated_source) = generated_source {
        attach_visual_source_map(&mut result, &source, generated_source)?;
    }

    // ------------------------------------------------------------------------
    // COMPILE LOG
    // ------------------------------------------------------------------------

    let log_line = format!(
        "compile {} code={} amx={:?}",
        source.display(),
        result.exit_code,
        result.output_amx,
    );

    let _ = append_log(&root_pb, "compile.log", &log_line);

    if !result.stdout.is_empty() {
        let _ = append_log(&root_pb, "compile.log", &result.stdout);
    }

    if !result.stderr.is_empty() {
        let _ = append_log(&root_pb, "compile.log", &result.stderr);
    }

    // Сохраняем ошибки отдельно от общего журнала сборки.
    for diagnostic in result.diagnostics.iter().filter(|item| {
        matches!(item.severity, crate::diagnostics::DiagnosticSeverity::Error)
    }) {
        let graph = diagnostic.graph_id.as_deref().unwrap_or("Pawn");
        let node = diagnostic.node_id.as_deref().unwrap_or("без привязки к ноде");
        let line = format!(
            "[{:?}] [{}] graph={} node={} {}",
            diagnostic.severity,
            diagnostic.code.as_str(),
            graph,
            node,
            diagnostic.message
        );
        let _ = append_log(&root_pb, "errors.log", &line);
    }

    if result.exit_code != 0 && result.diagnostics.is_empty() && !result.stderr.is_empty() {
        let _ = append_log(&root_pb, "errors.log", &result.stderr);
    }

    Ok(result)
}

/// Ищет доступные сборки pawncc рядом с активным проектом.
#[tauri::command]
pub fn detect_pawncc(
    root: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let _lifecycle = state
        .inner()
        .project_lifecycle
        .lock()
        .map_err(|e| e.to_string())?;

    let active_root = state
        .inner()
        .active_project_root()?
        .ok_or_else(|| "Сначала открой проект".to_string())?;

    if let Some(root) = root {
        state.inner().require_active_project_root(&root)?;
    }

    Ok(find_pawncc_near(Some(&active_root)))
}

#[cfg(test)]
mod source_map_tests {
    use super::{attach_visual_source_map, validate_generated_source_for_compile};

    use std::path::Path;

    use crate::compile::{file_path_to_uri, CompileResult};

    use crate::diagnostics::{
        Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
        SourcePosition, SourceRange,
    };

    use crate::visual::compiler::backend::{PawnGeneratedSource, PawnSourceMapping};

    use crate::visual::compiler::ir::OperationId;

    // ------------------------------------------------------------------------
    // FIXTURES
    // ------------------------------------------------------------------------

    fn generated_source() -> PawnGeneratedSource {
        let graph_id = "function:fn_calculate_score".to_string();
        let node_id = "function_branch".to_string();

        PawnGeneratedSource {
            source_map_version: 2,
            code: concat!(
                "// Generated by Samp Engine Visual Graph\n",
                "#include <a_samp>\n",
                "stock CalculateScore(base, &bonus)\n",
                "{\n",
                "    if (true)\n",
                "    {\n",
                "        bonus = 1;\n",
                "        return 10;\n",
                "    }\n",
                "}\n",
                "main() {}\n",
            )
            .to_string(),

            diagnostics: Vec::new(),
            optimization_report: Default::default(),

            source_map: vec![PawnSourceMapping {
                generated_line_start: 5,
                generated_line_end: 5,
                generated_column_start: 0,
                generated_column_end: "    if (true)".encode_utf16().count(),

                operation_id: OperationId {
                    graph_id: graph_id.clone(),
                    node_id: node_id.clone(),
                    ordinal: 0,
                },

                source_graph_id: graph_id,
                source_node_id: node_id,
            }],
        }
    }

    fn compiler_result(uri: &str) -> CompileResult {
        let location = SourceLocation::new(
            uri,
            SourceRange::empty(
                // Generated Pawn line 5 = LSP line 4.
                SourcePosition::new(4, 0),
            ),
        )
        .expect("Compiler location должна быть корректной");

        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Compiler,
            DiagnosticCode::new("PAWNCC_ERROR").unwrap(),
            "Invalid expression",
        )
        .with_location(location);

        CompileResult {
            success: false,
            exit_code: 1,
            stdout: String::new(),
            stderr: "error 001: invalid expression".to_string(),
            output_amx: None,
            command: "pawncc main.pwn".to_string(),
            diagnostics: vec![diagnostic],
        }
    }

    // ------------------------------------------------------------------------
    // SOURCE MAP COMPILER INTEGRATION
    // ------------------------------------------------------------------------

    #[test]
    fn attaches_visual_context_to_pawncc_diagnostics() {
        let source_path = Path::new(r"C:\Projects\Samp Engine\gamemodes\main.pwn");

        let source_uri = file_path_to_uri(&source_path.to_string_lossy())
            .expect("Windows source path должен преобразовываться в file URI");

        let generated = generated_source();

        let mut result = compiler_result(&source_uri);

        attach_visual_source_map(&mut result, source_path, &generated)
            .expect("SourceMap должен обогащать диагностики");

        assert_eq!(result.diagnostics.len(), 1,);

        let diagnostic = &result.diagnostics[0];

        assert_eq!(
            diagnostic.graph_id.as_deref(),
            Some("function:fn_calculate_score"),
        );

        assert_eq!(diagnostic.node_id.as_deref(), Some("function_branch"),);

        assert_eq!(diagnostic.code.as_str(), "PAWNCC_ERROR",);

        assert_eq!(diagnostic.message, "Invalid expression",);

        assert_eq!(
            diagnostic
                .location
                .as_ref()
                .map(|location| location.uri.as_str()),
            Some(source_uri.as_str()),
            "Исходная координата pawncc должна сохраняться",
        );
    }

    // ------------------------------------------------------------------------
    // STALE SOURCE MAP
    // ------------------------------------------------------------------------

    #[test]
    fn rejects_source_map_when_generated_file_was_modified() {
        let source_path = std::env::temp_dir().join(format!(
            "samp_engine_source_map_test_{}.pwn",
            std::process::id(),
        ));

        let generated = generated_source();

        // Удаляем остаток от возможного предыдущего прерванного теста.
        let _ = std::fs::remove_file(&source_path);

        std::fs::write(&source_path, generated.code.as_bytes())
            .expect("Test Pawn Source должен записываться");

        assert!(
            validate_generated_source_for_compile(&source_path, &generated,).is_ok(),
            "Неизменённый Pawn Source должен проходить проверку",
        );

        // Изменяем файл после генерации SourceMap.
        std::fs::write(&source_path, b"// Modified source\nmain() {}\n")
            .expect("Изменённый Pawn Source должен записываться");

        let error = validate_generated_source_for_compile(&source_path, &generated)
            .expect_err("Устаревший SourceMap должен отклоняться");

        assert!(
            error.contains("изменился после генерации SourceMap"),
            "Нужна точная ошибка устаревшего SourceMap: {error}",
        );

        let _ = std::fs::remove_file(&source_path);
    }

    // ------------------------------------------------------------------------
    // INVALID SOURCE MAP RANGE
    // ------------------------------------------------------------------------

    #[test]
    fn rejects_source_map_ranges_outside_generated_source() {
        let mut generated = generated_source();

        generated.source_map[0].generated_line_end = 10_000;

        let error = validate_generated_source_for_compile(Path::new("unused.pwn"), &generated)
            .expect_err("Диапазон за пределами Generated Source должен отклоняться");

        assert!(
            error.contains("недопустимый диапазон"),
            "Нужна диагностика неправильного диапазона SourceMap",
        );
    }

    // ------------------------------------------------------------------------
    // INVALID OPERATION ID
    // ------------------------------------------------------------------------

    #[test]
    fn rejects_source_map_with_mismatched_operation_identity() {
        let mut generated = generated_source();

        generated.source_map[0].operation_id.node_id = "another_node".to_string();

        let error = validate_generated_source_for_compile(Path::new("unused.pwn"), &generated)
            .expect_err("Несовпадающий OperationId должен отклоняться");

        assert!(
            error.contains("несовпадающий OperationId"),
            "Нужна диагностика неправильной идентичности операции",
        );
    }
}
