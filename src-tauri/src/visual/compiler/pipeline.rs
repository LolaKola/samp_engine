use super::analysis::{run_compiler_passes, CompilerPassExecution};
use super::optimization::run_optimization_passes;
use super::cross_graph::{
    run_post_inlining_function_dce, CrossGraphOptimizationConfig,
};
use super::inlining::{apply_safe_function_inlining, FunctionInliningConfig};
use super::backend::{
    PawnBackendCompilationUnit, PawnBackendCompilationUnitKind, PawnGeneratedSource,
    PawnSourceGenerator,
};
use super::cache::{
    cache_get, cache_get_semantic, cache_get_unit, cache_insert, cache_insert_unit,
    cache_note_invalid_unit, cache_note_persistent_hit, cache_note_persistent_invalid,
    cache_note_persistent_miss, cache_note_persistent_write, cache_unit_stats,
};
use super::persistent;
use std::path::Path;
use super::lowering::lower_visual_project_json;
use super::ir::{IrExpressionKind, IrTerminator, IrType, VisualIr};
use super::optimization::OptimizationDecision;
use std::collections::{HashMap, HashSet};

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource,
};

/// Публичный snapshot статистики ограниченного backend unit cache.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompilerUnitCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub insertions: u64,
    pub evictions: u64,
    pub invalid_entries: u64,
    pub persistent_hits: u64,
    pub persistent_misses: u64,
    pub persistent_writes: u64,
    pub persistent_invalid_entries: u64,
    pub entries: usize,
    pub bytes: usize,
}

/// Возвращает статистику LRU unit cache без блокирования компиляции.
pub fn compiler_unit_cache_stats() -> CompilerUnitCacheStats {
    let stats = cache_unit_stats();
    CompilerUnitCacheStats {
        hits: stats.hits,
        misses: stats.misses,
        insertions: stats.insertions,
        evictions: stats.evictions,
        invalid_entries: stats.invalid_entries,
        persistent_hits: stats.persistent_hits,
        persistent_misses: stats.persistent_misses,
        persistent_writes: stats.persistent_writes,
        persistent_invalid_entries: stats.persistent_invalid_entries,
        entries: stats.entries,
        bytes: stats.bytes,
    }
}

/// Production pipeline: VisualProject JSON -> типизированный IR -> Pawn.
///
/// Rust остаётся единственным production-генератором Pawn. Frontend передаёт
/// VisualProject, но не строит исходный Pawn-код.
///
/// Повторная компиляция идентичного JSON обслуживается ограниченным LRU-кэшем.
/// Ключом является точное содержимое JSON, а не только хеш.
pub fn compile_visual_project_json(json: &str) -> Result<PawnGeneratedSource, String> {
    compile_visual_project_json_internal(json, None)
}

/// Компилирует проект с межсессионным unit cache в служебном каталоге проекта.
pub fn compile_visual_project_json_with_cache_dir(
    json: &str,
    cache_directory: &Path,
) -> Result<PawnGeneratedSource, String> {
    compile_visual_project_json_internal(json, Some(cache_directory))
}

fn compile_visual_project_json_internal(
    json: &str,
    cache_directory: Option<&Path>,
) -> Result<PawnGeneratedSource, String> {
    // Без project cache используем быстрые full-result caches.
    // При включённом дисковом cache обязательно проходим unit pipeline:
    // так каждый проект получает собственный набор persistent entries.
    if cache_directory.is_none() {
        if let Some(cached) = cache_get(json) {
            return Ok(cached);
        }
    }

    let semantic_fingerprint = super::incremental::compilation_fingerprint(json)?;
    if cache_directory.is_none() {
        if let Some(cached) = cache_get_semantic(&semantic_fingerprint) {
            return Ok(cached);
        }
    }

    let generated = compile_visual_project_uncached_with_cache(json, cache_directory)?;
    cache_insert(json, &semantic_fingerprint, generated.clone());
    Ok(generated)
}

/// Полный путь компиляции без кэша.
///
/// Ошибки не сохраняются: исправленный граф всегда проходит повторную
/// валидацию и не может получить старую неудачную диагностику.
fn compile_visual_project_uncached(json: &str) -> Result<PawnGeneratedSource, String> {
    compile_visual_project_uncached_with_cache(json, None)
}

