//! Анализ инкрементальной компиляции Visual Graph.
//!
//! Модуль строит стабильные fingerprints графов и независимых backend units.
//! Зависимости Function Graph учитываются транзитивно, включая циклические вызовы.
//! Изменение контракта fingerprint требует инвалидации всех старых unit cache entries.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::lowering::lower_visual_project_json;

/// Версия алгоритма fingerprint. Изменение алгоритма должно инвалидировать старые кэши.
pub const GRAPH_FINGERPRINT_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IncrementalCompilationPlan {
    pub fingerprint_version: u32,
    pub reused_graphs: Vec<String>,
    pub recompiled_graphs: Vec<String>,
    pub added_graphs: Vec<String>,
    pub removed_graphs: Vec<String>,
    pub dependency_invalidated_graphs: Vec<String>,
    pub full_rebuild_reason: Option<String>,
}

#[derive(Debug, Clone)]
struct GraphRecord {
    fingerprint: String,
    dependencies: BTreeSet<String>,
}

#[derive(Debug, Clone)]
struct ProjectSnapshot {
    metadata_fingerprint: String,
    globals_fingerprint: String,
    graphs: BTreeMap<String, GraphRecord>,
}

/// Строит план по двум состояниям проекта. Оба документа проходят полный
/// production lowering/validation до анализа fingerprint.
pub fn analyze_incremental_changes(
    previous_json: &str,
    current_json: &str,
) -> Result<IncrementalCompilationPlan, String> {
    let previous = build_snapshot(previous_json)?;
    let current = build_snapshot(current_json)?;

    let mut added = BTreeSet::new();
    let mut removed = BTreeSet::new();
    let mut changed = BTreeSet::new();

    for (graph_id, record) in &current.graphs {
        match previous.graphs.get(graph_id) {
            None => {
                added.insert(graph_id.clone());
            }
            Some(old) if old.fingerprint != record.fingerprint => {
                changed.insert(graph_id.clone());
            }
            Some(_) => {}
        }
    }

    for graph_id in previous.graphs.keys() {
        if !current.graphs.contains_key(graph_id) {
            removed.insert(graph_id.clone());
        }
    }

    let metadata_changed =
        previous.metadata_fingerprint != current.metadata_fingerprint;
    let globals_changed = previous.globals_fingerprint != current.globals_fingerprint;

    let full_rebuild_reason = if metadata_changed {
        Some("Изменились версия или идентичность проекта; требуется полная компиляция.".to_string())
    } else if globals_changed {
        Some("Изменились глобальные переменные; все графы могут зависеть от них.".to_string())
    } else {
        None
    };

    let mut invalidated = changed.clone();
    invalidated.extend(added.iter().cloned());
    // Удалённая функция больше не имеет собственного compilation unit,
    // но её прежние callers обязаны пересобраться из-за изменившейся зависимости.
    invalidated.extend(removed.iter().cloned());

    if full_rebuild_reason.is_some() {
        invalidated.extend(current.graphs.keys().cloned());
    } else {
        // Строим reverse dependency map из обеих ревизий: удалённая функция
        // тоже должна инвалидировать графы, которые вызывали её до удаления.
        let mut callers_by_callee: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (caller_id, record) in previous.graphs.iter().chain(current.graphs.iter()) {
            for callee_id in &record.dependencies {
                callers_by_callee
                    .entry(callee_id.clone())
                    .or_default()
                    .insert(caller_id.clone());
            }
        }

        let mut queue = VecDeque::from_iter(invalidated.iter().cloned());
        let mut dependency_invalidated = BTreeSet::new();

        while let Some(changed_graph) = queue.pop_front() {
            if let Some(callers) = callers_by_callee.get(&changed_graph) {
                for caller in callers {
                    if current.graphs.contains_key(caller)
                        && invalidated.insert(caller.clone())
                    {
                        dependency_invalidated.insert(caller.clone());
                        queue.push_back(caller.clone());
                    }
                }
            }
        }

        let recompiled = invalidated
            .iter()
            .filter(|graph_id| current.graphs.contains_key(*graph_id))
            .cloned()
            .collect::<BTreeSet<_>>();
        let reused = current
            .graphs
            .keys()
            .filter(|graph_id| !recompiled.contains(*graph_id))
            .cloned()
            .collect::<BTreeSet<_>>();

        return Ok(IncrementalCompilationPlan {
            fingerprint_version: GRAPH_FINGERPRINT_VERSION,
            reused_graphs: reused.into_iter().collect(),
            recompiled_graphs: recompiled.iter().cloned().collect(),
            added_graphs: added.into_iter().collect(),
            removed_graphs: removed.into_iter().collect(),
            dependency_invalidated_graphs: dependency_invalidated.into_iter().collect(),
            full_rebuild_reason,
        });
    }

    let recompiled = invalidated
        .iter()
        .filter(|graph_id| current.graphs.contains_key(*graph_id))
        .cloned()
        .collect::<BTreeSet<_>>();
    let reused = current
        .graphs
        .keys()
        .filter(|graph_id| !recompiled.contains(*graph_id))
        .cloned()
        .collect::<BTreeSet<_>>();

    Ok(IncrementalCompilationPlan {
        fingerprint_version: GRAPH_FINGERPRINT_VERSION,
        reused_graphs: reused.into_iter().collect(),
        recompiled_graphs: recompiled.into_iter().collect(),
        added_graphs: added.into_iter().collect(),
        removed_graphs: removed.into_iter().collect(),
        dependency_invalidated_graphs: Vec::new(),
        full_rebuild_reason,
    })
}

