use super::analysis::run_compiler_passes;
use super::backend::{PawnGeneratedSource, PawnSourceGenerator};
use super::cache::{cache_get, cache_insert};
use super::lowering::lower_visual_project_json;

use crate::diagnostics::Diagnostic;

/// Production pipeline: VisualProject JSON -> типизированный IR -> Pawn.
///
/// Rust остаётся единственным production-генератором Pawn. Frontend передаёт
/// VisualProject, но не строит исходный Pawn-код.
///
/// Повторная компиляция идентичного JSON обслуживается ограниченным LRU-кэшем.
/// Ключом является точное содержимое JSON, а не только хеш.
pub fn compile_visual_project_json(json: &str) -> Result<PawnGeneratedSource, String> {
    if let Some(cached) = cache_get(json) {
        return Ok(cached);
    }

    let generated = compile_visual_project_uncached(json)?;
    cache_insert(json, generated.clone());

    Ok(generated)
}

/// Полный путь компиляции без кэша.
///
/// Ошибки не сохраняются: исправленный граф всегда проходит повторную
/// валидацию и не может получить старую неудачную диагностику.
fn compile_visual_project_uncached(json: &str) -> Result<PawnGeneratedSource, String> {
    let lowered = lower_visual_project_json(json)?;

    // Анализируем CFG до backend. Анализ не меняет IR и SourceMap.
    let _pass_report = run_compiler_passes(&lowered.ir);

    PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
        .map_err(format_backend_diagnostics)
}

/// Сохраняет контекст Graph/Node в IPC-совместимой диагностике.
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
    use super::{compile_visual_project_json, compile_visual_project_uncached};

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

        assert_eq!(first, second);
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

    #[test]
    fn cached_and_uncached_compilation_produce_identical_artifacts() {
        let cached = compile_visual_project_json(FIXTURE)
            .expect("Кэшированный путь должен компилировать fixture");
        let uncached = compile_visual_project_uncached(FIXTURE)
            .expect("Прямой путь должен компилировать fixture");

        assert_eq!(cached, uncached);
    }

    #[test]
    fn failed_compilation_is_not_cached_as_a_successful_artifact() {
        let invalid = "{ invalid json }";

        assert!(compile_visual_project_json(invalid).is_err());
        assert!(compile_visual_project_json(invalid).is_err());
    }
}