fn compile_visual_project_uncached_with_cache(
    json: &str,
    cache_directory: Option<&Path>,
) -> Result<PawnGeneratedSource, String> {
    let lowered = lower_visual_project_json(json)?;

    // Оптимизируем отдельную копию IR: исходная модель Lowering и SourceMap
    // остаются нетронутыми, а все Value ID сохраняются без переиндексации.
    let mut optimized_ir = lowered.ir.clone();

    // Межграфовый проход строит полный Call Graph до локальных CFG/Expression
    // оптимизаций. Недостижимые пользовательские функции удаляются вместе
    // с Function Graph, а recursive SCC и side-effect summary сохраняются
    // в отчёте компилятора.
    let cross_graph_report =
        super::cross_graph::run_cross_graph_optimization(&mut optimized_ir);

    // SourceMap синхронизируется с результатом межграфового DCE до inlining.
    // Дальше каждый успешный clone добавляет mappings для новых операций.
    let retained_after_cross_graph = optimized_ir.graphs.iter()
        .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
        .collect::<Vec<_>>();
    let mut optimized_source_map = lowered.source_map.clone();
    optimized_source_map.retain_operations(&retained_after_cross_graph);

    // Реальное production inlining выполняется до локальных Expression/CFG passes:
    // так новый Data Flow сразу участвует в Constant Folding и DCE.
    // Любой неподдерживаемый call site атомарно остаётся обычным FunctionCall.
    let mut inlining_report = apply_safe_function_inlining(
        &mut optimized_ir,
        &mut optimized_source_map,
        &cross_graph_report,
        FunctionInliningConfig::default(),
    );

    // После удаления последних call sites повторно доказываем reachability.
    // Unknown calls или превышение бюджетов отключают DCE и сохраняют все функции.
    let post_inline_dce = run_post_inlining_function_dce(
        &mut optimized_ir,
        CrossGraphOptimizationConfig::default(),
    );
    inlining_report.post_inline_functions_before = post_inline_dce.functions_before;
    inlining_report.post_inline_functions_retained = post_inline_dce.functions_retained;
    inlining_report.post_inline_functions_eliminated = post_inline_dce.functions_eliminated;
    inlining_report.post_inline_dce_work_items = post_inline_dce.work_items;
    inlining_report.post_inline_dce_budget_exhausted = post_inline_dce.budget_exhausted;
    inlining_report.post_inline_dce_conservative_fallback = post_inline_dce.conservative_fallback;

    // DCE может удалить Function Graph, который служит оригиналом SourceMap.
    // SourceMap сохраняет зарегистрированные lineage locations живых cloned nodes.
    let retained_after_post_inline_dce = optimized_ir.graphs.iter()
        .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
        .collect::<Vec<_>>();
    optimized_source_map.retain_operations(&retained_after_post_inline_dce);

    let mut optimization_report = run_optimization_passes(&mut optimized_ir);
    optimization_report.cross_graph = cross_graph_report.clone();
    optimization_report.function_inlining = inlining_report.clone();
    optimization_report.passes.insert(
        0,
        super::optimization::OptimizationPassReport {
            name: "cross-graph-call-graph".to_string(),
            graphs_processed: lowered.ir.graphs.len(),
            iterations: cross_graph_report.functions_analyzed,
            optimized_items: cross_graph_report.reachable_functions,
            removed_items: cross_graph_report.eliminated_functions,
            preserved_items: cross_graph_report.side_effecting_functions,
        },
    );
    optimization_report.passes.insert(
        1,
        super::optimization::OptimizationPassReport {
            name: "safe-function-inlining".to_string(),
            graphs_processed: optimized_ir.graphs.len(),
            iterations: inlining_report.call_sites_analyzed,
            optimized_items: inlining_report.inlined_calls,
            removed_items: inlining_report.inlined_calls,
            preserved_items: inlining_report.rejected_candidates
                .saturating_add(inlining_report.apply_failures),
        },
    );
    optimization_report.passes.insert(
        2,
        super::optimization::OptimizationPassReport {
            name: "post-inlining-function-dce".to_string(),
            graphs_processed: optimized_ir.graphs.len(),
            iterations: post_inline_dce.work_items,
            optimized_items: post_inline_dce.functions_eliminated,
            removed_items: post_inline_dce.functions_eliminated,
            preserved_items: if post_inline_dce.conservative_fallback {
                post_inline_dce.functions_before
            } else {
                post_inline_dce.functions_retained
            },
        },
    );
    optimization_report.decisions =
        collect_optimization_decisions(&lowered.ir, &optimized_ir);

    // Диагностики достижимости собираем по исходному IR до DCE:
    // удалённые блоки должны оставаться доступными для предупреждений
    // и навигации по исходным Blueprint Nodes.
    let mut pass_report = run_compiler_passes(&lowered.ir);
    pass_report.pass_executions.insert(
        0,
        CompilerPassExecution {
            name: "constant-folding".to_string(),
            graphs_processed: optimized_ir.graphs.len(),
            diagnostics_count: 0,
            unreachable_blocks: 0,
            optimized_expressions: optimization_report.folded_expressions,
            simplified_branches: optimization_report.simplified_branches,
            eliminated_blocks: optimization_report.eliminated_blocks,
            removed_execution_edges: optimization_report.removed_execution_edges,
        },
    );

    // SourceMap исходного Lowering содержит и узлы, исключённые CFG DCE.
    // Для Backend создаём согласованную карту только оставшихся Operations,
    // сохраняя исходную карту Lowering неизменной для diagnostics/navigation.
    let retained_operation_ids = optimized_ir
        .graphs
        .iter()
        .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
        .collect::<Vec<_>>();
    optimized_source_map.retain_operations(&retained_operation_ids);

    // Fingerprints строятся после production validation и учитывают
    // metadata/globals, локальную семантику графа и вызываемые функции.
    // При изменении shared contract меняются ключи всех зависимых units.
    let unit_fingerprints = super::incremental::compilation_unit_fingerprints(json)?;

    // Сохраняем стабильный порядок секций: Shared -> Functions -> Events -> EntryPoint.
    // При cache hit emitter соответствующего графа вообще не запускается.
    let mut unit_ids = Vec::with_capacity(optimized_ir.functions.len() + 3);
    unit_ids.push("project:shared".to_string());
    unit_ids.extend(
        optimized_ir.functions.iter()
            .map(|function| format!("function:{}", function.id)),
    );
    unit_ids.push("eventGraph".to_string());
    unit_ids.push("project:entry-point".to_string());

    // Единый preflight на весь batch: cache miss больше не запускает
    // повторную полную проверку IR для каждого отдельного backend unit.
    PawnSourceGenerator::validate_input(&optimized_ir, &optimized_source_map)
        .map_err(format_backend_diagnostics)?;

    // Persistent manifest принимается только при полном совпадении версий.
    // Ошибка чтения диска превращается в cache miss: генерация остаётся доступной.
    let mut persistent_cache_issues = Vec::new();
    let mut persistent_cache_suppressed = 0usize;

    // Ошибка manifest не блокирует генерацию: используем пустой индекс и пересобираем units.
    let mut persistent_manifest = match cache_directory {
        Some(directory) => match persistent::read_manifest(directory) {
            Ok(Some(manifest)) => manifest,
            Ok(None) => persistent::PersistentCacheManifest::default(),
            Err(error) => {
                record_persistent_cache_issue(
                    &mut persistent_cache_issues,
                    &mut persistent_cache_suppressed,
                    "чтение manifest",
                    error,
                );
                persistent::PersistentCacheManifest::default()
            }
        },
        None => persistent::PersistentCacheManifest::default(),
    };

    if let Some(directory) = cache_directory {
        if let Err(error) = persistent::cleanup_orphan_temp_files(directory) {
            record_persistent_cache_issue(
                &mut persistent_cache_issues,
                &mut persistent_cache_suppressed,
                "очистка временных файлов",
                error,
            );
        }
    }

    let mut units = Vec::with_capacity(unit_ids.len());
    let mut pending_persistent_writes = Vec::new();
    let mut retained_persistent_keys = std::collections::BTreeSet::new();

    for unit_id in unit_ids {
        let fingerprint = unit_fingerprints.get(&unit_id).ok_or_else(|| {
            format!("Отсутствует compilation fingerprint для backend unit '{}'", unit_id)
        })?;
        let kind = if unit_id == "project:shared" {
            PawnBackendCompilationUnitKind::Shared
        } else if unit_id == "eventGraph" {
            PawnBackendCompilationUnitKind::Event
        } else if unit_id == "project:entry-point" {
            PawnBackendCompilationUnitKind::EntryPoint
        } else if unit_id.starts_with("function:") {
            PawnBackendCompilationUnitKind::Function
        } else {
            return Err(format!("Неизвестный backend unit '{}'", unit_id));
        };

        let persistent_key = persistent::unit_entry_key(&unit_id, fingerprint);
        retained_persistent_keys.insert(persistent_key.clone());

        let memory_cached = cache_get_unit(&unit_id, fingerprint);
        let generated_unit = match memory_cached {
            Some(cached) if is_valid_cached_unit(&cached) => {
                // Unit cache общий для процесса; при первом использовании в другом
                // проекте переносим готовый unit и в его собственное дисковое хранилище.
                if cache_directory.is_some()
                    && !persistent_manifest.entries.contains_key(&persistent_key)
                {
                    pending_persistent_writes.push((
                        unit_id.clone(),
                        fingerprint.to_string(),
                        cached.clone(),
                    ));
                }
                cached
            },
            memory_entry => {
                if memory_entry.is_some() {
                    cache_note_invalid_unit();
                }

                let disk_cached = if let Some(directory) = cache_directory {
                    match persistent::read_unit_entry(
                        directory,
                        &persistent_manifest,
                        &unit_id,
                        fingerprint,
                    ) {
                        Ok(Some(cached)) if is_valid_cached_unit(&cached) => {
                            cache_note_persistent_hit();
                            Some(cached)
                        }
                        Ok(Some(_)) => {
                            cache_note_persistent_invalid();
                            record_persistent_cache_issue(
                                &mut persistent_cache_issues,
                                &mut persistent_cache_suppressed,
                                &format!("валидация unit {unit_id}"),
                                "payload не прошёл проверку SourceMap",
                            );
                            None
                        }
                        Ok(None) => {
                            cache_note_persistent_miss();
                            None
                        }
                        Err(error) => {
                            cache_note_persistent_invalid();
                            record_persistent_cache_issue(
                                &mut persistent_cache_issues,
                                &mut persistent_cache_suppressed,
                                &format!("чтение unit {unit_id}"),
                                error,
                            );
                            None
                        }
                    }
                } else {
                    None
                };

                if let Some(cached) = disk_cached {
                    cache_insert_unit(&unit_id, fingerprint, cached.clone());
                    cached
                } else {
                    let unit = PawnSourceGenerator::generate_unit_validated(
                        &optimized_ir,
                        &optimized_source_map,
                        &unit_id,
                    )
                    .map_err(format_backend_diagnostics)?;
                    cache_insert_unit(&unit_id, fingerprint, unit.generated.clone());
                    if cache_directory.is_some() {
                        pending_persistent_writes.push((
                            unit_id.clone(),
                            fingerprint.to_string(),
                            unit.generated.clone(),
                        ));
                    }
                    unit.generated
                }
            }
        };

        units.push(PawnBackendCompilationUnit {
            id: unit_id,
            kind,
            generated: generated_unit,
        });
    }

    // Сначала атомарно публикуем immutable units, затем единый manifest batch-а.
    // Ошибка записи не ломает успешную компиляцию — следующий запуск пересоберёт miss.
    if let Some(directory) = cache_directory {
        for (unit_id, fingerprint, generated_unit) in pending_persistent_writes {
            match persistent::stage_unit_entry(
                directory,
                &mut persistent_manifest,
                &unit_id,
                &fingerprint,
                &generated_unit,
            ) {
                Ok(()) => cache_note_persistent_write(),
                Err(error) => record_persistent_cache_issue(
                    &mut persistent_cache_issues,
                    &mut persistent_cache_suppressed,
                    &format!("запись unit {unit_id}"),
                    error,
                ),
            }
        }

        match persistent::prune_cache_entries(
            directory,
            &mut persistent_manifest,
            &retained_persistent_keys,
        ) {
            Ok(_) => {
                if let Err(error) = persistent::write_manifest(directory, &persistent_manifest) {
                    record_persistent_cache_issue(
                        &mut persistent_cache_issues,
                        &mut persistent_cache_suppressed,
                        "публикация manifest",
                        error,
                    );
                }
            }
            Err(error) => record_persistent_cache_issue(
                &mut persistent_cache_issues,
                &mut persistent_cache_suppressed,
                "очистка устаревших entries",
                error,
            ),
        }
    }

    // Сборщик сдвигает локальные SourceMap ranges в координаты полного .pwn.
    let mut generated = PawnSourceGenerator::assemble_units(&units);
    generated.optimization_report = optimization_report;

    // Причины безопасных отказов и лимитов оптимизатора доступны в Problems/LSP,
    // но не превращаются в ошибки успешной генерации Pawn.
    append_optimization_diagnostics(
        &mut generated.diagnostics,
        &cross_graph_report,
        &inlining_report,
        &post_inline_dce,
    )?;

    // DCE удаляет недостижимые CFG-блоки из генерации, но предупреждения
    // строятся по исходному IR, чтобы пользователь сохранил навигацию
    // к исходным Blueprint Nodes, которые оптимизатор исключил.
    for graph_report in &pass_report.graphs {
        let Some(ir_graph) = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == graph_report.graph_id)
        else {
            continue;
        };

        for block_id in &graph_report.control_flow.unreachable_blocks {
            // Pure Data Nodes тоже представлены в текущем CFG-моделе,
            // но не являются исполнительными блоками и не должны получать warning.
            let has_execution_pins = ir_graph
                .operations
                .iter()
                .find(|operation| operation.source_node_id == block_id.node_id)
                .is_some_and(|operation| {
                    operation
                        .pins
                        .iter()
                        .any(|pin| pin.data_type == IrType::Execution)
                });

            if !has_execution_pins {
                continue;
            }

            let code = DiagnosticCode::new("VISUAL_UNREACHABLE_BLOCK")
                .map_err(|error| error.to_string())?;

            generated.diagnostics.push(
                Diagnostic::new(
                    DiagnosticSeverity::Warning,
                    DiagnosticSource::Visual,
                    code,
                    format!(
                        "Узел '{}' недостижим из Entry этого графа.",
                        block_id.node_id
                    ),
                )
                .with_graph_context(block_id.graph_id.clone(), Some(block_id.node_id.clone())),
            );
        }
    }

    // Повреждение/недоступность дискового кэша не отменяет успешную генерацию Pawn,
    // но становится видимым в Problems вместо бесшумного постоянного cache miss.
    if !persistent_cache_issues.is_empty() || persistent_cache_suppressed > 0 {
        let code = DiagnosticCode::new("COMPILER_PERSISTENT_CACHE_RECOVERY")
            .map_err(|error| error.to_string())?;
        let mut message = format!(
            "Persistent compiler cache недоступен; компиляция завершена через безопасный fallback: {}.",
            persistent_cache_issues.join(" | "),
        );
        if persistent_cache_suppressed > 0 {
            message.push_str(&format!(
                " Дополнительно скрыто сообщений: {}.",
                persistent_cache_suppressed
            ));
        }
        generated.diagnostics.push(
            Diagnostic::new(
                DiagnosticSeverity::Warning,
                DiagnosticSource::Compiler,
                code,
                message,
            )
            .with_graph_context("VisualProject", None),
        );
    }

    Ok(generated)
}