/// Причина решения для отдельного backend compilation unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitRebuildReason {
    GraphAdded,
    GraphRemoved,
    FingerprintChanged,
    DependencyChanged,
    CacheMiss,
    Reused,
}

/// Объяснение incremental planner для одного unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitRebuildDecision {
    pub unit_id: String,
    pub previous_fingerprint: Option<String>,
    pub current_fingerprint: Option<String>,
    pub reason: UnitRebuildReason,
}

/// Сравнивает версии проекта с набором реально доступных cache fingerprints.
pub fn analyze_unit_rebuilds(
    previous_json: &str,
    current_json: &str,
    cached_fingerprints: &BTreeMap<String, String>,
) -> Result<Vec<UnitRebuildDecision>, String> {
    let previous = compilation_unit_fingerprints(previous_json)?;
    let current = compilation_unit_fingerprints(current_json)?;
    let previous_snapshot = build_snapshot(previous_json)?;
    let current_snapshot = build_snapshot(current_json)?;
    let shared_contract_unchanged = previous_snapshot.metadata_fingerprint
        == current_snapshot.metadata_fingerprint
        && previous_snapshot.globals_fingerprint == current_snapshot.globals_fingerprint;
    let all_ids = previous.keys().chain(current.keys()).cloned().collect::<BTreeSet<_>>();

    Ok(all_ids.into_iter().map(|unit_id| {
        let previous_fingerprint = previous.get(&unit_id).cloned();
        let current_fingerprint = current.get(&unit_id).cloned();
        let reason = match (&previous_fingerprint, &current_fingerprint) {
            (None, Some(_)) => UnitRebuildReason::GraphAdded,
            (Some(_), None) => UnitRebuildReason::GraphRemoved,
            (Some(old), Some(new)) if old != new => {
                // Когда локальная семантика графа не изменилась, но его dependency
                // closure получила новый fingerprint, причина — изменение зависимости.
                let dependency_only_change = shared_contract_unchanged
                    && previous_snapshot.graphs.get(&unit_id)
                        .zip(current_snapshot.graphs.get(&unit_id))
                        .is_some_and(|(old_graph, new_graph)| {
                            old_graph.fingerprint == new_graph.fingerprint
                        });
                if dependency_only_change {
                    UnitRebuildReason::DependencyChanged
                } else {
                    UnitRebuildReason::FingerprintChanged
                }
            }
            (Some(_), Some(new)) if cached_fingerprints.get(&unit_id) == Some(new) => {
                UnitRebuildReason::Reused
            }
            (Some(_), Some(_)) => UnitRebuildReason::CacheMiss,
            (None, None) => UnitRebuildReason::CacheMiss,
        };
        UnitRebuildDecision {
            unit_id,
            previous_fingerprint,
            current_fingerprint,
            reason,
        }
    }).collect())
}

