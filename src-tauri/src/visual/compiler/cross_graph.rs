//! Межграфовый анализ и оптимизация Visual IR.
//!
//! Этот проход связывает Function Graphs в единый call graph, обнаруживает
//! рекурсивные компоненты, вычисляет достижимость от Event Graphs и
//! распространяет side-effect summaries по цепочкам вызовов.
//! Недостижимые функции безопасно удаляются до Pawn Backend generation.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::ir::{IrGraphKind, IrOpcode, VisualIr};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphCallEdge {
    pub caller_function_id: Option<String>,
    pub callee: String,
    pub source_graph_id: String,
    pub source_node_id: String,
    pub resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphComponent {
    pub function_ids: Vec<String>,
    pub recursive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphFunctionDecision {
    pub function_id: String,
    pub action: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphOptimizationReport {
    pub functions_analyzed: usize,
    pub call_edges: usize,
    pub reachable_functions: usize,
    pub eliminated_functions: usize,
    pub recursive_components: usize,
    pub side_effecting_functions: usize,
    #[serde(default)]
    pub side_effecting_function_ids: Vec<String>,
    #[serde(default)]
    pub edges: Vec<CrossGraphCallEdge>,
    #[serde(default)]
    pub components: Vec<CrossGraphComponent>,
    #[serde(default)]
    pub decisions: Vec<CrossGraphFunctionDecision>,
}

#[derive(Debug, Clone)]
struct ResolvedCall {
    caller: Option<String>,
    callee: Option<String>,
    display_callee: String,
    graph_id: String,
    node_id: String,
}

fn resolve_function_id(
    requested_id: Option<&str>,
    symbol: &str,
    functions: &BTreeMap<String, String>,
    names: &BTreeMap<String, Option<String>>,
) -> Option<String> {
    requested_id
        .and_then(|id| functions.contains_key(id).then(|| id.to_string()))
        .or_else(|| names.get(symbol).cloned().flatten())
}

fn collect_calls(ir: &VisualIr) -> Vec<ResolvedCall> {
    let functions = ir
        .functions
        .iter()
        .map(|function| (function.id.clone(), function.name.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut names = BTreeMap::<String, Option<String>>::new();
    for (id, name) in &functions {
        names.entry(name.clone()).and_modify(|value| *value = None).or_insert_with(|| Some(id.clone()));
    }

    let mut calls = Vec::new();
    for graph in &ir.graphs {
        let caller = match &graph.kind {
            IrGraphKind::Event => None,
            IrGraphKind::Function { function_id } => Some(function_id.clone()),
        };

        for operation in &graph.operations {
            let IrOpcode::FunctionCall { function_id, symbol } = &operation.opcode else {
                continue;
            };
            let resolved = resolve_function_id(
                function_id.as_deref(),
                symbol,
                &functions,
                &names,
            );
            calls.push(ResolvedCall {
                caller: caller.clone(),
                display_callee: resolved.clone().unwrap_or_else(|| symbol.clone()),
                callee: resolved,
                graph_id: graph.id.clone(),
                node_id: operation.source_node_id.clone(),
            });
        }
    }

    calls.sort_by(|left, right| {
        left.graph_id
            .cmp(&right.graph_id)
            .then_with(|| left.node_id.cmp(&right.node_id))
            .then_with(|| left.display_callee.cmp(&right.display_callee))
    });
    calls
}

fn strongly_connected_components(
    adjacency: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<CrossGraphComponent> {
    // Kosaraju выполняется итеративно: глубина пользовательского call graph
    // не расходует стек Rust и порядок обхода остаётся детерминированным.
    let mut visited = BTreeSet::new();
    let mut finish_order = Vec::with_capacity(adjacency.len());

    for root in adjacency.keys() {
        if visited.contains(root) {
            continue;
        }
        let mut stack = vec![(root.clone(), false)];
        while let Some((node, expanded)) = stack.pop() {
            if expanded {
                finish_order.push(node);
                continue;
            }
            if !visited.insert(node.clone()) {
                continue;
            }
            stack.push((node.clone(), true));
            if let Some(neighbors) = adjacency.get(&node) {
                for neighbor in neighbors.iter().rev() {
                    if !visited.contains(neighbor) {
                        stack.push((neighbor.clone(), false));
                    }
                }
            }
        }
    }

    let mut reverse = adjacency
        .keys()
        .map(|key| (key.clone(), BTreeSet::new()))
        .collect::<BTreeMap<_, _>>();
    for (caller, callees) in adjacency {
        for callee in callees {
            if let Some(callers) = reverse.get_mut(callee) {
                callers.insert(caller.clone());
            }
        }
    }

    visited.clear();
    let mut components = Vec::new();
    for root in finish_order.into_iter().rev() {
        if !visited.insert(root.clone()) {
            continue;
        }
        let mut members = Vec::new();
        let mut pending = vec![root.clone()];
        while let Some(node) = pending.pop() {
            members.push(node.clone());
            if let Some(neighbors) = reverse.get(&node) {
                for neighbor in neighbors.iter().rev() {
                    if visited.insert(neighbor.clone()) {
                        pending.push(neighbor.clone());
                    }
                }
            }
        }
        members.sort();
        let recursive = members.len() > 1
            || adjacency
                .get(&members[0])
                .is_some_and(|neighbors| neighbors.contains(&members[0]));
        components.push(CrossGraphComponent {
            function_ids: members,
            recursive,
        });
    }

    components.sort_by(|left, right| left.function_ids.cmp(&right.function_ids));
    components
}

fn collect_reachable_functions(
    calls: &[ResolvedCall],
    function_ids: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut reachable = BTreeSet::new();
    let mut pending = VecDeque::new();

    for call in calls.iter().filter(|call| call.caller.is_none()) {
        if let Some(callee) = &call.callee {
            if reachable.insert(callee.clone()) {
                pending.push_back(callee.clone());
            }
        }
    }

    let mut outgoing = BTreeMap::<String, BTreeSet<String>>::new();
    for call in calls {
        if let (Some(caller), Some(callee)) = (&call.caller, &call.callee) {
            if function_ids.contains(caller) && function_ids.contains(callee) {
                outgoing.entry(caller.clone()).or_default().insert(callee.clone());
            }
        }
    }

    while let Some(caller) = pending.pop_front() {
        if let Some(callees) = outgoing.get(&caller) {
            for callee in callees {
                if reachable.insert(callee.clone()) {
                    pending.push_back(callee.clone());
                }
            }
        }
    }

    reachable
}

fn has_direct_side_effect(opcode: &IrOpcode) -> bool {
    matches!(
        opcode,
        IrOpcode::NativeCall { .. }
            | IrOpcode::ExternalFunctionCall { .. }
            | IrOpcode::Print
            | IrOpcode::SendClientMessage
            | IrOpcode::SetPlayerPosition
            | IrOpcode::SetVariable
            | IrOpcode::Delay
            | IrOpcode::Custom { .. }
    )
}

fn collect_side_effect_summaries(
    ir: &VisualIr,
    calls: &[ResolvedCall],
) -> BTreeSet<String> {
    let mut summaries = ir
        .functions
        .iter()
        .map(|function| (function.id.clone(), false))
        .collect::<BTreeMap<_, _>>();

    for graph in &ir.graphs {
        let IrGraphKind::Function { function_id } = &graph.kind else {
            continue;
        };
        if let Some(summary) = summaries.get_mut(function_id) {
            *summary |= graph
                .operations
                .iter()
                .any(|operation| has_direct_side_effect(&operation.opcode));
        }
    }

    // Неизвестный target трактуется консервативно как effectful external call.
    for call in calls {
        if call.callee.is_none() {
            if let Some(caller) = &call.caller {
                if let Some(summary) = summaries.get_mut(caller) {
                    *summary = true;
                }
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for call in calls {
            let (Some(caller), Some(callee)) = (&call.caller, &call.callee) else {
                continue;
            };
            if summaries.get(callee).copied().unwrap_or(true)
                && summaries.get(caller).is_some_and(|value| !value)
            {
                summaries.insert(caller.clone(), true);
                changed = true;
            }
        }
    }

    summaries
        .into_iter()
        .filter_map(|(id, has_effect)| has_effect.then_some(id))
        .collect()
}

/// Строит interprocedural summaries и удаляет функции, недостижимые от событий.
pub fn run_cross_graph_optimization(ir: &mut VisualIr) -> CrossGraphOptimizationReport {
    let calls = collect_calls(ir);
    let function_ids = ir
        .functions
        .iter()
        .map(|function| function.id.clone())
        .collect::<BTreeSet<_>>();

    let mut adjacency = function_ids
        .iter()
        .map(|id| (id.clone(), BTreeSet::new()))
        .collect::<BTreeMap<_, _>>();
    for call in &calls {
        if let (Some(caller), Some(callee)) = (&call.caller, &call.callee) {
            if function_ids.contains(caller) && function_ids.contains(callee) {
                adjacency.entry(caller.clone()).or_default().insert(callee.clone());
            }
        }
    }

    let components = strongly_connected_components(&adjacency);
    let reachable = collect_reachable_functions(&calls, &function_ids);
    let side_effects = collect_side_effect_summaries(ir, &calls);
    let recursive_components = components.iter().filter(|component| component.recursive).count();

    let edges = calls
        .iter()
        .map(|call| CrossGraphCallEdge {
            caller_function_id: call.caller.clone(),
            callee: call.display_callee.clone(),
            source_graph_id: call.graph_id.clone(),
            source_node_id: call.node_id.clone(),
            resolved: call.callee.is_some(),
        })
        .collect::<Vec<_>>();

    let mut decisions = Vec::new();
    for function in &ir.functions {
        if !reachable.contains(&function.id) {
            decisions.push(CrossGraphFunctionDecision {
                function_id: function.id.clone(),
                action: "function-eliminated".to_string(),
                reason: "Функция не достижима ни из одного Event Graph и не вызывается достижимой функцией.".to_string(),
            });
        }
    }

    let eliminated_functions = ir.functions.len().saturating_sub(reachable.len());
    ir.functions.retain(|function| reachable.contains(&function.id));
    ir.graphs.retain(|graph| match &graph.kind {
        IrGraphKind::Event => true,
        IrGraphKind::Function { function_id } => reachable.contains(function_id),
    });

    CrossGraphOptimizationReport {
        functions_analyzed: function_ids.len(),
        call_edges: edges.len(),
        reachable_functions: reachable.len(),
        eliminated_functions,
        recursive_components,
        side_effecting_functions: side_effects.len(),
        side_effecting_function_ids: side_effects.into_iter().collect(),
        edges,
        components,
        decisions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::compiler::ir::{
        IrDataInput, IrExpressionGraph, IrFunction, IrGraph, IrOperation, IrPin,
        IrVariable, OperationId, IrControlFlowGraph,
    };

    fn function(id: &str, pure: bool) -> IrFunction {
        IrFunction {
            id: id.to_string(),
            name: id.to_string(),
            pure,
            inputs: Vec::new(),
            outputs: Vec::new(),
            local_variables: Vec::<IrVariable>::new(),
        }
    }

    fn operation(graph_id: &str, node_id: &str, opcode: IrOpcode) -> IrOperation {
        IrOperation {
            id: OperationId {
                graph_id: graph_id.to_string(),
                node_id: node_id.to_string(),
                ordinal: 0,
            },
            source_node_id: node_id.to_string(),
            opcode,
            title: node_id.to_string(),
            pins: Vec::<IrPin>::new(),
            data_inputs: Vec::<IrDataInput>::new(),
            pin_values: std::collections::BTreeMap::new(),
            variable_id: None,
            function_id: None,
        }
    }

    fn graph(id: &str, kind: IrGraphKind, operations: Vec<IrOperation>) -> IrGraph {
        IrGraph {
            id: id.to_string(),
            kind,
            operations,
            edges: Vec::new(),
            expressions: IrExpressionGraph::default(),
            control_flow: IrControlFlowGraph::default(),
        }
    }

    fn call(graph_id: &str, node_id: &str, target: &str) -> IrOperation {
        operation(
            graph_id,
            node_id,
            IrOpcode::FunctionCall {
                function_id: Some(target.to_string()),
                symbol: target.to_string(),
            },
        )
    }

    fn project(functions: Vec<IrFunction>, graphs: Vec<IrGraph>) -> VisualIr {
        VisualIr {
            source_version: 1,
            project_id: Some("cross-graph-tests".to_string()),
            project_name: "CrossGraphTests".to_string(),
            globals: Vec::new(),
            functions,
            graphs,
        }
    }

    #[test]
    fn removes_only_functions_unreachable_from_event_graphs() {
        let mut ir = project(
            vec![function("a", true), function("b", true), function("unused", true)],
            vec![
                graph("eventGraph", IrGraphKind::Event, vec![call("eventGraph", "event_call_a", "a")]),
                graph("function:a", IrGraphKind::Function { function_id: "a".to_string() }, vec![call("function:a", "call_b", "b")]),
                graph("function:b", IrGraphKind::Function { function_id: "b".to_string() }, Vec::new()),
                graph("function:unused", IrGraphKind::Function { function_id: "unused".to_string() }, Vec::new()),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.functions_analyzed, 3);
        assert_eq!(report.call_edges, 2);
        assert_eq!(report.reachable_functions, 2);
        assert_eq!(report.eliminated_functions, 1);
        assert_eq!(
            ir.functions.iter().map(|function| function.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        assert!(!ir.graphs.iter().any(|graph| graph.id == "function:unused"));
    }

    #[test]
    fn detects_recursive_components_without_losing_reachable_functions() {
        let mut ir = project(
            vec![function("a", true), function("b", true)],
            vec![
                graph("eventGraph", IrGraphKind::Event, vec![call("eventGraph", "event_call_a", "a")]),
                graph("function:a", IrGraphKind::Function { function_id: "a".to_string() }, vec![call("function:a", "call_b", "b")]),
                graph("function:b", IrGraphKind::Function { function_id: "b".to_string() }, vec![call("function:b", "call_a", "a")]),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.recursive_components, 1);
        assert_eq!(report.reachable_functions, 2);
        assert_eq!(report.eliminated_functions, 0);
        assert!(report.components.iter().any(|component| {
            component.recursive && component.function_ids == vec!["a".to_string(), "b".to_string()]
        }));
    }

    #[test]
    fn propagates_side_effects_through_transitive_calls() {
        let mut ir = project(
            vec![function("caller", true), function("worker", true)],
            vec![
                graph("eventGraph", IrGraphKind::Event, vec![call("eventGraph", "event_call", "caller")]),
                graph("function:caller", IrGraphKind::Function { function_id: "caller".to_string() }, vec![call("function:caller", "call_worker", "worker")]),
                graph("function:worker", IrGraphKind::Function { function_id: "worker".to_string() }, vec![operation("function:worker", "print", IrOpcode::Print)]),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.side_effecting_functions, 2);
    }

    #[test]
    fn keeps_unknown_external_calls_conservatively_side_effecting() {
        let mut ir = project(
            vec![function("caller", true)],
            vec![
                graph("eventGraph", IrGraphKind::Event, vec![call("eventGraph", "event_call", "caller")]),
                graph("function:caller", IrGraphKind::Function { function_id: "caller".to_string() }, vec![
                    operation("function:caller", "external", IrOpcode::FunctionCall {
                        function_id: None,
                        symbol: "ExternalPawnFunction".to_string(),
                    }),
                ]),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.side_effecting_functions, 1);
        assert_eq!(report.reachable_functions, 1);
        let external_edge = report
            .edges
            .iter()
            .find(|edge| edge.source_node_id == "external")
            .expect("External call должен присутствовать в call graph");
        assert!(!external_edge.resolved);
    }
}