/// Ограничивает число сообщений о проблемах дискового кэша в одном результате компиляции.
fn record_persistent_cache_issue(
    issues: &mut Vec<String>,
    suppressed: &mut usize,
    stage: &str,
    error: impl std::fmt::Display,
) {
    const MAX_PERSISTENT_CACHE_ISSUES: usize = 8;

    if issues.len() < MAX_PERSISTENT_CACHE_ISSUES {
        issues.push(format!("{stage}: {error}"));
    } else {
        *suppressed = (*suppressed).saturating_add(1);
    }
}

/// Проверяет целостность unit cache перед повторным использованием.
fn is_valid_cached_unit(generated: &PawnGeneratedSource) -> bool {
    if generated.source_map_version != 2 {
        return false;
    }

    let lines = generated.code.split('\n').collect::<Vec<_>>();
    generated.source_map.iter().all(|mapping| {
        if mapping.generated_line_start == 0
            || mapping.generated_line_end < mapping.generated_line_start
            || mapping.generated_line_end > lines.len()
            || mapping.source_graph_id.is_empty()
            || mapping.source_node_id.is_empty()
            || mapping.operation_id.graph_id.is_empty()
            || mapping.operation_id.node_id.is_empty()
        {
            return false;
        }

        let Some(start_line) = lines.get(mapping.generated_line_start - 1) else {
            return false;
        };
        let Some(end_line) = lines.get(mapping.generated_line_end - 1) else {
            return false;
        };

        mapping.generated_column_start <= start_line.encode_utf16().count()
            && mapping.generated_column_end <= end_line.encode_utf16().count()
    })
}