/// Возвращает стабильный ключ всего набора compilation semantics.
///
/// Ключ не зависит от координат и подписей Blueprint Nodes, но включает
/// проектную идентичность, глобальные переменные, сигнатуры функций,
/// семантику операций и зависимости графов.
pub fn compilation_fingerprint(json: &str) -> Result<String, String> {
    let snapshot = build_snapshot(json)?;
    let graphs = snapshot
        .graphs
        .iter()
        .map(|(graph_id, record)| (graph_id.clone(), record.fingerprint.clone()))
        .collect::<BTreeMap<_, _>>();

    let cache_contract = serde_json::json!({
        "generatorVersion": 3,
        "sourceMapVersion": 2,
        "fingerprintVersion": GRAPH_FINGERPRINT_VERSION,
        "metadata": snapshot.metadata_fingerprint,
        "globals": snapshot.globals_fingerprint,
        "graphs": graphs,
    });

    fingerprint(&cache_contract)
}


/// Строит fingerprints независимых backend units с учётом общего контракта проекта.
pub fn compilation_unit_fingerprints(json: &str) -> Result<BTreeMap<String, String>, String> {
    let snapshot = build_snapshot(json)?;
    let shared_contract = serde_json::json!({
        "generatorVersion": 3,
        "sourceMapVersion": 2,
        "fingerprintVersion": GRAPH_FINGERPRINT_VERSION,
        "metadata": snapshot.metadata_fingerprint,
        "globals": snapshot.globals_fingerprint,
    });
    let shared_fingerprint = fingerprint(&shared_contract)?;
    let mut result = BTreeMap::new();
    result.insert("project:shared".to_string(), shared_fingerprint.clone());

    for (graph_id, record) in &snapshot.graphs {
        // Включаем всю достижимую dependency closure, а не только прямых callers.
        // BTreeSet одновременно обеспечивает детерминированный порядок и завершение
        // обхода при взаимной рекурсии A -> B -> A.
        let dependency_closure = transitive_dependency_closure(&snapshot.graphs, graph_id);
        let dependencies = dependency_closure
            .iter()
            .map(|dependency_id| {
                let dependency_fingerprint = snapshot.graphs
                    .get(dependency_id)
                    .map(|dependency| dependency.fingerprint.as_str())
                    .unwrap_or("missing-dependency");
                (dependency_id.clone(), dependency_fingerprint)
            })
            .collect::<BTreeMap<_, _>>();
        let contract = serde_json::json!({
            "shared": shared_fingerprint,
            "graphId": graph_id,
            "graph": record.fingerprint,
            "dependencies": dependencies,
        });
        result.insert(graph_id.clone(), fingerprint(&contract)?);
    }

    result.insert("project:entry-point".to_string(), fingerprint(&serde_json::json!({
        "generatorVersion": 3,
        "sourceMapVersion": 2,
        "fingerprintVersion": GRAPH_FINGERPRINT_VERSION,
        "unit": "pawn-entry-point",
        "shared": shared_fingerprint,
    }))?);
    Ok(result)
}


/// Возвращает отсортированное транзитивное замыкание зависимостей графа.
fn transitive_dependency_closure(
    graphs: &BTreeMap<String, GraphRecord>,
    graph_id: &str,
) -> BTreeSet<String> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();

    if let Some(record) = graphs.get(graph_id) {
        queue.extend(record.dependencies.iter().cloned());
    }

    while let Some(dependency_id) = queue.pop_front() {
        if !visited.insert(dependency_id.clone()) {
            continue;
        }

        if let Some(dependency) = graphs.get(&dependency_id) {
            queue.extend(dependency.dependencies.iter().cloned());
        }
    }

    visited
}

