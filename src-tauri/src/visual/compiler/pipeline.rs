use super::backend::{PawnGeneratedSource, PawnSourceGenerator};
use super::lowering::lower_visual_project_json;

use crate::diagnostics::Diagnostic;

/// Выполняет полный production pipeline Visual Project -> Pawn Source.
///
/// Этот модуль является application boundary Rust Visual Compiler:
/// 1. Structural и semantic validation входного VisualProject;
/// 2. Lowering в типизированный Visual IR;
/// 3. Проверка целостности IR и SourceMap;
/// 4. Backend preflight для Pawn ABI и поддерживаемых операций;
/// 5. Генерация Pawn и SourceMap.
///
/// Frontend и Tauri command не должны самостоятельно повторять эти этапы.
pub fn compile_visual_project_json(json: &str) -> Result<PawnGeneratedSource, String> {
    let lowered = lower_visual_project_json(json)?;

    PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
        .map_err(format_backend_diagnostics)
}

/// Преобразует структурированные Backend diagnostics в IPC-совместимый текст.
///
/// Контекст Graph/Node сохраняется, чтобы Frontend мог показать
/// ошибку рядом с исходным Blueprint узлом.
fn format_backend_diagnostics(diagnostics: Vec<Diagnostic>) -> String {
    diagnostics
        .into_iter()
        .map(|diagnostic| {
            let context = match (
                diagnostic.graph_id.as_deref(),
                diagnostic.node_id.as_deref(),
            ) {
                (Some(graph_id), Some(node_id)) => {
                    format!(" [graph={}, node={}]", graph_id, node_id)
                }
                (Some(graph_id), None) => format!(" [graph={}]", graph_id),
                _ => String::new(),
            };

            format!(
                "[{}]{}: {}",
                diagnostic.code.as_str(),
                context,
                diagnostic.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::compile_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn production_pipeline_generates_pawn_and_source_map() {
        let generated = compile_visual_project_json(FIXTURE)
            .expect("Корректный VisualProject должен пройти Rust Compiler Pipeline");

        assert!(generated.code.contains("stock CalculateScore"));
        assert!(generated.code.contains("public OnGameModeInit"));
        assert!(!generated.source_map.is_empty());

        for mapping in &generated.source_map {
            assert!(mapping.generated_line_start >= 1);
            assert!(mapping.generated_line_end >= mapping.generated_line_start);
            assert!(!mapping.source_graph_id.is_empty());
            assert!(!mapping.source_node_id.is_empty());
        }
    }


    #[test]
    fn production_pipeline_is_deterministic_for_identical_input() {
        let first = compile_visual_project_json(FIXTURE)
            .expect("Первый запуск Rust Compiler Pipeline должен завершиться успешно");
        let second = compile_visual_project_json(FIXTURE)
            .expect("Повторный запуск Rust Compiler Pipeline должен завершиться успешно");

        assert_eq!(
            first, second,
            "Одинаковый VisualProject должен давать идентичный Pawn Source и SourceMap"
        );
    }

    #[test]
    fn production_pipeline_rejects_invalid_json() {
        let error = compile_visual_project_json("{ invalid json }")
            .expect_err("Повреждённый JSON не должен проходить Compiler Pipeline");

        assert!(!error.trim().is_empty());
    }

    #[test]
    fn production_pipeline_rejects_unsupported_project_version() {
        let json = FIXTURE.replace("\"version\": 1", "\"version\": 999");

        let error = compile_visual_project_json(&json)
            .expect_err("Неизвестная версия VisualProject должна отклоняться");

        assert!(
            error.contains("версия") || error.contains("version"),
            "Ошибка должна объяснять проблему версии: {error}"
        );
    }
}