/// Строит трассу решений по исходному и оптимизированному IR.
///
/// Исходный IR остаётся источником навигации, оптимизированный —
/// фактическим входом Pawn Backend.
fn collect_optimization_decisions(
    original: &VisualIr,
    optimized: &VisualIr,
) -> Vec<OptimizationDecision> {
    let mut decisions = Vec::new();

    for original_graph in &original.graphs {
        let Some(optimized_graph) = optimized.graphs.iter().find(|graph| graph.id == original_graph.id) else {
            continue;
        };

        let retained_nodes = optimized_graph.operations.iter()
            .map(|operation| operation.source_node_id.as_str())
            .collect::<HashSet<_>>();

        for operation in &original_graph.operations {
            if !retained_nodes.contains(operation.source_node_id.as_str()) {
                decisions.push(OptimizationDecision {
                    pass: "cfg-dead-code-elimination".to_string(),
                    action: "cfg-removed".to_string(),
                    graph_id: original_graph.id.clone(),
                    node_id: operation.source_node_id.clone(),
                    pin_id: None,
                    reason: "Операция не достижима из Entry и не требуется как Data Dependency; она исключена из итогового IR.".to_string(),
                });
            }
        }

        let retained_expressions = optimized_graph.expressions.expressions.iter()
            .map(|expression| (expression.id.clone(), expression))
            .collect::<HashMap<_, _>>();

        for expression in &original_graph.expressions.expressions {
            let Some(after) = retained_expressions.get(&expression.id) else {
                if retained_nodes.contains(expression.id.node_id.as_str()) {
                    decisions.push(OptimizationDecision {
                        pass: "expression-liveness-dce-or-cse".to_string(),
                        action: "expression-removed".to_string(),
                        graph_id: original_graph.id.clone(),
                        node_id: expression.id.node_id.clone(),
                        pin_id: Some(expression.id.pin_id.clone()),
                        reason: "Expression Value отсутствует в итоговом IR: результат не нужен сохранённым потребителям либо объединён с каноническим значением.".to_string(),
                    });
                }
                continue;
            };

            if matches!(
                (&expression.kind, &after.kind),
                (IrExpressionKind::Operation { .. }, IrExpressionKind::Constant { .. })
            ) {
                decisions.push(OptimizationDecision {
                    pass: "constant-folding".to_string(),
                    action: "folded".to_string(),
                    graph_id: expression.id.graph_id.clone(),
                    node_id: expression.id.node_id.clone(),
                    pin_id: Some(expression.id.pin_id.clone()),
                    reason: "Все операнды известны на этапе компиляции; Rust вычислил результат и сохранил исходный Value ID.".to_string(),
                });
            }
        }

        for before in &original_graph.control_flow.blocks {
            let Some(after) = optimized_graph.control_flow.blocks.iter()
                .find(|block| block.id == before.id) else {
                continue;
            };
            if before.terminator != after.terminator
                && matches!(before.terminator, IrTerminator::Branch { .. })
            {
                decisions.push(OptimizationDecision {
                    pass: "branch-simplification".to_string(),
                    action: "branch-simplified".to_string(),
                    graph_id: before.id.graph_id.clone(),
                    node_id: before.id.node_id.clone(),
                    pin_id: None,
                    reason: "Условие Branch стало константным; сохранена только выбранная исполнительная ветка.".to_string(),
                });
            }
        }
    }

    decisions.sort_by(|left, right| {
        left.graph_id.cmp(&right.graph_id)
            .then_with(|| left.node_id.cmp(&right.node_id))
            .then_with(|| left.pass.cmp(&right.pass))
            .then_with(|| left.action.cmp(&right.action))
            .then_with(|| left.pin_id.cmp(&right.pin_id))
    });
    decisions
}

const MAX_OPTIMIZATION_DIAGNOSTICS: usize = 256;

/// Добавляет ограниченную диагностику решения компилятора с привязкой к Graph/Node.
fn push_optimization_diagnostic(
    diagnostics: &mut Vec<Diagnostic>,
    emitted: &mut usize,
    suppressed: &mut usize,
    code: &str,
    severity: DiagnosticSeverity,
    message: impl Into<String>,
    graph_id: Option<&str>,
    node_id: Option<&str>,
) -> Result<(), String> {
    if *emitted >= MAX_OPTIMIZATION_DIAGNOSTICS {
        *suppressed = (*suppressed).saturating_add(1);
        return Ok(());
    }

    let code = DiagnosticCode::new(code).map_err(str::to_string)?;
    let mut diagnostic = Diagnostic::new(
        severity,
        DiagnosticSource::Compiler,
        code,
        message,
    );

    if let Some(graph_id) = graph_id {
        diagnostic = diagnostic.with_graph_context(
            graph_id.to_string(),
            node_id.map(str::to_string),
        );
    }

    diagnostics.push(diagnostic);
    *emitted = (*emitted).saturating_add(1);
    Ok(())
}