fn build_snapshot(json: &str) -> Result<ProjectSnapshot, String> {
    // Полная валидация защищает fingerprint от некорректной или неполной модели.
    lower_visual_project_json(json)?;

    let document: Value = serde_json::from_str(json)
        .map_err(|error| format!("Incremental Planner: некорректный JSON: {error}"))?;

    let root = document
        .as_object()
        .ok_or_else(|| "Incremental Planner: корень проекта должен быть объектом".to_string())?;

    let metadata = serde_json::json!({
        "id": root.get("id").cloned().unwrap_or(Value::Null),
        "version": root.get("version").cloned().unwrap_or(Value::Null),
        "name": root.get("name").cloned().unwrap_or(Value::Null),
    });
    let globals = root.get("globals").cloned().unwrap_or(Value::Null);

    let mut graphs = BTreeMap::new();
    let event_graph = root
        .get("eventGraph")
        .ok_or_else(|| "Incremental Planner: отсутствует eventGraph".to_string())?;
    graphs.insert(
        "eventGraph".to_string(),
        graph_record(event_graph)?,
    );

    let functions = root
        .get("functions")
        .and_then(Value::as_array)
        .ok_or_else(|| "Incremental Planner: functions должен быть массивом".to_string())?;

    for function in functions {
        let function_id = function
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Incremental Planner: у функции отсутствует строковый id".to_string())?;
        let graph_id = format!("function:{function_id}");
        if graphs.insert(graph_id.clone(), graph_record(function)?).is_some() {
            return Err(format!("Incremental Planner: повторный Graph ID '{graph_id}'"));
        }
    }

    Ok(ProjectSnapshot {
        metadata_fingerprint: fingerprint(&metadata)?,
        globals_fingerprint: fingerprint(&globals)?,
        graphs,
    })
}

fn graph_record(graph: &Value) -> Result<GraphRecord, String> {
    // Координаты и подписи интерфейса не влияют на Pawn semantics:
    // перемещение ноды не должно запускать повторную компиляцию.
    let mut compilation_graph = graph.clone();
    if let Some(nodes) = compilation_graph.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes {
            if let Some(node) = node.as_object_mut() {
                node.remove("x");
                node.remove("y");

                // У Call title/subtitle входят в IrOpcode: например, title задаёт
                // NativeCall symbol, а subtitle различает native/function call.
                // Их нельзя исключать из fingerprint, иначе cache может вернуть
                // Pawn-код с устаревшим именем вызываемой функции.
                if node.get("kind").and_then(Value::as_str) != Some("call") {
                    node.remove("title");
                    node.remove("subtitle");
                }
            }
        }
    }
    let fingerprint = fingerprint(&compilation_graph)?;
    let nodes = graph
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| "Incremental Planner: graph nodes должен быть массивом".to_string())?;

    let dependencies = nodes
        .iter()
        .filter_map(|node| node.get("functionId").and_then(Value::as_str))
        .map(|function_id| format!("function:{function_id}"))
        .collect();

    Ok(GraphRecord {
        fingerprint,
        dependencies,
    })
}

/// FNV-1a 64-bit: алгоритм задан явно и не зависит от реализации DefaultHasher.
fn fingerprint(value: &Value) -> Result<String, String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| format!("Incremental Planner: сериализация fingerprint: {error}"))?;
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    Ok(format!("fnv1a64-v{GRAPH_FINGERPRINT_VERSION}-{hash:016x}"))
}

#[cfg(test)]
mod tests {
    use super::analyze_incremental_changes;
    use serde_json::Value;

    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

    fn project() -> serde_json::Value {
        serde_json::from_str(FIXTURE).expect("Golden VisualProject должен быть корректным")
    }

    fn json(value: &serde_json::Value) -> String {
        serde_json::to_string(value).expect("VisualProject должен сериализоваться")
    }

    #[test]
    fn unchanged_project_reuses_every_graph() {
        let plan = analyze_incremental_changes(FIXTURE, FIXTURE)
            .expect("Одинаковые проекты должны анализироваться");
        assert!(plan.recompiled_graphs.is_empty());
        assert_eq!(
            plan.reused_graphs,
            vec!["eventGraph".to_string(), "function:fn_calculate_score".to_string()]
        );
        assert!(plan.full_rebuild_reason.is_none());
    }

