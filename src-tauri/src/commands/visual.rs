use std::io::Read;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::project::append_log;
use crate::{codegen_rs, AppState};
use crate::visual::compiler::persistent::prepare_project_cache_directory;
use crate::visual::compiler::pipeline::{
    compile_visual_project_json, compile_visual_project_json_with_cache_dir,
};
use crate::visual::compiler::incremental::{
    analyze_incremental_changes, IncrementalCompilationPlan,
};
use crate::visual::validator::{
    validate_visual_graph_content, validate_visual_graph_target, MAX_VISUAL_GRAPH_BYTES,
};

/// Открывает внешний JSON-файл визуального графа.
#[tauri::command]
pub async fn read_external_graph(app: AppHandle) -> Result<Option<String>, String> {
    let Some(selected) = app
        .dialog()
        .file()
        .set_title("Открыть визуальный граф")
        .add_filter("Visual Graph", &["json"])
        .blocking_pick_file()
    else {
        return Ok(None);
    };

    let path = selected
        .into_path()
        .map_err(|e| format!("Некорректный путь файла: {e}"))?;

    validate_visual_graph_target(&path, false)?;

    let file =
        std::fs::File::open(&path).map_err(|e| format!("Не удалось открыть JSON-граф: {e}"))?;

    let metadata = file.metadata().map_err(|e| e.to_string())?;

    if !metadata.is_file() || metadata.len() > MAX_VISUAL_GRAPH_BYTES as u64 {
        return Err("Недопустимый размер JSON-графа".into());
    }

    let mut bytes = Vec::with_capacity(metadata.len() as usize);

    file.take(MAX_VISUAL_GRAPH_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка чтения JSON-графа: {e}"))?;

    if bytes.len() > MAX_VISUAL_GRAPH_BYTES {
        return Err("Размер визуального графа превышает 8 MiB".into());
    }

    let content =
        String::from_utf8(bytes).map_err(|e| format!("JSON-граф не является UTF-8: {e}"))?;

    validate_visual_graph_content(&content)?;

    Ok(Some(content))
}

/// Сохраняет визуальный граф во внешний JSON-файл.
#[tauri::command]
pub async fn write_external_graph(
    app: AppHandle,
    content: String,
    default_name: String,
) -> Result<bool, String> {
    validate_visual_graph_content(&content)?;

    let file_name = Path::new(&default_name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("graph.json");

    let mut default_file_name = PathBuf::from(file_name);
    default_file_name.set_extension("json");

    let Some(default_file_name) = default_file_name.file_name() else {
        return Err("Некорректное имя JSON-графа".into());
    };

    let Some(selected) = app
        .dialog()
        .file()
        .set_title("Сохранить визуальный граф")
        .set_file_name(default_file_name.to_string_lossy())
        .add_filter("Visual Graph", &["json"])
        .blocking_save_file()
    else {
        return Ok(false);
    };

    let mut path = selected
        .into_path()
        .map_err(|e| format!("Некорректный путь файла: {e}"))?;

    if path.extension().is_none() {
        path.set_extension("json");
    }

    validate_visual_graph_target(&path, true)?;

    let parent = path
        .parent()
        .ok_or_else(|| "Не удалось определить папку сохранения".to_string())?;

    let parent_metadata = std::fs::metadata(parent)
        .map_err(|e| format!("Не удалось проверить папку сохранения: {e}"))?;

    if !parent_metadata.is_dir() {
        return Err("Папка сохранения недоступна".into());
    }

    std::fs::write(&path, content).map_err(|e| format!("Не удалось сохранить JSON-граф: {e}"))?;

    Ok(true)
}

/// Анализирует разницу двух валидных VisualProject без генерации частичного Pawn.
#[tauri::command]
pub fn analyze_visual_incremental_changes(
    previous_json: String,
    current_json: String,
) -> Result<IncrementalCompilationPlan, String> {
    analyze_incremental_changes(&previous_json, &current_json)
}

/// Совместимая команда старого Codegen.
///
/// Production Frontend использует generate_pawn_with_source_map_from_json.
#[tauri::command]
pub fn generate_pawn_from_json(json: String) -> Result<String, String> {
    codegen_rs::generate_from_json(&json)
}

/// Production-команда Rust Visual Compiler.
///
/// Вся последовательность компиляции находится в compiler::pipeline,
/// поэтому Tauri adapter не дублирует lowering и Backend diagnostics.
#[tauri::command]
pub fn generate_pawn_with_source_map_from_json(
    app: AppHandle,
    json: String,
) -> Result<PawnGeneratedSource, String> {
    let state = app.state::<AppState>();
    let snapshot = state.project_session_snapshot()?;

    // Дисковый cache включается только для активной Project Session.
    // Вне проекта команда сохраняет прежнее поведение с process-local cache.
    let Some(project_root) = snapshot.root else {
        return compile_visual_project_json(&json);
    };

    let cache_directory = prepare_project_cache_directory(Path::new(&project_root))
        .map_err(|error| format!("Не удалось подготовить compiler cache: {error:#}"))?;

    // Генерация логируется даже при ошибке: журнал остаётся в корне проекта.
    let generated = compile_visual_project_json_with_cache_dir(&json, &cache_directory);
    match generated {
        Ok(source) => {
            for diagnostic in source.diagnostics.iter().filter(|item| {
                matches!(item.severity, crate::diagnostics::DiagnosticSeverity::Error)
            }) {
                let graph = diagnostic.graph_id.as_deref().unwrap_or("unknown");
                let node = diagnostic.node_id.as_deref().unwrap_or("unknown");
                let line = format!(
                    "[{:?}] [{}] graph={} node={} {}",
                    diagnostic.severity,
                    diagnostic.code.as_str(),
                    graph,
                    node,
                    diagnostic.message
                );
                let _ = append_log(Path::new(&project_root), "errors.log", &line);
            }
            Ok(source)
        }
        Err(error) => {
            let _ = append_log(
                Path::new(&project_root),
                "errors.log",
                &format!("[ERROR] Blueprint Codegen: {error}"),
            );
            Err(error)
        }
    }
}

use crate::visual::compiler::backend::PawnGeneratedSource;
#[cfg(test)]
fn generate_pawn_with_source_map_for_test(
    json: &str,
) -> Result<PawnGeneratedSource, String> {
    compile_visual_project_json(json)
}



// ============================================================================
// RUST VISUAL CODEGEN COMMAND TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::generate_pawn_with_source_map_for_test;

    const FIXTURE: &str = include_str!("../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn rust_codegen_command_returns_source_and_source_map() {
        let generated = generate_pawn_with_source_map_for_test(FIXTURE)
            .expect("Rust Codegen Command должен генерировать Pawn Source");

        assert!(
            generated.code.contains("stock CalculateScore"),
            "Command должен возвращать сгенерированную пользовательскую функцию"
        );

        assert!(
            generated.code.contains("public OnGameModeInit"),
            "Command должен возвращать SA-MP Event Callback"
        );

        assert!(
            !generated.source_map.is_empty(),
            "Command должен возвращать SourceMap"
        );

        for mapping in &generated.source_map {
            assert!(
                mapping.generated_line_start >= 1,
                "Generated SourceMap должен использовать 1-based строки"
            );

            assert!(
                mapping.generated_line_end >= mapping.generated_line_start,
                "SourceMap range должен иметь корректные границы"
            );

            assert!(
                !mapping.source_graph_id.is_empty(),
                "SourceMap должен содержать Graph ID"
            );

            assert!(
                !mapping.source_node_id.is_empty(),
                "SourceMap должен содержать Node ID"
            );
        }

        let serialized =
            serde_json::to_value(&generated).expect("PawnGeneratedSource должен сериализоваться");

        assert!(
            serialized["sourceMap"].is_array(),
            "Tauri API должен возвращать sourceMap в camelCase"
        );

        let first_mapping = &serialized["sourceMap"][0];

        assert!(
            first_mapping["generatedLineStart"].is_number(),
            "SourceMap должен содержать generatedLineStart"
        );

        assert!(
            first_mapping["sourceGraphId"].is_string(),
            "SourceMap должен содержать sourceGraphId"
        );

        assert!(
            first_mapping["sourceNodeId"].is_string(),
            "SourceMap должен содержать sourceNodeId"
        );

        assert!(
            first_mapping["operationId"]["graphId"].is_string(),
            "Operation ID должен сериализоваться в camelCase"
        );
    }
}