/// Превращает причины консервативного поведения оптимизатора в LSP-диагностики.
///
/// Безопасные отказы не считаются ошибками компиляции: они объясняются как
/// Warning/Hint/Information, а исходный IR и корректный FunctionCall сохраняются.
fn append_optimization_diagnostics(
    diagnostics: &mut Vec<Diagnostic>,
    cross_graph: &super::cross_graph::CrossGraphOptimizationReport,
    inlining: &super::inlining::FunctionInliningReport,
    post_inline_dce: &super::cross_graph::PostInliningFunctionDceReport,
) -> Result<(), String> {
    let mut emitted = 0usize;
    let mut suppressed = 0usize;

    let mut unresolved_calls = cross_graph.edges.iter()
        .filter(|edge| !edge.resolved)
        .collect::<Vec<_>>();
    unresolved_calls.sort_by(|left, right| {
        (&left.source_graph_id, &left.source_node_id, &left.callee)
            .cmp(&(&right.source_graph_id, &right.source_node_id, &right.callee))
    });
    for edge in unresolved_calls {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_UNRESOLVED_INTERNAL_CALL",
            DiagnosticSeverity::Warning,
            format!(
                "Не удалось разрешить внутренний вызов '{}'. Межграфовые оптимизации используют консервативный режим и сохраняют потенциально связанные функции.",
                edge.callee
            ),
            Some(&edge.source_graph_id),
            Some(&edge.source_node_id),
        )?;
    }

    let mut pure_violations = cross_graph.declared_pure_violations.clone();
    pure_violations.sort();
    pure_violations.dedup();
    for function_id in pure_violations {
        let graph_id = format!("function:{function_id}");
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_PURE_FUNCTION_SIDE_EFFECT",
            DiagnosticSeverity::Warning,
            format!(
                "Функция '{}' объявлена Pure, но межпроцедурный анализ обнаружил прямой или транзитивный побочный эффект.",
                function_id
            ),
            Some(&graph_id),
            None,
        )?;
    }

    let mut recursive_functions = cross_graph.components.iter()
        .filter(|component| component.recursive)
        .flat_map(|component| component.function_ids.iter().cloned())
        .collect::<Vec<_>>();
    recursive_functions.sort();
    recursive_functions.dedup();
    for function_id in recursive_functions {
        let graph_id = format!("function:{function_id}");
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_RECURSIVE_FUNCTION_NOT_INLINED",
            DiagnosticSeverity::Hint,
            format!(
                "Функция '{}' входит в рекурсивную компоненту вызовов. Safe Function Inlining пропускает рекурсивные функции.",
                function_id
            ),
            Some(&graph_id),
            None,
        )?;
    }

    let mut function_decisions = cross_graph.decisions.iter()
        .filter(|decision| {
            decision.action == "function-eliminated"
                || decision.action == "function-preserved"
        })
        .collect::<Vec<_>>();
    function_decisions.sort_by(|left, right| {
        (&left.function_id, &left.action).cmp(&(&right.function_id, &right.action))
    });
    for decision in function_decisions {
        let eliminated = decision.action == "function-eliminated";
        let graph_id = format!("function:{}", decision.function_id);
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            if eliminated {
                "COMPILER_FUNCTION_ELIMINATED"
            } else {
                "COMPILER_FUNCTION_PRESERVED_CONSERVATIVE"
            },
            if eliminated {
                DiagnosticSeverity::Hint
            } else {
                DiagnosticSeverity::Information
            },
            format!(
                "Функция '{}': {}",
                decision.function_id,
                decision.reason
            ),
            Some(&graph_id),
            None,
        )?;
    }

    let mut interprocedural_limits = Vec::new();
    if cross_graph.call_collection_budget_exhausted {
        interprocedural_limits.push("сбор Call Graph");
    }
    if cross_graph.analysis_budget_exhausted {
        interprocedural_limits.push("анализ достижимости/SCC");
    }
    if cross_graph.return_analysis_budget_exhausted {
        interprocedural_limits.push("Return summaries");
    }
    if cross_graph.parameter_analysis_budget_exhausted {
        interprocedural_limits.push("Parameter summaries");
    }
    if cross_graph.expression_return_analysis_budget_exhausted {
        interprocedural_limits.push("Expression Return summaries");
    }
    if cross_graph.propagation_budget_exhausted {
        interprocedural_limits.push("межпроцедурная propagation");
    }
    if !interprocedural_limits.is_empty() {
        interprocedural_limits.sort_unstable();
        interprocedural_limits.dedup();
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_INTERPROCEDURAL_ANALYSIS_BUDGET",
            DiagnosticSeverity::Information,
            format!(
                "Межпроцедурный анализ достиг лимита в фазах: {} ({} work items). Неизвестные зависимости сохранены, соответствующие удаления отключены.",
                interprocedural_limits.join(", "),
                cross_graph.analysis_work_items
            ),
            Some("VisualProject"),
            None,
        )?;
    }

    let mut rejected_candidates = inlining.candidates_detail.iter()
        .filter(|candidate| !candidate.eligible && candidate.call_sites > 0)
        .collect::<Vec<_>>();
    rejected_candidates.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    for candidate in rejected_candidates {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_SAFE_INLINE_NOT_ELIGIBLE",
            DiagnosticSeverity::Hint,
            format!(
                "Функция '{}' не встроена в {} call site(s): {}",
                candidate.function_id,
                candidate.call_sites,
                candidate.reason
            ),
            Some(&candidate.graph_id),
            None,
        )?;
    }

    if inlining.budget_exhausted {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_SAFE_INLINE_ANALYSIS_BUDGET",
            DiagnosticSeverity::Information,
            format!(
                "Анализ Safe Function Inlining остановлен по лимиту work items ({}). Необработанные вызовы оставлены без изменений.",
                inlining.work_items
            ),
            Some("VisualProject"),
            None,
        )?;
    }

    if inlining.round_budget_exhausted {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_SAFE_INLINE_ROUND_BUDGET",
            DiagnosticSeverity::Information,
            format!(
                "Достигнут лимит bottom-up раундов Safe Function Inlining ({}/{}). Оставшиеся вложенные вызовы будут скомпилированы обычным путём.",
                inlining.inlining_rounds,
                inlining.max_inlining_rounds
            ),
            Some("VisualProject"),
            None,
        )?;
    }

    let mut budget_skips = inlining.budget_skip_details.iter().collect::<Vec<_>>();
    budget_skips.sort_by(|left, right| {
        (&left.call_graph_id, &left.call_node_id, &left.function_id)
            .cmp(&(&right.call_graph_id, &right.call_node_id, &right.function_id))
    });
    for skipped in budget_skips {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_SAFE_INLINE_BUDGET_SKIP",
            DiagnosticSeverity::Hint,
            format!(
                "Вызов функции '{}' не встроен из-за project-wide growth budget: {}. Исходный FunctionCall сохранён.",
                skipped.function_id,
                skipped.reason
            ),
            Some(&skipped.call_graph_id),
            Some(&skipped.call_node_id),
        )?;
    }

    let mut apply_failures = inlining.apply_failure_details.iter().collect::<Vec<_>>();
    apply_failures.sort_by(|left, right| {
        (&left.call_graph_id, &left.call_node_id, &left.function_id)
            .cmp(&(&right.call_graph_id, &right.call_node_id, &right.function_id))
    });
    for failure in apply_failures {
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_SAFE_INLINE_APPLY_FAILURE",
            DiagnosticSeverity::Warning,
            format!(
                "Не удалось безопасно встроить '{}': {}. Изменения call site отменены, исходный FunctionCall сохранён.",
                failure.function_id,
                failure.reason
            ),
            Some(&failure.call_graph_id),
            Some(&failure.call_node_id),
        )?;
    }

    if post_inline_dce.budget_exhausted || post_inline_dce.conservative_fallback {
        let reason = if post_inline_dce.budget_exhausted {
            "достигнут лимит анализа"
        } else {
            "обнаружен неразрешённый вызов"
        };
        push_optimization_diagnostic(
            diagnostics,
            &mut emitted,
            &mut suppressed,
            "COMPILER_POST_INLINE_DCE_FALLBACK",
            DiagnosticSeverity::Information,
            format!(
                "Повторный Function DCE после inlining перешёл в консервативный режим: {}. Функции сохранены, чтобы не удалить потенциально используемый код.",
                reason
            ),
            Some("VisualProject"),
            None,
        )?;
    }

    if suppressed > 0 {
        let code = DiagnosticCode::new("COMPILER_OPTIMIZATION_DIAGNOSTICS_TRUNCATED")
            .map_err(str::to_string)?;
        diagnostics.push(
            Diagnostic::new(
                DiagnosticSeverity::Information,
                DiagnosticSource::Compiler,
                code,
                format!(
                    "Ограничение диагностики оптимизатора: скрыто ещё {} сообщений. Подробные причины доступны в OptimizationReport.",
                    suppressed
                ),
            )
            .with_graph_context("VisualProject", None),
        );
    }

    Ok(())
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
    use super::{compile_visual_project_json, compile_visual_project_uncached, run_compiler_passes};
    use crate::visual::compiler::backend::PawnSourceGenerator;
    use crate::diagnostics::{DiagnosticSeverity, DiagnosticSource};

    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-integration.json");
    const GOLDEN_CONTRACT: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-golden-contract.json");

    #[test]
    fn production_pipeline_uses_registered_compiler_passes_in_stable_order() {
        let lowered = super::super::lowering::lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let report = run_compiler_passes(&lowered.ir);

        assert_eq!(
            report.pass_executions.iter().map(|pass| pass.name.as_str()).collect::<Vec<_>>(),
            vec!["control-flow-analysis", "ir-metrics"]
        );
        assert_eq!(
            report.pass_executions[0].graphs_processed,
            lowered.ir.graphs.len()
        );
        assert_eq!(
            report.total_operations,
            lowered.ir.graphs.iter().map(|graph| graph.operations.len()).sum::<usize>()
        );
        assert_eq!(
            report.total_blocks,
            lowered.ir.graphs.iter().map(|graph| graph.control_flow.blocks.len()).sum::<usize>()
        );
    }

    #[test]
    fn production_pipeline_generates_pawn_and_source_map() {
        let generated = compile_visual_project_json(FIXTURE)
            .expect("Корректный VisualProject должен пройти Rust Compiler Pipeline");

        assert!(generated.code.contains("stock CalculateScore"));
        assert!(generated.code.contains("public OnGameModeInit"));
        assert!(!generated.source_map.is_empty());
        assert_eq!(generated.source_map_version, 2);
        assert!(generated.optimization_report.decisions.iter().all(|decision| {
            !decision.graph_id.is_empty()
                && !decision.node_id.is_empty()
                && !decision.pass.is_empty()
                && !decision.reason.is_empty()
        }));

        for mapping in &generated.source_map {
            assert!(mapping.generated_line_start >= 1);
            assert!(mapping.generated_line_end >= mapping.generated_line_start);
            assert!(!mapping.source_graph_id.is_empty());
            assert!(!mapping.source_node_id.is_empty());
        }
    }

    #[test]
    fn golden_contract_protects_pawn_output_and_source_map_v2() {
        let contract: serde_json::Value = serde_json::from_str(GOLDEN_CONTRACT)
            .expect("Golden contract должен быть корректным JSON");
        let generated = compile_visual_project_uncached(FIXTURE)
            .expect("Golden fixture должен собираться production Rust pipeline");

        let expected_version = contract["sourceMapVersion"]
            .as_u64()
            .expect("Golden contract должен задавать SourceMap version");
        assert_eq!(u64::from(generated.source_map_version), expected_version);

        let expected_fragments = contract["requiredCodeFragments"]
            .as_array()
            .expect("Golden contract должен содержать обязательные Pawn-фрагменты");
        for fragment in expected_fragments {
            let fragment = fragment.as_str().expect("Pawn fragment должен быть строкой");
            assert!(
                generated.code.contains(fragment),
                "Generated Pawn не содержит golden fragment: {fragment}"
            );
        }

        let minimum_mappings = contract["minimumSourceMappings"]
            .as_u64()
            .expect("Golden contract должен задавать минимальное число SourceMap ranges");
        assert!(generated.source_map.len() >= minimum_mappings as usize);

        // SourceMap должен ссылаться только на реальные операции исходного Visual IR.
        // Это защищает связь между Blueprint Node, OperationId и Pawn backend mapping
        // после Cross-Graph Optimization, CFG DCE и incremental unit assembly.
        let lowered = super::super::lowering::lower_visual_project_json(FIXTURE)
            .expect("Golden fixture должен проходить исходный Lowering");
        let original_operation_ids = lowered.ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<std::collections::BTreeSet<_>>();

        // Проверяем UTF-16 LSP columns, границы каждой карты и отсутствие mappings,
        // которые указывают на чужой graph/node или удалённую/несуществующую operation.
        let generated_lines = generated.code.split('\n').collect::<Vec<_>>();
        for mapping in &generated.source_map {
            assert!(mapping.generated_line_start >= 1);
            assert!(mapping.generated_line_end >= mapping.generated_line_start);
            assert!(mapping.generated_line_end <= generated_lines.len());
            assert_eq!(mapping.generated_column_start, 0);

            assert_eq!(mapping.source_graph_id, mapping.operation_id.graph_id);
            assert_eq!(mapping.source_node_id, mapping.operation_id.node_id);
            assert!(
                original_operation_ids.contains(&mapping.operation_id),
                "SourceMap содержит неизвестный OperationId: {:?}",
                mapping.operation_id
            );

            let start_line = generated_lines
                .get(mapping.generated_line_start - 1)
                .expect("SourceMap start line должен находиться внутри Pawn source");
            let end_line = generated_lines
                .get(mapping.generated_line_end - 1)
                .expect("SourceMap end line должен находиться внутри Pawn source");
            assert!(
                mapping.generated_column_start <= start_line.encode_utf16().count(),
                "UTF-16 start column выходит за границы generated Pawn line {}",
                mapping.generated_line_start
            );
            assert_eq!(
                mapping.generated_column_end,
                end_line.encode_utf16().count(),
                "UTF-16 end column не совпадает с generated Pawn line {}",
                mapping.generated_line_end
            );
        }

        // Golden mappings фиксируют ownership важных event/function nodes,
        // а также доказывают, что mapping range покрывает ожидаемую Pawn-инструкцию.
        let required_mappings = contract["requiredSourceMappings"]
            .as_array()
            .expect("Golden contract должен содержать requiredSourceMappings");
        for expected in required_mappings {
            let graph_id = expected["graphId"]
                .as_str()
                .expect("Golden mapping должен содержать graphId");
            let node_id = expected["nodeId"]
                .as_str()
                .expect("Golden mapping должен содержать nodeId");
            let code_fragment = expected["requiredCodeFragment"]
                .as_str()
                .expect("Golden mapping должен содержать requiredCodeFragment");

            let node_mappings = generated.source_map.iter()
                .filter(|mapping| {
                    mapping.source_graph_id == graph_id
                        && mapping.source_node_id == node_id
                        && mapping.operation_id.graph_id == graph_id
                        && mapping.operation_id.node_id == node_id
                })
                .collect::<Vec<_>>();
            assert!(
                !node_mappings.is_empty(),
                "SourceMap потерял ownership для Visual Node {graph_id}::{node_id}"
            );

            let mapping_contains_code = node_mappings.iter().any(|mapping| {
                let Some(lines) = generated_lines.get(
                    mapping.generated_line_start.saturating_sub(1)
                        ..mapping.generated_line_end
                ) else {
                    return false;
                };
                lines.join("\n").contains(code_fragment)
            });
            assert!(
                mapping_contains_code,
                "SourceMap mapping {graph_id}::{node_id} не покрывает Pawn fragment: {code_fragment}"
            );
        }

        // Повторная production сборка обязана выдавать byte-for-byte стабильную карту.
        let repeated = compile_visual_project_uncached(FIXTURE)
            .expect("Повторная golden сборка должна проходить");
        assert_eq!(generated.code, repeated.code);
        assert_eq!(generated.source_map, repeated.source_map);

        // Трасса оптимизации должна быть детерминированно отсортирована.
        let decisions = &generated.optimization_report.decisions;
        let mut sorted = decisions.clone();
        sorted.sort_by(|left, right| {
            left.graph_id.cmp(&right.graph_id)
                .then_with(|| left.node_id.cmp(&right.node_id))
                .then_with(|| left.pass.cmp(&right.pass))
                .then_with(|| left.action.cmp(&right.action))
                .then_with(|| left.pin_id.cmp(&right.pin_id))
        });
        assert_eq!(*decisions, sorted, "Optimization trace должен иметь стабильный порядок");
    }

    #[test]
    fn production_pipeline_reports_unreachable_blueprint_nodes() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        let nodes = project
            .pointer_mut("/eventGraph/nodes")
            .and_then(serde_json::Value::as_array_mut)
            .expect("Fixture должен содержать Event Graph Nodes");

        // Добавляем валидный, но не подключённый Exec Node.
        // Он должен получить предупреждение и не ломать генерацию Pawn.
        nodes.push(serde_json::json!({
            "id": "orphan_print",
            "kind": "print",
            "title": "print",
            "x": 1800,
            "y": 420,
            "pins": [
                {
                    "id": "orphan_print_in",
                    "name": "In",
                    "type": "exec",
                    "direction": "input"
                },
                {
                    "id": "orphan_print_text",
                    "name": "Text",
                    "type": "string",
                    "direction": "input"
                },
                {
                    "id": "orphan_print_out",
                    "name": "Then",
                    "type": "exec",
                    "direction": "output"
                }
            ],
            "pinValues": {
                "orphan_print_text": "Unreachable"
            }
        }));

        let json = serde_json::to_string(&project)
            .expect("Изменённый VisualProject должен сериализоваться");

        let generated = compile_visual_project_uncached(&json)
            .expect("Недостижимая нода должна выдавать warning, а не ломать генерацию");

        let warning = generated
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code.as_str() == "VISUAL_UNREACHABLE_BLOCK")
            .expect("Для недостижимой ноды должна быть создана диагностика");

        assert_eq!(warning.severity, DiagnosticSeverity::Warning);
        assert_eq!(warning.source, DiagnosticSource::Visual);
        assert_eq!(warning.graph_id.as_deref(), Some("eventGraph"));
        assert_eq!(warning.node_id.as_deref(), Some("orphan_print"));
        assert!(warning.message.contains("недостижим"));
        assert!(generated.code.contains("public OnGameModeInit"));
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
    fn production_incremental_units_match_full_generation_byte_for_byte() {
        let incremental = compile_visual_project_uncached(FIXTURE)
            .expect("Incremental production pipeline должен собирать fixture");
        let lowered = super::super::lowering::lower_visual_project_json(FIXTURE)
            .expect("Fixture должен проходить lowering");
        let mut optimized_ir = lowered.ir.clone();
        let cross_graph_report =
            super::super::cross_graph::run_cross_graph_optimization(&mut optimized_ir);
        let retained_after_cross_graph = optimized_ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<Vec<_>>();
        let mut source_map = lowered.source_map.clone();
        source_map.retain_operations(&retained_after_cross_graph);
        let mut inlining_report = super::super::inlining::apply_safe_function_inlining(
            &mut optimized_ir,
            &mut source_map,
            &cross_graph_report,
            super::super::inlining::FunctionInliningConfig::default(),
        );
        let post_inline_dce = super::super::cross_graph::run_post_inlining_function_dce(
            &mut optimized_ir,
            super::super::cross_graph::CrossGraphOptimizationConfig::default(),
        );
        inlining_report.post_inline_functions_before = post_inline_dce.functions_before;
        inlining_report.post_inline_functions_retained = post_inline_dce.functions_retained;
        inlining_report.post_inline_functions_eliminated = post_inline_dce.functions_eliminated;
        inlining_report.post_inline_dce_work_items = post_inline_dce.work_items;
        inlining_report.post_inline_dce_budget_exhausted = post_inline_dce.budget_exhausted;
        inlining_report.post_inline_dce_conservative_fallback = post_inline_dce.conservative_fallback;
        let retained_after_post_inline_dce = optimized_ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<Vec<_>>();
        source_map.retain_operations(&retained_after_post_inline_dce);
        let mut optimization_report =
            super::super::optimization::run_optimization_passes(&mut optimized_ir);
        optimization_report.cross_graph = cross_graph_report.clone();
        optimization_report.function_inlining = inlining_report.clone();
        optimization_report.passes.insert(
            0,
            super::super::optimization::OptimizationPassReport {
                name: "cross-graph-call-graph".to_string(),
                graphs_processed: lowered.ir.graphs.len(),
                iterations: cross_graph_report.functions_analyzed,
                optimized_items: cross_graph_report.reachable_functions,
                removed_items: cross_graph_report.eliminated_functions,
                preserved_items: cross_graph_report.side_effecting_functions,
            },
        );
        optimization_report.passes.insert(
            1,
            super::super::optimization::OptimizationPassReport {
                name: "safe-function-inlining".to_string(),
                graphs_processed: optimized_ir.graphs.len(),
                iterations: inlining_report.call_sites_analyzed,
                optimized_items: inlining_report.inlined_calls,
                removed_items: inlining_report.inlined_calls,
                preserved_items: inlining_report.rejected_candidates
                    .saturating_add(inlining_report.apply_failures),
            },
        );
        optimization_report.passes.insert(
            2,
            super::super::optimization::OptimizationPassReport {
                name: "post-inlining-function-dce".to_string(),
                graphs_processed: optimized_ir.graphs.len(),
                iterations: post_inline_dce.work_items,
                optimized_items: post_inline_dce.functions_eliminated,
                removed_items: post_inline_dce.functions_eliminated,
                preserved_items: if post_inline_dce.conservative_fallback {
                    post_inline_dce.functions_before
                } else {
                    post_inline_dce.functions_retained
                },
            },
        );
        optimization_report.decisions =
            super::collect_optimization_decisions(&lowered.ir, &optimized_ir);
        let retained_ids = optimized_ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<Vec<_>>();
        source_map.retain_operations(&retained_ids);
        let mut full = PawnSourceGenerator::generate(&optimized_ir, &source_map)
            .expect("Full backend должен генерировать fixture");
        full.optimization_report = optimization_report;

        // Сравниваем именно детерминированные артефакты компиляции.
        // OptimizationReport — telemetry snapshot: новый analysis pass может
        // иметь разный набор вычисленных метрик в incremental и full пути,
        // хотя Pawn и SourceMap полностью идентичны.
        assert_eq!(incremental.source_map_version, full.source_map_version);
        assert_eq!(incremental.code, full.code);
        assert_eq!(incremental.source_map, full.source_map);
    }

    #[test]
    fn production_pipeline_exposes_safe_function_inlining_phase_metrics() {
        let generated = compile_visual_project_uncached(FIXTURE)
            .expect("Production pipeline должен успешно завершить compiler passes");

        let report = &generated.optimization_report;
        assert!(report.passes.iter().any(|pass| pass.name == "safe-function-inlining"));
        assert!(
            report.function_inlining.inlined_calls
                <= report.function_inlining.call_sites_analyzed,
            "Нельзя встроить больше вызовов, чем было проанализировано"
        );
        assert!(
            report.function_inlining.inlined_calls
                .saturating_add(report.function_inlining.apply_failures)
                <= report.function_inlining.call_sites_analyzed,
            "Успешные и отклонённые apply sites не должны превышать число вызовов"
        );
        assert_eq!(
            report.function_inlining.apply_failures,
            report.function_inlining.apply_failure_details.len()
        );
        assert!(
            report.function_inlining.inlined_calls
                <= report.function_inlining.max_total_inlined_calls
        );
        assert!(
            report.function_inlining.inlined_operations
                <= report.function_inlining.max_total_inlined_operations
        );
        assert!(
            report.function_inlining.inlined_expressions
                <= report.function_inlining.max_total_inlined_expressions
        );
        assert!(
            report.function_inlining.inlined_data_edges
                <= report.function_inlining.max_total_inlined_data_edges
        );
        assert!(
            report.function_inlining.inlined_execution_edges
                <= report.function_inlining.max_total_inlined_execution_edges
        );
        assert_eq!(
            report.function_inlining.budget_skipped_calls,
            report.function_inlining.budget_skip_details.len()
        );
        assert!(report.passes.iter().any(|pass| {
            pass.name == "post-inlining-function-dce"
        }));

        let inline_pass = report.passes.iter()
            .find(|pass| pass.name == "safe-function-inlining")
            .expect("OptimizationReport должен содержать Safe Function Inlining pass");
        assert_eq!(inline_pass.optimized_items, report.function_inlining.inlined_calls);
        assert_eq!(inline_pass.iterations, report.function_inlining.call_sites_analyzed);
    }

    #[test]
    fn production_unit_cache_reuses_artifacts_without_changing_output() {
        let first = compile_visual_project_uncached(FIXTURE)
            .expect("Первый unit compilation должен пройти");
        let second = compile_visual_project_uncached(FIXTURE)
            .expect("Повторный unit compilation должен пройти");
        assert_eq!(first, second);
    }

    #[test]
    fn failed_compilation_is_not_cached_as_a_successful_artifact() {
        let invalid = "{ invalid json }";

        assert!(compile_visual_project_json(invalid).is_err());
        assert!(compile_visual_project_json(invalid).is_err());
    }
}