    #[test]
    fn changed_function_invalidates_its_callers_transitively() {
        let previous = project();
        let mut current = project();
        // Меняем только семантику тела функции, оставляя caller неизменным.
        // Так тест изолированно проверяет именно dependency invalidation.
        current["functions"][0]["nodes"][2]["pinValues"]["return_true_result"] =
            Value::String("13".to_string());

        let plan = analyze_incremental_changes(&json(&previous), &json(&current))
            .expect("Изменённая функция должна дать incremental plan");

        assert!(plan.recompiled_graphs.contains(&"function:fn_calculate_score".to_string()));
        assert!(plan.recompiled_graphs.contains(&"eventGraph".to_string()));
        assert!(plan.dependency_invalidated_graphs.contains(&"eventGraph".to_string()));
        assert!(plan.reused_graphs.is_empty());
    }

    #[test]
    fn global_change_forces_full_rebuild() {
        let previous = project();
        let mut current = project();
        // Меняем значение по умолчанию, не нарушая ссылки на идентификатор переменной.
        current["globals"][0]["defaultValue"] = Value::String("6".to_string());

        let plan = analyze_incremental_changes(&json(&previous), &json(&current))
            .expect("Изменение global должно дать безопасный full rebuild");
        assert!(plan.full_rebuild_reason.as_deref().is_some_and(|reason| reason.contains("глобаль")));
        assert_eq!(plan.recompiled_graphs.len(), 2);
        assert!(plan.reused_graphs.is_empty());
    }

    #[test]
    fn visual_layout_changes_do_not_invalidate_compilation_units() {
        let previous = project();
        let mut current = project();
        current["functions"][0]["nodes"][0]["x"] = serde_json::json!(777.0);
        current["functions"][0]["nodes"][0]["y"] = serde_json::json!(222.0);

        let plan = analyze_incremental_changes(&json(&previous), &json(&current))
            .expect("Изменение координат не должно влиять на compilation fingerprint");

        assert!(plan.recompiled_graphs.is_empty());
        assert_eq!(plan.reused_graphs.len(), 2);
    }

    #[test]
    fn semantic_function_change_invalidates_callers_but_not_unrelated_graphs() {
        let previous = project();
        let mut current = project();
        current["functions"][0]["nodes"][2]["pinValues"]["return_true_result"] =
            Value::String("11".to_string());

        let plan = analyze_incremental_changes(&json(&previous), &json(&current))
            .expect("Изменение значения Return должно инвалидировать вызывающие графы");

        assert!(plan.recompiled_graphs.contains(&"function:fn_calculate_score".to_string()));
        assert!(plan.dependency_invalidated_graphs.contains(&"eventGraph".to_string()));
    }

    #[test]
    fn compilation_fingerprint_ignores_layout_and_presentation_changes() {
        let mut current = project();
        current["functions"][0]["nodes"][0]["x"] = serde_json::json!(900.0);
        current["functions"][0]["nodes"][1]["title"] = Value::String("Custom UI label".to_string());
        current["eventGraph"]["nodes"][0]["y"] = serde_json::json!(450.0);

        assert_eq!(
            super::compilation_fingerprint(FIXTURE).expect("Исходный fingerprint должен строиться"),
            super::compilation_fingerprint(&json(&current))
                .expect("Fingerprint проекта после UI-изменений должен строиться"),
            "Presentation-only изменения не должны инвалидировать backend cache"
        );
    }

    #[test]
    fn compilation_fingerprint_keeps_native_call_symbols_semantic() {
        let mut current = project();
        current["eventGraph"]["nodes"][3]["title"] =
            Value::String("SetPlayerScoreEx".to_string());

        assert_ne!(
            super::compilation_fingerprint(FIXTURE).expect("Исходный fingerprint должен строиться"),
            super::compilation_fingerprint(&json(&current))
                .expect("Fingerprint с новым Native symbol должен строиться"),
            "Изменение NativeCall symbol обязано инвалидировать compiler cache"
        );
    }

    #[test]
    fn compilation_fingerprint_changes_with_pawn_semantics() {
        let mut current = project();
        current["functions"][0]["nodes"][2]["pinValues"]["return_true_result"] =
            Value::String("99".to_string());

        assert_ne!(
            super::compilation_fingerprint(FIXTURE).expect("Исходный fingerprint должен строиться"),
            super::compilation_fingerprint(&json(&current))
                .expect("Новый fingerprint должен строиться"),
            "Изменение Pawn semantics должно инвалидировать backend cache"
        );
    }


    #[test]
    fn compilation_unit_fingerprints_cover_units_and_are_deterministic() {
        let first = super::compilation_unit_fingerprints(FIXTURE).expect("Fingerprints");
        assert!(first.contains_key("project:shared"));
        assert!(first.contains_key("eventGraph"));
        assert!(first.contains_key("function:fn_calculate_score"));
        assert!(first.contains_key("project:entry-point"));
        assert_eq!(first, super::compilation_unit_fingerprints(FIXTURE).expect("Repeat"));
    }

    #[test]
    fn compilation_unit_fingerprints_invalidate_changed_graph_and_callers() {
        let mut current = project();
        current["functions"][0]["nodes"][2]["pinValues"]["return_true_result"] =
            Value::String("101".to_string());
        let before = super::compilation_unit_fingerprints(FIXTURE).expect("Before");
        let after = super::compilation_unit_fingerprints(&json(&current)).expect("After");
        assert_ne!(before["function:fn_calculate_score"], after["function:fn_calculate_score"]);
        assert_ne!(before["eventGraph"], after["eventGraph"]);
        assert_eq!(before["project:shared"], after["project:shared"]);
        assert_eq!(before["project:entry-point"], after["project:entry-point"]);
    }

    #[test]
    fn compilation_unit_fingerprints_ignore_layout_changes() {
        let mut current = project();
        current["functions"][0]["nodes"][0]["x"] = serde_json::json!(1234.0);
        current["functions"][0]["nodes"][0]["y"] = serde_json::json!(567.0);
        assert_eq!(
            super::compilation_unit_fingerprints(FIXTURE).expect("Before"),
            super::compilation_unit_fingerprints(&json(&current)).expect("After")
        );
    }


    #[test]
    fn transitive_unit_dependencies_invalidate_callers_across_a_chain() {
        use std::collections::{BTreeMap, BTreeSet};
        use super::GraphRecord;

        let mut graphs = BTreeMap::new();
        graphs.insert("function:a".to_string(), GraphRecord {
            fingerprint: "a".to_string(),
            dependencies: BTreeSet::from(["function:b".to_string()]),
        });
        graphs.insert("function:b".to_string(), GraphRecord {
            fingerprint: "b".to_string(),
            dependencies: BTreeSet::from(["function:c".to_string()]),
        });
        graphs.insert("function:c".to_string(), GraphRecord {
            fingerprint: "c".to_string(),
            dependencies: BTreeSet::new(),
        });

        let closure = super::transitive_dependency_closure(&graphs, "function:a");
        assert_eq!(
            closure,
            BTreeSet::from(["function:b".to_string(), "function:c".to_string()])
        );
    }

    #[test]
    fn transitive_dependency_closure_terminates_for_mutual_recursion() {
        use std::collections::{BTreeMap, BTreeSet};
        use super::GraphRecord;

        let mut graphs = BTreeMap::new();
        graphs.insert("function:a".to_string(), GraphRecord {
            fingerprint: "a".to_string(),
            dependencies: BTreeSet::from(["function:b".to_string()]),
        });
        graphs.insert("function:b".to_string(), GraphRecord {
            fingerprint: "b".to_string(),
            dependencies: BTreeSet::from(["function:a".to_string()]),
        });

        let closure = super::transitive_dependency_closure(&graphs, "function:a");
        assert_eq!(closure, BTreeSet::from(["function:a".to_string(), "function:b".to_string()]));
    }