#[cfg(test)]
mod optimization_diagnostic_tests {
    use super::append_optimization_diagnostics;
    use crate::diagnostics::DiagnosticSeverity;
    use crate::visual::compiler::cross_graph::{
        CrossGraphCallEdge, CrossGraphComponent, CrossGraphFunctionDecision,
        CrossGraphOptimizationReport, PostInliningFunctionDceReport,
    };
    use crate::visual::compiler::inlining::{
        FunctionInliningApplyFailure, FunctionInliningBudgetSkip, FunctionInliningCandidate,
        FunctionInliningReport,
    };

    #[test]
    fn emits_graph_contextual_diagnostics_for_optimization_skips() {
        let cross_graph = CrossGraphOptimizationReport {
            declared_pure_violations: vec!["fn_impure".into()],
            edges: vec![CrossGraphCallEdge {
                caller_function_id: None,
                callee: "MissingFunction".into(),
                source_graph_id: "eventGraph".into(),
                source_node_id: "call_missing".into(),
                resolved: false,
            }],
            components: vec![CrossGraphComponent {
                function_ids: vec!["fn_recursive".into()],
                recursive: true,
            }],
            analysis_budget_exhausted: true,
            analysis_work_items: 17,
            decisions: vec![
                CrossGraphFunctionDecision {
                    function_id: "fn_dead".into(),
                    action: "function-eliminated".into(),
                    reason: "Функция не достижима из Event Graph.".into(),
                },
                CrossGraphFunctionDecision {
                    function_id: "fn_kept".into(),
                    action: "function-preserved".into(),
                    reason: "Анализ завершился безопасным fallback.".into(),
                },
            ],
            ..CrossGraphOptimizationReport::default()
        };
        let inlining = FunctionInliningReport {
            budget_exhausted: true,
            work_items: 11,
            inlining_rounds: 4,
            max_inlining_rounds: 4,
            round_budget_exhausted: true,
            candidates_detail: vec![FunctionInliningCandidate {
                function_id: "fn_large".into(),
                graph_id: "function:fn_large".into(),
                call_sites: 2,
                operation_count: 90,
                expression_count: 120,
                eligible: false,
                reason: "превышен лимит размера функции".into(),
                planned_sites: Vec::new(),
            }],
            budget_skip_details: vec![FunctionInliningBudgetSkip {
                function_id: "fn_budget".into(),
                call_graph_id: "eventGraph".into(),
                call_node_id: "call_budget".into(),
                reason: "превышен лимит Execution Edges".into(),
            }],
            apply_failure_details: vec![FunctionInliningApplyFailure {
                function_id: "fn_apply".into(),
                call_graph_id: "function:fn_caller".into(),
                call_node_id: "call_apply".into(),
                reason: "не удалось сопоставить SourceMap".into(),
            }],
            ..FunctionInliningReport::default()
        };
        let post_inline_dce = PostInliningFunctionDceReport {
            budget_exhausted: true,
            conservative_fallback: true,
            ..PostInliningFunctionDceReport::default()
        };

        let mut diagnostics = Vec::new();
        append_optimization_diagnostics(
            &mut diagnostics,
            &cross_graph,
            &inlining,
            &post_inline_dce,
        )
        .expect("Optimization diagnostics должны создаваться");

        let codes = diagnostics.iter()
            .map(|diagnostic| diagnostic.code.as_str())
            .collect::<Vec<_>>();
        for expected in [
            "COMPILER_UNRESOLVED_INTERNAL_CALL",
            "COMPILER_PURE_FUNCTION_SIDE_EFFECT",
            "COMPILER_RECURSIVE_FUNCTION_NOT_INLINED",
            "COMPILER_INTERPROCEDURAL_ANALYSIS_BUDGET",
            "COMPILER_FUNCTION_ELIMINATED",
            "COMPILER_FUNCTION_PRESERVED_CONSERVATIVE",
            "COMPILER_SAFE_INLINE_NOT_ELIGIBLE",
            "COMPILER_SAFE_INLINE_ANALYSIS_BUDGET",
            "COMPILER_SAFE_INLINE_ROUND_BUDGET",
            "COMPILER_SAFE_INLINE_BUDGET_SKIP",
            "COMPILER_SAFE_INLINE_APPLY_FAILURE",
            "COMPILER_POST_INLINE_DCE_FALLBACK",
        ] {
            assert!(codes.contains(&expected), "Отсутствует диагностика {expected}");
        }

        let unresolved = diagnostics.iter()
            .find(|diagnostic| diagnostic.code.as_str() == "COMPILER_UNRESOLVED_INTERNAL_CALL")
            .expect("Unresolved call diagnostic");
        assert_eq!(unresolved.severity, DiagnosticSeverity::Warning);
        assert_eq!(unresolved.graph_id.as_deref(), Some("eventGraph"));
        assert_eq!(unresolved.node_id.as_deref(), Some("call_missing"));

        let budget_skip = diagnostics.iter()
            .find(|diagnostic| diagnostic.code.as_str() == "COMPILER_SAFE_INLINE_BUDGET_SKIP")
            .expect("Budget skip diagnostic");
        assert_eq!(budget_skip.graph_id.as_deref(), Some("eventGraph"));
        assert_eq!(budget_skip.node_id.as_deref(), Some("call_budget"));

        let apply_failure = diagnostics.iter()
            .find(|diagnostic| diagnostic.code.as_str() == "COMPILER_SAFE_INLINE_APPLY_FAILURE")
            .expect("Apply failure diagnostic");
        assert_eq!(apply_failure.graph_id.as_deref(), Some("function:fn_caller"));
        assert_eq!(apply_failure.node_id.as_deref(), Some("call_apply"));
    }