    #[test]
    fn unit_rebuild_analysis_reports_reuse_and_fingerprint_changes() {
        use super::{analyze_unit_rebuilds, UnitRebuildReason};
        let mut current = project();
        current["functions"][0]["nodes"][2]["pinValues"]["return_true_result"] =
            Value::String("707".to_string());
        let cached = super::compilation_unit_fingerprints(FIXTURE).expect("Cached fingerprints");
        let decisions = analyze_unit_rebuilds(FIXTURE, &json(&current), &cached)
            .expect("Incremental decisions");
        let by_id = decisions.iter().map(|item| (item.unit_id.as_str(), item))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(by_id["project:shared"].reason, UnitRebuildReason::Reused);
        assert_eq!(by_id["function:fn_calculate_score"].reason, UnitRebuildReason::FingerprintChanged);
        assert_eq!(
            by_id["eventGraph"].reason,
            UnitRebuildReason::DependencyChanged,
            "Неизменённый caller должен явно классифицироваться как dependency invalidation"
        );
        assert_eq!(by_id["project:entry-point"].reason, UnitRebuildReason::Reused);
        let mut missing = cached;
        missing.remove("eventGraph");
        let decisions = analyze_unit_rebuilds(FIXTURE, FIXTURE, &missing).expect("Cache miss");
        assert_eq!(
            decisions.iter().find(|item| item.unit_id == "eventGraph").map(|item| item.reason),
            Some(UnitRebuildReason::CacheMiss)
        );
    }

    #[test]
    fn unit_rebuild_analysis_keeps_shared_contract_changes_as_full_fingerprint_changes() {
        use super::{analyze_unit_rebuilds, UnitRebuildReason};

        let previous = project();
        let mut current = project();
        current["globals"][0]["defaultValue"] = Value::String("812".to_string());

        let cached = super::compilation_unit_fingerprints(FIXTURE)
            .expect("Cached project fingerprints");
        let decisions = analyze_unit_rebuilds(&json(&previous), &json(&current), &cached)
            .expect("Global changes must produce explicit unit decisions");
        let by_id = decisions
            .iter()
            .map(|decision| (decision.unit_id.as_str(), decision))
            .collect::<std::collections::BTreeMap<_, _>>();

        assert_eq!(
            by_id["project:shared"].reason,
            UnitRebuildReason::FingerprintChanged
        );
        assert_eq!(
            by_id["eventGraph"].reason,
            UnitRebuildReason::FingerprintChanged,
            "Изменение shared contract нельзя маскировать как локальную dependency change"
        );
        assert_eq!(
            by_id["project:entry-point"].reason,
            UnitRebuildReason::FingerprintChanged
        );
    }

    #[test]
    fn unit_rebuild_analysis_reports_added_and_removed_graphs() {
        use super::{analyze_unit_rebuilds, UnitRebuildReason};
        let previous = project();
        let mut current = project();
        fn replace_function_reference(value: &mut Value, old_id: &str, new_id: &str) {
            match value {
                Value::String(text) if text == old_id => *text = new_id.to_string(),
                Value::Array(items) => {
                    for item in items {
                        replace_function_reference(item, old_id, new_id);
                    }
                }
                Value::Object(object) => {
                    for item in object.values_mut() {
                        replace_function_reference(item, old_id, new_id);
                    }
                }
                _ => {}
            }
        }
        replace_function_reference(
            &mut current,
            "fn_calculate_score",
            "fn_replacement",
        );
        let decisions = analyze_unit_rebuilds(
            &json(&previous),
            &json(&current),
            &std::collections::BTreeMap::new(),
        ).expect("Graph lifecycle decisions");
        assert_eq!(
            decisions.iter().find(|item| item.unit_id == "function:fn_calculate_score").map(|item| item.reason),
            Some(UnitRebuildReason::GraphRemoved)
        );
        assert_eq!(
            decisions.iter().find(|item| item.unit_id == "function:fn_replacement").map(|item| item.reason),
            Some(UnitRebuildReason::GraphAdded)
        );
    }

    #[test]
    fn invalid_project_is_never_fingerprinted() {
        let error = analyze_incremental_changes(FIXTURE, "{ invalid json }")
            .expect_err("Невалидный проект нельзя включать в incremental cache");
        assert!(!error.is_empty());
    }
}