    #[test]
    fn caps_optimizer_diagnostics_and_reports_suppressed_count() {
        let cross_graph = CrossGraphOptimizationReport {
            edges: (0..300)
                .map(|index| CrossGraphCallEdge {
                    caller_function_id: None,
                    callee: format!("Missing{index}"),
                    source_graph_id: "eventGraph".into(),
                    source_node_id: format!("call_{index:03}"),
                    resolved: false,
                })
                .collect(),
            ..CrossGraphOptimizationReport::default()
        };

        let mut diagnostics = Vec::new();
        append_optimization_diagnostics(
            &mut diagnostics,
            &cross_graph,
            &FunctionInliningReport::default(),
            &PostInliningFunctionDceReport::default(),
        )
        .expect("Diagnostics должны ограничиваться без ошибки");

        assert_eq!(diagnostics.len(), 257);
        let truncated = diagnostics.last().expect("Truncation diagnostic");
        assert_eq!(
            truncated.code.as_str(),
            "COMPILER_OPTIMIZATION_DIAGNOSTICS_TRUNCATED"
        );
        assert!(truncated.message.contains("44"));
    }

    #[test]
    fn corrupted_persistent_manifest_is_reported_and_codegen_recovers() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        // Уникальный каталог не пересекается с другими параллельными тестами.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("Системное время должно быть после UNIX epoch")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "samp-engine-cache-recovery-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).expect("Создание тестового cache directory");
        fs::write(directory.join("manifest.json"), b"{ broken manifest")
            .expect("Создание повреждённого manifest");

        const FIXTURE: &str =
            include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let generated = super::compile_visual_project_json_with_cache_dir(FIXTURE, &directory)
            .expect("Повреждение cache manifest не должно блокировать генерацию Pawn");

        assert!(generated.code.contains("public OnGameModeInit"));
        let recovery = generated
            .diagnostics
            .iter()
            .find(|diagnostic| {
                diagnostic.code.as_str() == "COMPILER_PERSISTENT_CACHE_RECOVERY"
            })
            .expect("Повреждённый manifest должен дать диагностическое предупреждение");
        assert_eq!(recovery.severity, DiagnosticSeverity::Warning);

        fs::remove_dir_all(&directory).expect("Очистка тестового cache directory");
    }
}
