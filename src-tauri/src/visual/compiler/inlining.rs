//! Анализ и безопасное применение встраивания пользовательских функций.
//!
//! Каждый call site сначала проходит отдельное доказательство безопасности,
//! затем атомарно изменяет caller IR и SourceMap под общими лимитами проекта.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::cross_graph::CrossGraphOptimizationReport;
use super::ir::{
    IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource, IrEdge,
    IrEdgeKind, IrExpression, IrExpressionKind, IrExpressionOperand, IrFunction,
    IrGraph, IrGraphKind, IrOpcode, IrOperation, IrPinDirection,
    IrTerminator, IrType, IrValueId, OperationId, VisualIr,
};
use super::source_map::SourceMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionInliningConfig {
    /// Максимальное число операций/выражений при анализе и подготовке plan.
    pub max_work_items: usize,
    /// Максимальное число bottom-up раундов для вложенных Pure Function calls.
    pub max_inlining_rounds: usize,
    /// Максимальный размер исходного Function Graph.
    pub max_inline_operations: usize,
    /// Максимум call sites одной функции.
    pub max_call_sites_per_function: usize,
    /// Общий максимум встроенных вызовов на один проект.
    pub max_total_inlined_calls: usize,
    /// Общий максимум добавленных Data Operations на один проект.
    pub max_total_inlined_operations: usize,
    /// Общий максимум добавленных Expression Values на один проект.
    pub max_total_inlined_expressions: usize,
    /// Общий максимум добавленных Data Edges на один проект.
    pub max_total_inlined_data_edges: usize,
    /// Общий максимум Exec Edges, добавленных при встраивании CFG.
    pub max_total_inlined_execution_edges: usize,
}

impl Default for FunctionInliningConfig {
    fn default() -> Self {
        Self {
            max_work_items: 500_000,
            max_inlining_rounds: 64,
            max_inline_operations: 64,
            max_call_sites_per_function: 256,
            max_total_inlined_calls: 512,
            max_total_inlined_operations: 2_048,
            max_total_inlined_expressions: 8_192,
            max_total_inlined_data_edges: 16_384,
            max_total_inlined_execution_edges: 16_384,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningIdMapping {
    pub source_id: String,
    pub cloned_id: String,
}

/// Детерминированная карта идентификаторов для будущего CFG/Expression cloning.
///
/// Source IDs остаются исходным source ownership для SourceMap; cloned IDs
/// живут в вызывающем графе и не конфликтуют с уже существующими узлами.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningSitePlan {
    pub call_graph_id: String,
    pub call_node_id: String,
    pub clone_graph_id: String,
    pub clone_namespace: String,
    pub operation_mappings: Vec<FunctionInliningIdMapping>,
    pub block_mappings: Vec<FunctionInliningIdMapping>,
    pub value_mappings: Vec<FunctionInliningIdMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningCandidate {
    pub function_id: String,
    pub graph_id: String,
    pub call_sites: usize,
    pub operation_count: usize,
    pub expression_count: usize,
    pub eligible: bool,
    pub reason: String,
    #[serde(default)]
    pub planned_sites: Vec<FunctionInliningSitePlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningApplyFailure {
    pub function_id: String,
    pub call_graph_id: String,
    pub call_node_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningBudgetSkip {
    pub function_id: String,
    pub call_graph_id: String,
    pub call_node_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningReport {
    pub functions_analyzed: usize,
    pub candidates: usize,
    pub eligible_candidates: usize,
    pub rejected_candidates: usize,
    pub call_sites_analyzed: usize,
    pub work_items: usize,
    pub budget_exhausted: bool,
    /// Количество bottom-up analysis/apply rounds.
    #[serde(default)]
    pub inlining_rounds: usize,
    /// Максимальное разрешённое число bottom-up rounds.
    #[serde(default)]
    pub max_inlining_rounds: usize,
    /// Число call sites, встроенных внутри Function Graph других функций.
    #[serde(default)]
    pub nested_call_sites_inlined: usize,
    /// Лимит раундов достигнут до завершения всех обнаруженных nested calls.
    #[serde(default)]
    pub round_budget_exhausted: bool,
    /// Настроенные project-wide growth budgets.
    #[serde(default)]
    pub max_total_inlined_calls: usize,
    #[serde(default)]
    pub max_total_inlined_operations: usize,
    #[serde(default)]
    pub max_total_inlined_expressions: usize,
    #[serde(default)]
    pub max_total_inlined_data_edges: usize,
    #[serde(default)]
    pub max_total_inlined_execution_edges: usize,
    /// Хотя бы один call site пропущен из-за общего лимита роста IR.
    #[serde(default)]
    pub growth_budget_exhausted: bool,
    /// Call sites, оставленные обычными FunctionCall из-за global growth budget.
    #[serde(default)]
    pub budget_skipped_calls: usize,
    #[serde(default)]
    pub budget_skip_details: Vec<FunctionInliningBudgetSkip>,
    /// Результат повторного Function DCE после успешного inlining.
    #[serde(default)]
    pub post_inline_functions_before: usize,
    #[serde(default)]
    pub post_inline_functions_retained: usize,
    #[serde(default)]
    pub post_inline_functions_eliminated: usize,
    #[serde(default)]
    pub post_inline_dce_work_items: usize,
    #[serde(default)]
    pub post_inline_dce_budget_exhausted: bool,
    #[serde(default)]
    pub post_inline_dce_conservative_fallback: bool,
    /// Количество реально удалённых FunctionCall nodes.
    #[serde(default)]
    pub inlined_calls: usize,
    /// Количество добавленных в caller graph pure Data Operations.
    #[serde(default)]
    pub inlined_operations: usize,
    /// Количество перенесённых Expression Values.
    #[serde(default)]
    pub inlined_expressions: usize,
    /// Количество перенесённых Data Edges.
    #[serde(default)]
    pub inlined_data_edges: usize,
    /// Количество перенесённых Execution Edges из клонированных Branch Nodes.
    #[serde(default)]
    pub inlined_execution_edges: usize,
    /// Количество перенаправленных входящих Exec predecessors.
    #[serde(default)]
    pub rewired_exec_predecessors: usize,
    /// Количество переподключённых Data consumers.
    #[serde(default)]
    pub rewired_data_consumers: usize,
    /// Call sites, которые были безопасно оставлены обычными вызовами.
    #[serde(default)]
    pub apply_failures: usize,
    #[serde(default)]
    pub apply_failure_details: Vec<FunctionInliningApplyFailure>,
    pub candidates_detail: Vec<FunctionInliningCandidate>,
}

fn is_scalar(data_type: IrType) -> bool {
    matches!(data_type, IrType::Boolean | IrType::Integer | IrType::Float)
}

fn is_inline_opcode(opcode: &IrOpcode) -> bool {
    matches!(
        opcode,
        IrOpcode::Entry
            | IrOpcode::Return
            | IrOpcode::Branch
            | IrOpcode::Sequence
            | IrOpcode::Arithmetic(_)
            | IrOpcode::Compare(_)
            | IrOpcode::Logic(_)
            | IrOpcode::ToFloat
            | IrOpcode::ToInteger
    )
}

/// Проверяет безопасные Sequence-переходы по реальным Exec Pins и Edges.
fn sequence_successors(
    graph_id: &str,
    operation: &IrOperation,
    targets: &[IrBlockTarget],
    outgoing_edges: &[&IrEdge],
) -> Result<Vec<IrBlockId>, &'static str> {
    let exec_inputs = operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
    }).count();
    let exec_outputs = operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
    }).count();

    if exec_inputs != 1 || exec_outputs < 2 {
        return Err("Sequence должен иметь один Exec Input и минимум два Exec Output");
    }
    if targets.len() < 2 || targets.len() != outgoing_edges.len() || targets.len() > exec_outputs {
        return Err("Sequence должен сохранять минимум два подключённых Exec Output");
    }

    let mut previous_pin_index = None;
    let mut target_pin_ids = BTreeSet::new();
    let mut successors = Vec::with_capacity(targets.len());

    for target in targets {
        if target.block_id.graph_id != graph_id {
            return Err("Sequence target принадлежит другому Graph ID");
        }
        if !target_pin_ids.insert(target.source_pin_id.as_str()) {
            return Err("Sequence повторно использует Exec Output");
        }

        let Some(pin_index) = operation.pins.iter().position(|pin| {
            pin.id == target.source_pin_id
                && pin.direction == IrPinDirection::Output
                && pin.data_type == IrType::Execution
        }) else {
            return Err("Sequence target ссылается на отсутствующий Exec Output");
        };

        if let Some(previous) = previous_pin_index {
            if pin_index <= previous {
                return Err("Sequence targets должны следовать порядку Exec Outputs");
            }
        }
        previous_pin_index = Some(pin_index);

        let matching_edges = outgoing_edges.iter().filter(|edge| {
            edge.from_pin == target.source_pin_id
                && edge.to_node == target.block_id.node_id
        }).count();
        if matching_edges != 1 {
            return Err("Sequence target должен точно соответствовать одному Exec Edge");
        }

        successors.push(target.block_id.clone());
    }

    Ok(successors)
}

fn has_inlineable_cfg(graph: &IrGraph, budget: &mut usize) -> Result<(), &'static str> {
    if graph.control_flow.entry_blocks.len() != 1 {
        return Err("CFG должен иметь ровно одну точку входа");
    }

    let blocks = graph.control_flow.blocks.iter()
        .map(|block| (block.id.clone(), block))
        .collect::<BTreeMap<_, _>>();
    if blocks.len() != graph.control_flow.blocks.len()
        || blocks.len() != graph.operations.len()
    {
        return Err("CFG содержит повторяющиеся или отсутствующие blocks");
    }

    let operations = graph.operations.iter()
        .map(|operation| (operation.source_node_id.as_str(), operation))
        .collect::<BTreeMap<_, _>>();
    if operations.len() != graph.operations.len() {
        return Err("Function Graph содержит повторяющиеся source node IDs");
    }

    for block in blocks.values() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан бюджет анализа CFG"); }
        let Some(operation) = operations.get(block.id.node_id.as_str()) else {
            return Err("CFG ссылается на отсутствующую Operation");
        };
        if block.id.graph_id != graph.id
            || block.operation_id != operation.id
            || operation.id.graph_id != graph.id
        {
            return Err("CFG block не соответствует Operation ID");
        }
    }

    let entries = graph.operations.iter()
        .filter(|operation| matches!(&operation.opcode, IrOpcode::Entry))
        .collect::<Vec<_>>();
    let returns = graph.operations.iter()
        .filter(|operation| matches!(&operation.opcode, IrOpcode::Return))
        .collect::<Vec<_>>();
    if entries.len() != 1 || returns.len() != 1 {
        return Err("Pure Function должна иметь ровно один Entry и один Return");
    }

    let entry_id = &graph.control_flow.entry_blocks[0];
    if entry_id.graph_id != graph.id || entry_id.node_id != entries[0].source_node_id {
        return Err("CFG Entry не соответствует Entry operation");
    }
    let return_id = IrBlockId {
        graph_id: graph.id.clone(),
        node_id: returns[0].source_node_id.clone(),
    };
    if !blocks.contains_key(&return_id) {
        return Err("Return block отсутствует");
    }
    if !matches!(
        &blocks.get(&return_id).ok_or("Return block отсутствует")?.terminator,
        IrTerminator::Return
    ) {
        return Err("Return operation должен иметь Return terminator");
    }

    let mut execution_nodes = BTreeSet::<IrBlockId>::new();
    let mut successors = BTreeMap::<IrBlockId, Vec<IrBlockId>>::new();

    for operation in &graph.operations {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан бюджет анализа CFG"); }

        let block_id = IrBlockId {
            graph_id: graph.id.clone(),
            node_id: operation.source_node_id.clone(),
        };
        let block = blocks.get(&block_id)
            .ok_or("Operation не имеет Basic Block")?;
        let outgoing = graph.edges.iter()
            .filter(|edge| {
                edge.kind == IrEdgeKind::Execution
                    && edge.from_node == operation.source_node_id
            })
            .collect::<Vec<_>>();

        let block_successors = match (&operation.opcode, &block.terminator) {
            (IrOpcode::Entry, IrTerminator::Jump { target }) => {
                let exec_outputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                }).count();
                if exec_outputs != 1 || outgoing.len() != 1 {
                    return Err("Entry должен иметь один Exec Output и один Exec Edge");
                }
                vec![target.block_id.clone()]
            }
            (
                IrOpcode::Branch,
                IrTerminator::Branch {
                    condition,
                    then_target: Some(then_target),
                    else_target: Some(else_target),
                },
            ) => {
                let exec_inputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
                }).count();
                let exec_outputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                }).count();
                if exec_inputs != 1 || exec_outputs != 2 || outgoing.len() != 2 {
                    return Err("Branch должен иметь один Exec Input и два Exec Outputs");
                }

                let condition_type = match condition {
                    IrExpressionOperand::Literal { data_type, .. }
                    | IrExpressionOperand::Unbound { data_type } => *data_type,
                    IrExpressionOperand::Value(value_id) => graph.expressions.expressions.iter()
                        .find(|expression| expression.id == *value_id)
                        .map(|expression| expression.data_type)
                        .ok_or("Branch Condition ссылается на отсутствующий Expression")?,
                };
                if condition_type != IrType::Boolean {
                    return Err("Branch Condition должен иметь Boolean-тип");
                }
                if then_target.source_pin_id == else_target.source_pin_id {
                    return Err("Branch должен использовать два разных Exec Output Pins");
                }

                vec![
                    then_target.block_id.clone(),
                    else_target.block_id.clone(),
                ]
            }
            (
                IrOpcode::Sequence,
                IrTerminator::Sequence { targets },
            ) => sequence_successors(&graph.id, operation, targets, &outgoing)?,
            (IrOpcode::Return, IrTerminator::Return) => {
                if !outgoing.is_empty()
                    || operation.pins.iter().any(|pin| {
                        pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                    })
                {
                    return Err("Return не должен иметь Exec Outputs");
                }
                Vec::new()
            }
            (_, IrTerminator::Exit) => {
                if !outgoing.is_empty()
                    || operation.pins.iter().any(|pin| pin.data_type == IrType::Execution)
                {
                    return Err("Pure Data Node не должен иметь Exec Pins или Exec Edges");
                }
                Vec::new()
            }
            (IrOpcode::Branch, _) => {
                return Err("Branch должен иметь оба target: true и false");
            }
            (IrOpcode::Sequence, _) | (_, IrTerminator::Sequence { .. }) => {
                return Err("Sequence Opcode и Terminator должны использоваться совместно");
            }
            (_, IrTerminator::Dispatch { .. }) => {
                return Err("Dispatch CFG пока не поддерживается Safe Function Inlining");
            }
            _ => {
                return Err("CFG содержит неподдерживаемый execution opcode или terminator");
            }
        };

        if matches!(
            &operation.opcode,
            IrOpcode::Entry | IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
        ) {
            execution_nodes.insert(block_id.clone());
            successors.insert(block_id, block_successors);
        }
    }

    if !execution_nodes.contains(entry_id) || !execution_nodes.contains(&return_id) {
        return Err("Execution CFG не содержит Entry или Return");
    }

    // Проверяем точное соответствие target node + source Exec pin реальному Edge.
    for (source_block, targets) in &successors {
        *budget = budget.saturating_sub(targets.len().max(1));
        if *budget == 0 { return Err("исчерпан бюджет анализа CFG"); }
        let source_operation = operations.get(source_block.node_id.as_str())
            .ok_or("Execution block ссылается на отсутствующую Operation")?;
        let source_edges = graph.edges.iter().filter(|edge| {
            edge.kind == IrEdgeKind::Execution
                && edge.from_node == source_operation.source_node_id
        }).collect::<Vec<_>>();
        let source_block_ir = blocks.get(source_block)
            .ok_or("Execution source block отсутствует")?;
        let target_pairs = match &source_block_ir.terminator {
            IrTerminator::Jump { target } => vec![target],
            IrTerminator::Branch { then_target, else_target, .. } => {
                vec![
                    then_target.as_ref().ok_or("Branch не содержит true target")?,
                    else_target.as_ref().ok_or("Branch не содержит false target")?,
                ]
            }
            IrTerminator::Sequence { targets } => targets.iter().collect(),
            _ => Vec::new(),
        };
        if source_edges.len() != targets.len() || target_pairs.len() != targets.len() {
            return Err("CFG targets не соответствуют количеству Exec Edges");
        }

        for (target, target_pair) in targets.iter().zip(target_pairs.iter()) {
            if target != &target_pair.block_id
                || target.graph_id != graph.id
                || !execution_nodes.contains(target)
            {
                return Err("Execution target должен вести на Branch, Sequence или Return того же графа");
            }
            let target_block = blocks.get(target)
                .ok_or("Execution target отсутствует в CFG")?;
            let target_operation = operations.get(target.node_id.as_str())
                .ok_or("Execution target operation отсутствует")?;
            let has_matching_edge = source_edges.iter().any(|edge| {
                edge.from_pin == target_pair.source_pin_id
                    && edge.to_node == target.node_id
            });
            if !has_matching_edge || target_block.id.node_id != target_operation.source_node_id {
                return Err("CFG target не соответствует Execution Edge");
            }
        }
    }

    // Все Branch/Sequence Nodes и Return должны быть достижимы из единственного Entry.
    let mut reachable = BTreeSet::<IrBlockId>::new();
    let mut pending = vec![entry_id.clone()];
    while let Some(block_id) = pending.pop() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан бюджет анализа CFG"); }
        if !reachable.insert(block_id.clone()) {
            continue;
        }
        if let Some(targets) = successors.get(&block_id) {
            pending.extend(targets.iter().cloned());
        }
    }
    if reachable != execution_nodes {
        return Err("Execution CFG содержит недостижимый Branch или Return");
    }

    // В первой версии branching inlining поддерживается только для DAG CFG.
    // Это гарантирует завершение каждого поддерживаемого execution path.
    let mut indegree = execution_nodes.iter()
        .cloned()
        .map(|block| (block, 0usize))
        .collect::<BTreeMap<_, _>>();
    for targets in successors.values() {
        for target in targets {
            let degree = indegree.get_mut(target)
                .ok_or("CFG target отсутствует в indegree map")?;
            *degree = degree.saturating_add(1);
        }
    }
    let mut ready = indegree.iter()
        .filter_map(|(block, degree)| (*degree == 0).then_some(block.clone()))
        .collect::<Vec<_>>();
    let mut visited_count = 0usize;
    while let Some(block) = ready.pop() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан бюджет анализа CFG"); }
        visited_count = visited_count.saturating_add(1);
        if let Some(targets) = successors.get(&block) {
            for target in targets {
                let degree = indegree.get_mut(target)
                    .ok_or("CFG target отсутствует в indegree map")?;
                *degree = degree.saturating_sub(1);
                if *degree == 0 {
                    ready.push(target.clone());
                }
            }
        }
    }
    if visited_count != execution_nodes.len() {
        return Err("циклический Exec CFG пока не поддерживается Safe Function Inlining");
    }

    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct InlineCallSite {
    graph_id: String,
    node_id: String,
}

/// Собирает call sites одним проходом по IR.
///
/// Один визуальный узел может присутствовать в Operations и Expression IR
/// одновременно. Пара graph_id + node_id является единственным call site,
/// поэтому оба представления не должны увеличивать счётчик дважды.
fn collect_call_sites(
    ir: &VisualIr,
    budget: &mut usize,
) -> Result<BTreeMap<String, Vec<InlineCallSite>>, ()> {
    let functions = ir.functions.iter()
        .map(|function| (function.id.as_str(), function.id.as_str()))
        .collect::<BTreeMap<_, _>>();
    let mut names = BTreeMap::<&str, Option<&str>>::new();
    for function in &ir.functions {
        names.entry(function.name.as_str())
            .and_modify(|id| *id = None)
            .or_insert(Some(function.id.as_str()));
    }

    let mut sites = BTreeMap::<String, BTreeSet<InlineCallSite>>::new();
    for graph in &ir.graphs {
        for operation in &graph.operations {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrOpcode::FunctionCall { function_id, symbol } = &operation.opcode {
                let resolved = function_id.as_deref()
                    .filter(|id| functions.contains_key(id))
                    .or_else(|| names.get(symbol.as_str()).copied().flatten());
                if let Some(callee_id) = resolved {
                    sites.entry(callee_id.to_string()).or_default().insert(InlineCallSite {
                        graph_id: graph.id.clone(),
                        node_id: operation.source_node_id.clone(),
                    });
                }
            }
        }

        for expression in &graph.expressions.expressions {
            *budget = budget.saturating_sub(1);
            if *budget == 0 { return Err(()); }
            if let IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id, symbol },
                ..
            } = &expression.kind {
                let resolved = function_id.as_deref()
                    .filter(|id| functions.contains_key(id))
                    .or_else(|| names.get(symbol.as_str()).copied().flatten());
                if let Some(callee_id) = resolved {
                    sites.entry(callee_id.to_string()).or_default().insert(InlineCallSite {
                        graph_id: graph.id.clone(),
                        node_id: expression.id.node_id.clone(),
                    });
                }
            }
        }
    }

    Ok(sites.into_iter()
        .map(|(function_id, call_sites)| (function_id, call_sites.into_iter().collect()))
        .collect())
}

/// Создаёт уникальное пространство ID для клонирования одной функции в call site.
///
/// Все новые имена детерминированы и резервируются в caller graph, поэтому
/// несколько встраиваний одной функции не конфликтуют между собой.
fn build_site_plan(
    callee_graph: &IrGraph,
    caller_graph_id: &str,
    call_site: &InlineCallSite,
    reserved_node_ids: &mut BTreeSet<String>,
    budget: &mut usize,
) -> Result<FunctionInliningSitePlan, ()> {
    let mut namespace_index = 0usize;
    let namespace = loop {
        let candidate = format!(
            "__se_inline_{}_{}_{}",
            encode_id_component(&callee_graph.id),
            encode_id_component(&call_site.node_id),
            namespace_index,
        );
        let collides = callee_graph.operations.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_op_{index}"))
        }) || callee_graph.control_flow.blocks.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_block_{index}"))
        }) || callee_graph.expressions.expressions.iter().enumerate().any(|(index, _)| {
            reserved_node_ids.contains(&format!("{candidate}_value_{index}"))
        });

        if !collides { break candidate; }
        namespace_index = namespace_index.saturating_add(1);
        if namespace_index == usize::MAX { return Err(()); }
    };

    let mut operation_mappings = Vec::with_capacity(callee_graph.operations.len());
    for (index, operation) in callee_graph.operations.iter().enumerate() {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let cloned_node_id = format!("{namespace}_op_{index}");
        reserved_node_ids.insert(cloned_node_id.clone());
        operation_mappings.push(FunctionInliningIdMapping {
            source_id: format!(
                "{}::{}#{}",
                operation.id.graph_id, operation.id.node_id, operation.id.ordinal
            ),
            cloned_id: format!("{caller_graph_id}::{cloned_node_id}#{}", operation.id.ordinal),
        });
    }

    let operation_node_ids = callee_graph.operations.iter()
        .enumerate()
        .map(|(index, operation)| (
            operation.source_node_id.as_str(),
            format!("{namespace}_op_{index}"),
        ))
        .collect::<BTreeMap<_, _>>();

    let mut block_mappings = Vec::with_capacity(callee_graph.control_flow.blocks.len());
    for block in &callee_graph.control_flow.blocks {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let operation = callee_graph.operations.iter()
            .find(|operation| operation.id == block.operation_id)
            .ok_or(())?;
        let cloned_node_id = operation_node_ids.get(operation.source_node_id.as_str())
            .ok_or(())?;
        // В IR BasicBlock::node_id обязан совпадать с Operation::source_node_id.
        // Клон использует единый ID и для CFG block, и для owning operation.
        block_mappings.push(FunctionInliningIdMapping {
            source_id: format!("{}::{}", block.id.graph_id, block.id.node_id),
            cloned_id: format!("{caller_graph_id}::{cloned_node_id}"),
        });
    }
    let mut value_mappings = Vec::with_capacity(callee_graph.expressions.expressions.len());
    for expression in &callee_graph.expressions.expressions {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err(()); }
        let cloned_node_id = operation_node_ids.get(expression.id.node_id.as_str())
            .ok_or(())?;
        value_mappings.push(FunctionInliningIdMapping {
            source_id: format!(
                "{}::{}::{}",
                expression.id.graph_id, expression.id.node_id, expression.id.pin_id
            ),
            cloned_id: format!(
                "{caller_graph_id}::{cloned_node_id}::{}",
                expression.id.pin_id
            ),
        });
    }

    Ok(FunctionInliningSitePlan {
        call_graph_id: call_site.graph_id.clone(),
        call_node_id: call_site.node_id.clone(),
        clone_graph_id: caller_graph_id.to_string(),
        clone_namespace: namespace,
        operation_mappings,
        block_mappings,
        value_mappings,
    })
}

fn encode_id_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len().saturating_mul(2));
    for byte in value.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(&mut encoded, "{byte:02x}");
    }
    encoded
}

/// Связь клонированной Operation с исходной операцией функции.
///
/// SourceMap использует cloned_operation_id как ключ, а source_operation_id
/// позволяет перенести исходный SourceOrigin без потери Blueprint ownership.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionInliningSourceMapping {
    pub cloned_operation_id: OperationId,
    pub source_operation_id: OperationId,
}

/// Отделённый от caller IR результат глубокого клонирования одной функции.
///
/// Клон ещё не добавлен в вызывающий Graph: для этого требуется отдельный
/// проход по Exec continuation и устранение исходного call node. Благодаря
/// этому материализация не может случайно изменить production compilation.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionInliningClone {
    pub function_id: String,
    pub call_graph_id: String,
    pub call_node_id: String,
    pub clone_namespace: String,
    pub operations: Vec<IrOperation>,
    pub edges: Vec<IrEdge>,
    pub expressions: Vec<IrExpression>,
    pub entry_blocks: Vec<IrBlockId>,
    pub blocks: Vec<IrBasicBlock>,
    pub return_blocks: Vec<IrBlockId>,
    pub return_value: Option<IrExpressionOperand>,
    pub source_mappings: Vec<FunctionInliningSourceMapping>,
}

fn data_source_to_expression_operand(
    source: &IrDataInputSource,
    data_type: IrType,
    caller_graph_id: &str,
) -> IrExpressionOperand {
    match source {
        IrDataInputSource::Connection { source_node_id, source_pin_id } => {
            IrExpressionOperand::Value(IrValueId {
                graph_id: caller_graph_id.to_string(),
                node_id: source_node_id.clone(),
                pin_id: source_pin_id.clone(),
            })
        }
        IrDataInputSource::Literal { value } => IrExpressionOperand::Literal {
            data_type,
            value: value.clone(),
        },
        IrDataInputSource::Unbound => IrExpressionOperand::Unbound { data_type },
    }
}

fn resolve_inline_call_arguments(
    function: &IrFunction,
    call_operation: &IrOperation,
) -> Result<BTreeMap<String, IrDataInputSource>, String> {
    let scalar_input_pins = call_operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Input && pin.data_type != IrType::Execution)
        .count();
    if scalar_input_pins != function.inputs.len() {
        return Err("Количество входных Data Pins вызова не совпадает с сигнатурой функции".to_string());
    }

    let mut arguments = BTreeMap::new();
    for parameter in &function.inputs {
        if parameter.direction != IrPinDirection::Input || !is_scalar(parameter.data_type) {
            return Err(format!("Параметр '{}' не является поддерживаемым scalar input", parameter.name));
        }

        let mut call_pins = call_operation.pins.iter().filter(|pin| {
            pin.direction == IrPinDirection::Input
                && pin.name.eq_ignore_ascii_case(&parameter.name)
                && pin.data_type == parameter.data_type
        });
        let Some(call_pin) = call_pins.next() else {
            return Err(format!("У call node отсутствует входной Pin '{}'", parameter.name));
        };
        if call_pins.next().is_some() {
            return Err(format!("Входной Pin '{}' вызова неоднозначен", parameter.name));
        }

        let mut inputs = call_operation.data_inputs.iter().filter(|input| {
            input.target_pin_id == call_pin.id && input.data_type == parameter.data_type
        });
        let Some(input) = inputs.next() else {
            return Err(format!("Для аргумента '{}' отсутствует Data Input", parameter.name));
        };
        if inputs.next().is_some() {
            return Err(format!("Для аргумента '{}' найдено несколько Data Inputs", parameter.name));
        }

        if arguments.insert(parameter.name.to_ascii_lowercase(), input.source.clone()).is_some() {
            return Err(format!("Параметр '{}' повторяется в сигнатуре", parameter.name));
        }
    }

    Ok(arguments)
}

/// Готовит deep clone Function Graph для конкретного вызова.
///
/// Выполняются:
/// - проверка актуальности deterministic site plan;
/// - связывание input pins по имени и типу;
/// - подстановка EntryParameter в data inputs и Expression operands;
/// - remapping OperationId, IrValueId, BlockId, Edges и CFG targets;
/// - сохранение исходного operation ownership для SourceMap.
///
/// Функция не мутирует исходный VisualIr.
pub fn materialize_function_inline_clone(
    ir: &VisualIr,
    function_id: &str,
    plan: &FunctionInliningSitePlan,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
) -> Result<FunctionInliningClone, String> {
    if cross_graph.analysis_budget_exhausted || cross_graph.conservative_fallback {
        return Err("Межграфовый анализ не доказал безопасность клонирования".to_string());
    }

    let function = ir.functions.iter()
        .find(|function| function.id == function_id)
        .ok_or_else(|| format!("Function '{}' отсутствует", function_id))?;
    let function_graph = ir.graphs.iter()
        .find(|graph| {
            graph.id == format!("function:{function_id}")
                && matches!(&graph.kind, IrGraphKind::Function { function_id: owner } if owner == function_id)
        })
        .ok_or_else(|| "Function Graph отсутствует или имеет несовпадающий owner".to_string())?;
    let caller_graph = ir.graphs.iter()
        .find(|graph| graph.id == plan.call_graph_id)
        .ok_or_else(|| "Caller Graph из inlining plan больше не существует".to_string())?;

    let mut analysis_budget = config.max_work_items;
    rejection_reason(
        ir,
        function_graph,
        function_id,
        cross_graph,
        config,
        &mut analysis_budget,
    ).map_err(|reason| format!("Function больше не eligible: {reason}"))?;

    if plan.clone_graph_id != caller_graph.id || plan.clone_namespace.is_empty() {
        return Err("Inlining site plan не соответствует caller Graph".to_string());
    }

    let mut matching_calls = caller_graph.operations.iter().filter(|operation| {
        operation.source_node_id == plan.call_node_id
            && matches!(
                &operation.opcode,
                IrOpcode::FunctionCall {
                    function_id: Some(target),
                    ..
                } if target == function_id
            )
    });
    let call_operation = matching_calls.next()
        .ok_or_else(|| "Call node из inlining plan отсутствует или имеет другой target".to_string())?;
    if matching_calls.next().is_some() {
        return Err("Call node неоднозначен: найдено несколько операций с одинаковым source ID".to_string());
    }

    let arguments = resolve_inline_call_arguments(function, call_operation)?;
    let output = function.outputs.first()
        .ok_or_else(|| "Функция не имеет output".to_string())?;
    let mut call_output_pins = call_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Output
            && pin.name.eq_ignore_ascii_case(&output.name)
            && pin.data_type == output.data_type
    });
    if call_output_pins.next().is_none() {
        return Err("Call node не имеет output pin, соответствующего сигнатуре функции".to_string());
    }
    if call_output_pins.next().is_some() {
        return Err("Output pin call node неоднозначен".to_string());
    }

    let entry_operations = function_graph.operations.iter()
        .filter(|operation| matches!(&operation.opcode, IrOpcode::Entry))
        .collect::<Vec<_>>();
    if entry_operations.len() != 1 {
        return Err("Function Graph должен содержать ровно один Entry operation".to_string());
    }
    let entry_operation = entry_operations[0];

    let mut parameter_arguments = BTreeMap::<IrValueId, IrExpressionOperand>::new();
    for parameter_expression in &function_graph.expressions.expressions {
        let IrExpressionKind::EntryParameter { function_id: owner, parameter_name } =
            &parameter_expression.kind else { continue; };
        if owner != function_id {
            return Err("EntryParameter принадлежит другой функции".to_string());
        }
        let parameter = function.inputs.iter().find(|pin| {
            pin.name.eq_ignore_ascii_case(parameter_name)
                && pin.data_type == parameter_expression.data_type
                && pin.direction == IrPinDirection::Input
        }).ok_or_else(|| format!("EntryParameter '{}' не соответствует сигнатуре", parameter_name))?;
        let entry_pin = entry_operation.pins.iter().find(|pin| {
            pin.direction == IrPinDirection::Output
                && pin.name.eq_ignore_ascii_case(&parameter.name)
                && pin.data_type == parameter.data_type
        }).ok_or_else(|| format!("Entry operation не выдаёт параметр '{}'", parameter.name))?;
        if parameter_expression.id.node_id != entry_operation.source_node_id
            || parameter_expression.id.pin_id != entry_pin.id
            || parameter_expression.id.graph_id != function_graph.id
        {
            return Err(format!("EntryParameter '{}' имеет некорректный Value ID", parameter.name));
        }
        let source = arguments.get(&parameter.name.to_ascii_lowercase())
            .ok_or_else(|| format!("Не найден аргумент '{}'", parameter.name))?;
        parameter_arguments.insert(
            parameter_expression.id.clone(),
            data_source_to_expression_operand(source, parameter.data_type, &caller_graph.id),
        );
    }

    let mut operation_id_map = BTreeMap::<OperationId, OperationId>::new();
    let mut operation_node_map = BTreeMap::<String, String>::new();
    let mut operations = Vec::with_capacity(function_graph.operations.len());
    let mut source_mappings = Vec::with_capacity(function_graph.operations.len());
    for (index, operation) in function_graph.operations.iter().enumerate() {
        let clone_node_id = format!("{}_op_{index}", plan.clone_namespace);
        if operation_node_map.insert(operation.source_node_id.clone(), clone_node_id.clone()).is_some() {
            return Err("Function Graph содержит повторяющиеся source node IDs".to_string());
        }
        let cloned_id = OperationId {
            graph_id: caller_graph.id.clone(),
            node_id: clone_node_id.clone(),
            ordinal: operation.id.ordinal,
        };
        if operation_id_map.insert(operation.id.clone(), cloned_id.clone()).is_some() {
            return Err("Function Graph содержит повторяющиеся Operation IDs".to_string());
        }
        source_mappings.push(FunctionInliningSourceMapping {
            cloned_operation_id: cloned_id.clone(),
            source_operation_id: operation.id.clone(),
        });
        operations.push(IrOperation {
            id: cloned_id,
            source_node_id: clone_node_id,
            opcode: operation.opcode.clone(),
            title: operation.title.clone(),
            pins: operation.pins.clone(),
            data_inputs: Vec::with_capacity(operation.data_inputs.len()),
            pin_values: operation.pin_values.clone(),
            variable_id: operation.variable_id.clone(),
            function_id: operation.function_id.clone(),
        });
    }

    let mut value_id_map = BTreeMap::<IrValueId, IrValueId>::new();
    for expression in &function_graph.expressions.expressions {
        if matches!(&expression.kind, IrExpressionKind::EntryParameter { .. }) {
            continue;
        }
        // Value ID принадлежит output pin исходной Operation.
        // Клонированный Expression обязан использовать тот же новый node ID,
        // что и клонированная Operation, иначе Data Edge будет ссылаться
        // на несуществующий узел caller graph.
        let clone_node_id = operation_node_map.get(&expression.id.node_id)
            .ok_or_else(|| format!(
                "Expression '{}' не имеет соответствующей cloned Operation",
                expression.id.node_id
            ))?;
        value_id_map.insert(expression.id.clone(), IrValueId {
            graph_id: caller_graph.id.clone(),
            node_id: clone_node_id.clone(),
            pin_id: expression.id.pin_id.clone(),
        });
    }

    let map_data_source = |source: &IrDataInputSource, data_type: IrType| -> Result<IrDataInputSource, String> {
        match source {
            IrDataInputSource::Literal { value } => Ok(IrDataInputSource::Literal { value: value.clone() }),
            IrDataInputSource::Unbound => Ok(IrDataInputSource::Unbound),
            IrDataInputSource::Connection { source_node_id, source_pin_id } => {
                if source_node_id == &entry_operation.source_node_id {
                    let entry_pin = entry_operation.pins.iter().find(|pin| {
                        pin.id == *source_pin_id
                            && pin.direction == IrPinDirection::Output
                            && pin.data_type == data_type
                    }).ok_or_else(|| "Data Input ссылается на неизвестный Entry output".to_string())?;
                    let parameter = function.inputs.iter().find(|pin| {
                        pin.name.eq_ignore_ascii_case(&entry_pin.name)
                            && pin.data_type == entry_pin.data_type
                    }).ok_or_else(|| "Entry output не соответствует input функции".to_string())?;
                    arguments.get(&parameter.name.to_ascii_lowercase())
                        .cloned()
                        .ok_or_else(|| format!("Не найден аргумент '{}'", parameter.name))
                } else {
                    let cloned_node_id = operation_node_map.get(source_node_id)
                        .ok_or_else(|| format!("Data Input ссылается на внешний/отсутствующий node '{source_node_id}'"))?;
                    Ok(IrDataInputSource::Connection {
                        source_node_id: cloned_node_id.clone(),
                        source_pin_id: source_pin_id.clone(),
                    })
                }
            }
        }
    };

    for (index, operation) in function_graph.operations.iter().enumerate() {
        let mut data_inputs = Vec::with_capacity(operation.data_inputs.len());
        for input in &operation.data_inputs {
            data_inputs.push(IrDataInput {
                target_pin_id: input.target_pin_id.clone(),
                data_type: input.data_type,
                source: map_data_source(&input.source, input.data_type)?,
            });
        }
        operations[index].data_inputs = data_inputs;
    }

    let map_operand = |operand: &IrExpressionOperand| -> Result<IrExpressionOperand, String> {
        match operand {
            IrExpressionOperand::Literal { data_type, value } => Ok(IrExpressionOperand::Literal {
                data_type: *data_type,
                value: value.clone(),
            }),
            IrExpressionOperand::Unbound { data_type } => Ok(IrExpressionOperand::Unbound {
                data_type: *data_type,
            }),
            IrExpressionOperand::Value(value_id) => {
                if let Some(argument) = parameter_arguments.get(value_id) {
                    return Ok(argument.clone());
                }
                let cloned = value_id_map.get(value_id)
                    .ok_or_else(|| "Expression operand ссылается на неизвестное Value ID".to_string())?;
                Ok(IrExpressionOperand::Value(cloned.clone()))
            }
        }
    };

    let mut expressions = Vec::with_capacity(value_id_map.len());
    for expression in &function_graph.expressions.expressions {
        let cloned_id = match value_id_map.get(&expression.id) {
            Some(id) => id.clone(),
            None => continue,
        };
        let kind = match &expression.kind {
            IrExpressionKind::Operation { opcode, operands } => {
                let mut cloned_operands = Vec::with_capacity(operands.len());
                for operand in operands {
                    cloned_operands.push(map_operand(operand)?);
                }
                IrExpressionKind::Operation {
                    opcode: opcode.clone(),
                    operands: cloned_operands,
                }
            }
            IrExpressionKind::Constant { value, opcode, operands } => {
                let mut cloned_operands = Vec::with_capacity(operands.len());
                for operand in operands {
                    cloned_operands.push(map_operand(operand)?);
                }
                IrExpressionKind::Constant {
                    value: value.clone(),
                    opcode: opcode.clone(),
                    operands: cloned_operands,
                }
            }
            IrExpressionKind::EntryParameter { .. } => continue,
            IrExpressionKind::EventParameter { .. } | IrExpressionKind::VariableRead { .. } => {
                return Err("Function expression содержит состояние или внешний EventParameter".to_string());
            }
        };
        expressions.push(IrExpression {
            id: cloned_id,
            data_type: expression.data_type,
            kind,
        });
    }

    let mut block_id_map = BTreeMap::<IrBlockId, IrBlockId>::new();
    for block in &function_graph.control_flow.blocks {
        let cloned_node_id = operation_node_map.get(&block.id.node_id)
            .ok_or_else(|| format!("CFG block '{}' не имеет cloned Operation ID", block.id.node_id))?;
        block_id_map.insert(block.id.clone(), IrBlockId {
            graph_id: caller_graph.id.clone(),
            node_id: cloned_node_id.clone(),
        });
    }

    let map_target = |target: &IrBlockTarget| -> Result<IrBlockTarget, String> {
        let block_id = block_id_map.get(&target.block_id)
            .ok_or_else(|| "CFG target ссылается на неизвестный block".to_string())?;
        Ok(IrBlockTarget {
            block_id: block_id.clone(),
            source_pin_id: target.source_pin_id.clone(),
            target_pin_id: target.target_pin_id.clone(),
        })
    };
    let map_terminator = |terminator: &IrTerminator| -> Result<IrTerminator, String> {
        Ok(match terminator {
            IrTerminator::Jump { target } => IrTerminator::Jump { target: map_target(target)? },
            IrTerminator::Branch { condition, then_target, else_target } => {
                IrTerminator::Branch {
                    condition: map_operand(condition)?,
                    then_target: then_target.as_ref().map(&map_target).transpose()?,
                    else_target: else_target.as_ref().map(&map_target).transpose()?,
                }
            }
            IrTerminator::Sequence { targets } => IrTerminator::Sequence {
                targets: targets.iter().map(&map_target).collect::<Result<Vec<_>, _>>()?,
            },
            IrTerminator::Return => IrTerminator::Return,
            IrTerminator::Exit => IrTerminator::Exit,
            IrTerminator::ForEach { body_target, completed_target } => IrTerminator::ForEach {
                body_target: body_target.as_ref().map(&map_target).transpose()?,
                completed_target: completed_target.as_ref().map(&map_target).transpose()?,
            },
            IrTerminator::ForLoop { body_target, completed_target } => IrTerminator::ForLoop {
                body_target: body_target.as_ref().map(&map_target).transpose()?,
                completed_target: completed_target.as_ref().map(&map_target).transpose()?,
            },
            IrTerminator::ForEachWithBreak { body_target, completed_target } => IrTerminator::ForEachWithBreak {
                body_target: body_target.as_ref().map(&map_target).transpose()?,
                completed_target: completed_target.as_ref().map(&map_target).transpose()?,
            },
            IrTerminator::LoopBreak => IrTerminator::LoopBreak,
            IrTerminator::LoopContinue => IrTerminator::LoopContinue,
            IrTerminator::Dispatch { targets } => IrTerminator::Dispatch {
                targets: targets.iter().map(&map_target).collect::<Result<Vec<_>, _>>()?,
            },
        })
    };

    let mut entry_blocks = Vec::with_capacity(function_graph.control_flow.entry_blocks.len());
    for entry in &function_graph.control_flow.entry_blocks {
        let cloned = block_id_map.get(entry)
            .ok_or_else(|| "CFG entry отсутствует в block map".to_string())?;
        entry_blocks.push(cloned.clone());
    }

    let mut blocks = Vec::with_capacity(function_graph.control_flow.blocks.len());
    let mut return_blocks = Vec::new();
    for block in &function_graph.control_flow.blocks {
        let cloned_id = block_id_map.get(&block.id)
            .ok_or_else(|| "CFG block отсутствует в block map".to_string())?;
        let cloned_operation_id = operation_id_map.get(&block.operation_id)
            .ok_or_else(|| "CFG block ссылается на отсутствующую operation".to_string())?;
        if matches!(&block.terminator, IrTerminator::Return) {
            return_blocks.push(cloned_id.clone());
        }
        blocks.push(IrBasicBlock {
            id: cloned_id.clone(),
            operation_id: cloned_operation_id.clone(),
            terminator: map_terminator(&block.terminator)?,
        });
    }

    if return_blocks.len() != 1 {
        return Err("Поддерживаемое ациклическое inlining тело должно иметь ровно один Return block".to_string());
    }

    let return_block = function_graph.control_flow.blocks.iter()
        .find(|block| matches!(&block.terminator, IrTerminator::Return))
        .ok_or_else(|| "Return block отсутствует".to_string())?;
    let return_operation = function_graph.operations.iter()
        .find(|operation| operation.id == return_block.operation_id)
        .ok_or_else(|| "Return block ссылается на отсутствующую operation".to_string())?;
    if !matches!(&return_operation.opcode, IrOpcode::Return) {
        return Err("Return block не связан с Return operation".to_string());
    }
    let output = function.outputs.first()
        .ok_or_else(|| "Функция не имеет output".to_string())?;
    let mut return_pins = return_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Input
            && pin.name.eq_ignore_ascii_case(&output.name)
            && pin.data_type == output.data_type
    });
    let return_pin = return_pins.next()
        .ok_or_else(|| "Return operation не имеет соответствующего input pin".to_string())?;
    if return_pins.next().is_some() {
        return Err("Return input pin неоднозначен".to_string());
    }
    let mut return_inputs = return_operation.data_inputs.iter().filter(|input| {
        input.target_pin_id == return_pin.id && input.data_type == output.data_type
    });
    let return_input = return_inputs.next()
        .ok_or_else(|| "Return input не подключён".to_string())?;
    if return_inputs.next().is_some() {
        return Err("Return input имеет несколько источников".to_string());
    }

    let return_value = match &return_input.source {
        IrDataInputSource::Connection { source_node_id, source_pin_id }
            if source_node_id == &entry_operation.source_node_id =>
        {
            let entry_pin = entry_operation.pins.iter().find(|pin| {
                pin.id == *source_pin_id
                    && pin.direction == IrPinDirection::Output
                    && pin.data_type == output.data_type
            }).ok_or_else(|| "Return ссылается на неизвестный Entry output".to_string())?;
            let parameter = function.inputs.iter().find(|pin| {
                pin.name.eq_ignore_ascii_case(&entry_pin.name)
                    && pin.data_type == output.data_type
            }).ok_or_else(|| "Return Entry output не соответствует input функции".to_string())?;
            Some(data_source_to_expression_operand(
                arguments.get(&parameter.name.to_ascii_lowercase())
                    .ok_or_else(|| "Return parameter argument отсутствует".to_string())?,
                output.data_type,
                &caller_graph.id,
            ))
        }
        IrDataInputSource::Connection { source_node_id, source_pin_id } => {
            let value_id = IrValueId {
                graph_id: function_graph.id.clone(),
                node_id: source_node_id.clone(),
                pin_id: source_pin_id.clone(),
            };
            let cloned_value_id = value_id_map.get(&value_id)
                .ok_or_else(|| "Return ссылается на expression без clone mapping".to_string())?;
            Some(IrExpressionOperand::Value(cloned_value_id.clone()))
        }
        IrDataInputSource::Literal { value } => Some(IrExpressionOperand::Literal {
            data_type: output.data_type,
            value: value.clone(),
        }),
        IrDataInputSource::Unbound => return Err("Return value не связан с источником".to_string()),
    };

    let mut edges = Vec::with_capacity(function_graph.edges.len());
    for (index, edge) in function_graph.edges.iter().enumerate() {
        let from_node = operation_node_map.get(&edge.from_node)
            .ok_or_else(|| "Edge from_node отсутствует в operation clone map".to_string())?;
        let to_node = operation_node_map.get(&edge.to_node)
            .ok_or_else(|| "Edge to_node отсутствует в operation clone map".to_string())?;
        edges.push(IrEdge {
            id: format!("{}_edge_{index}", plan.clone_namespace),
            from_node: from_node.clone(),
            from_pin: edge.from_pin.clone(),
            to_node: to_node.clone(),
            to_pin: edge.to_pin.clone(),
            kind: edge.kind,
        });
    }

    // Site plan должен быть получен от тех же source vectors. Устаревший plan
    // не применяется даже если namespace по-прежнему свободен.
    if plan.operation_mappings.len() != function_graph.operations.len()
        || plan.block_mappings.len() != function_graph.control_flow.blocks.len()
        || plan.value_mappings.len() != function_graph.expressions.expressions.len()
    {
        return Err("Inlining site plan устарел: изменился состав Function Graph".to_string());
    }

    Ok(FunctionInliningClone {
        function_id: function_id.to_string(),
        call_graph_id: caller_graph.id.clone(),
        call_node_id: call_operation.source_node_id.clone(),
        clone_namespace: plan.clone_namespace.clone(),
        operations,
        edges,
        expressions,
        entry_blocks,
        blocks,
        return_blocks,
        return_value,
        source_mappings,
    })
}

/// Статистика фактической вставки одного detached inline clone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionInliningApplyReport {
    pub function_id: String,
    pub call_graph_id: String,
    pub call_node_id: String,
    pub cloned_operations: usize,
    pub cloned_expressions: usize,
    pub cloned_data_edges: usize,
    pub cloned_execution_edges: usize,
    pub rewired_exec_predecessors: usize,
    pub rewired_data_consumers: usize,
}

fn redirect_cfg_target(
    terminator: &mut IrTerminator,
    old_target: &IrBlockId,
    new_target: &IrBlockId,
) -> usize {
    let mut rewritten = 0usize;
    let mut redirect = |target: &mut IrBlockTarget| {
        if &target.block_id == old_target {
            target.block_id = new_target.clone();
            rewritten = rewritten.saturating_add(1);
        }
    };
    match terminator {
        IrTerminator::Jump { target } => redirect(target),
        IrTerminator::Branch { then_target, else_target, .. } => {
            if let Some(target) = then_target { redirect(target); }
            if let Some(target) = else_target { redirect(target); }
        }
        IrTerminator::Sequence { targets }
        | IrTerminator::Dispatch { targets } => {
            for target in targets { redirect(target); }
        }
        IrTerminator::ForEach { body_target, completed_target }
        | IrTerminator::ForLoop { body_target, completed_target }
        | IrTerminator::ForEachWithBreak { body_target, completed_target } => {
            if let Some(target) = body_target { redirect(target); }
            if let Some(target) = completed_target { redirect(target); }
        }
        IrTerminator::LoopBreak | IrTerminator::LoopContinue => {}
        IrTerminator::Return | IrTerminator::Exit => {}
    }
    rewritten
}

fn replace_expression_operand(
    operand: &mut IrExpressionOperand,
    target: &IrValueId,
    replacement: &IrExpressionOperand,
) {
    if matches!(operand, IrExpressionOperand::Value(value) if value == target) {
        *operand = replacement.clone();
    }
}

fn operand_to_data_source(operand: &IrExpressionOperand) -> Result<IrDataInputSource, String> {
    match operand {
        IrExpressionOperand::Value(value) => Ok(IrDataInputSource::Connection {
            source_node_id: value.node_id.clone(),
            source_pin_id: value.pin_id.clone(),
        }),
        IrExpressionOperand::Literal { value, .. } => Ok(IrDataInputSource::Literal { value: value.clone() }),
        IrExpressionOperand::Unbound { .. } => Err("Unbound Return Value нельзя безопасно встроить".to_string()),
    }
}

fn entry_edge_source(
    edge: &IrEdge,
    entry_operation: &IrOperation,
    function: &IrFunction,
    arguments: &BTreeMap<String, IrDataInputSource>,
) -> Result<IrDataInputSource, String> {
    let entry_pin = entry_operation.pins.iter().find(|pin| {
        pin.id == edge.from_pin && pin.direction == IrPinDirection::Output
            && pin.data_type != IrType::Execution
    }).ok_or_else(|| format!("Entry Edge ссылается на неизвестный output pin '{}'", edge.from_pin))?;
    let parameter = function.inputs.iter().find(|pin| {
        pin.name.eq_ignore_ascii_case(&entry_pin.name)
            && pin.data_type == entry_pin.data_type
            && pin.direction == IrPinDirection::Input
    }).ok_or_else(|| format!("Entry pin '{}' отсутствует в сигнатуре", entry_pin.name))?;
    arguments.get(&parameter.name.to_ascii_lowercase())
        .cloned()
        .ok_or_else(|| format!("Аргумент '{}' не найден", parameter.name))
}

/// Атомарно применяет detached clone к caller graph.
///
/// Exec path Pure Function поддерживает ациклические Branch/Sequence CFG с единственным Return.
/// Incoming Exec edges перенаправляются на первую клонированную операцию,
/// а Data Nodes добавляются вместе с remapped values и SourceMap.
pub fn apply_function_inline_clone(
    ir: &mut VisualIr,
    source_map: &mut SourceMap,
    clone: &FunctionInliningClone,
) -> Result<FunctionInliningApplyReport, String> {
    let mut next_ir = ir.clone();
    let mut next_source_map = source_map.clone();

    let function = next_ir.functions.iter()
        .find(|function| function.id == clone.function_id)
        .cloned()
        .ok_or_else(|| "Inline Function отсутствует в Visual IR".to_string())?;
    if function.outputs.len() != 1 || !is_scalar(function.outputs[0].data_type) {
        return Err("Inlining разрешён только для функции с одним scalar output".to_string());
    }

    // Отсутствие side effects уже доказано rejection_reason через межграфовый анализ.
    // Поэтому Exec-функцию без побочных эффектов можно безопасно встроить в caller CFG.

    let function_graph = next_ir.graphs.iter()
        .find(|graph| {
            graph.id == format!("function:{}", clone.function_id)
                && matches!(&graph.kind, IrGraphKind::Function { function_id } if function_id == &clone.function_id)
        })
        .cloned()
        .ok_or_else(|| "Исходный Function Graph отсутствует".to_string())?;
    let caller_index = next_ir.graphs.iter()
        .position(|graph| graph.id == clone.call_graph_id)
        .ok_or_else(|| "Caller Graph отсутствует".to_string())?;
    let caller_snapshot = next_ir.graphs[caller_index].clone();
    let call_operation = caller_snapshot.operations.iter()
        .find(|operation| operation.source_node_id == clone.call_node_id)
        .cloned()
        .ok_or_else(|| "FunctionCall operation отсутствует".to_string())?;
    if !matches!(
        &call_operation.opcode,
        IrOpcode::FunctionCall { function_id: Some(target), .. } if target == &clone.function_id
    ) {
        return Err("Call node больше не ссылается на клонированную функцию".to_string());
    }
    let arguments = resolve_inline_call_arguments(&function, &call_operation)?;

    let exec_inputs = call_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
    }).collect::<Vec<_>>();
    let exec_outputs = call_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
    }).collect::<Vec<_>>();
    if exec_inputs.len() != 1 || exec_outputs.len() != 1 {
        return Err("FunctionCall должен иметь ровно один Exec Input и один Exec Output".to_string());
    }

    let incoming_exec = caller_snapshot.edges.iter().filter(|edge| {
        edge.kind == IrEdgeKind::Execution && edge.to_node == clone.call_node_id
    }).cloned().collect::<Vec<_>>();
    let outgoing_exec = caller_snapshot.edges.iter().filter(|edge| {
        edge.kind == IrEdgeKind::Execution && edge.from_node == clone.call_node_id
    }).cloned().collect::<Vec<_>>();
    if incoming_exec.is_empty() || outgoing_exec.len() != 1
        || incoming_exec.iter().any(|edge| edge.to_pin != exec_inputs[0].id)
        || outgoing_exec[0].from_pin != exec_outputs[0].id
    {
        return Err("Exec edges не соответствуют In/Then pins или отсутствует единственная continuation".to_string());
    }

    let continuation_node = outgoing_exec[0].to_node.clone();
    let continuation_pin = outgoing_exec[0].to_pin.clone();
    let continuation_block = IrBlockId {
        graph_id: clone.call_graph_id.clone(),
        node_id: continuation_node.clone(),
    };
    if !caller_snapshot.control_flow.blocks.iter().any(|block| block.id == continuation_block) {
        return Err("Exec continuation не имеет CFG block".to_string());
    }
    let call_block_id = IrBlockId {
        graph_id: clone.call_graph_id.clone(),
        node_id: clone.call_node_id.clone(),
    };
    if caller_snapshot.control_flow.entry_blocks.contains(&call_block_id) {
        return Err("FunctionCall не может быть CFG Entry".to_string());
    }

    let output = &function.outputs[0];
    let mut output_pins = call_operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Output
            && pin.name.eq_ignore_ascii_case(&output.name)
            && pin.data_type == output.data_type
    });
    let output_pin = output_pins.next()
        .ok_or_else(|| "Call node не содержит scalar Return pin".to_string())?;
    if output_pins.next().is_some() {
        return Err("Call node содержит неоднозначные Return pins".to_string());
    }
    let call_value_id = IrValueId {
        graph_id: clone.call_graph_id.clone(),
        node_id: clone.call_node_id.clone(),
        pin_id: output_pin.id.clone(),
    };
    let call_expressions = caller_snapshot.expressions.expressions.iter()
        .filter(|expression| expression.id == call_value_id)
        .collect::<Vec<_>>();
    if call_expressions.len() != 1 || call_expressions[0].data_type != output.data_type {
        return Err("FunctionCall должен иметь ровно один typed Expression для Return pin".to_string());
    }
    let expression_is_call = match &call_expressions[0].kind {
        IrExpressionKind::Operation { opcode: IrOpcode::FunctionCall { function_id: Some(id), .. }, .. }
        | IrExpressionKind::Constant { opcode: IrOpcode::FunctionCall { function_id: Some(id), .. }, .. } => id == &clone.function_id,
        _ => false,
    };
    if !expression_is_call {
        return Err("FunctionCall Expression отсутствует или имеет другой Function ID".to_string());
    }

    let return_value = clone.return_value.clone()
        .ok_or_else(|| "Detached clone не содержит Return Value".to_string())?;
    if matches!(&return_value, IrExpressionOperand::Unbound { .. }) {
        return Err("Unbound Return Value нельзя встроить".to_string());
    }
    match &return_value {
        IrExpressionOperand::Literal { data_type, .. } if *data_type != output.data_type => {
            return Err("Literal Return Value имеет неправильный тип".to_string());
        }
        IrExpressionOperand::Value(value_id) => {
            let internal = clone.expressions.iter().find(|expression| expression.id == *value_id);
            let external = caller_snapshot.expressions.expressions.iter().find(|expression| expression.id == *value_id);
            let value_type = internal.or(external)
                .map(|expression| expression.data_type)
                .ok_or_else(|| "Return Value ссылается на отсутствующее Expression".to_string())?;
            if value_type != output.data_type || value_id.graph_id != clone.call_graph_id {
                return Err("Return Value имеет неправильный тип или Graph ID".to_string());
            }
        }
        IrExpressionOperand::Literal { .. } | IrExpressionOperand::Unbound { .. } => {}
    }

    let entry_clones = clone.operations.iter().filter(|operation| matches!(&operation.opcode, IrOpcode::Entry)).collect::<Vec<_>>();
    let return_clones = clone.operations.iter().filter(|operation| matches!(&operation.opcode, IrOpcode::Return)).collect::<Vec<_>>();
    if entry_clones.len() != 1 || return_clones.len() != 1 {
        return Err("Detached clone должен содержать один Entry и один Return".to_string());
    }
    let entry_clone_id = entry_clones[0].source_node_id.clone();
    let return_clone_id = return_clones[0].source_node_id.clone();
    let original_entry = function_graph.operations.iter()
        .find(|operation| matches!(&operation.opcode, IrOpcode::Entry))
        .ok_or_else(|| "Function Graph не содержит Entry operation".to_string())?;

    let body_operations = clone.operations.iter()
        .filter(|operation| !matches!(&operation.opcode, IrOpcode::Entry | IrOpcode::Return))
        .cloned().collect::<Vec<_>>();
    let body_ids = body_operations.iter()
        .map(|operation| operation.id.clone())
        .collect::<BTreeSet<_>>();
    let mut body_blocks = clone.blocks.iter()
        .filter(|block| body_ids.contains(&block.operation_id))
        .cloned().collect::<Vec<_>>();
    if body_blocks.len() != body_operations.len() {
        return Err("Каждая cloned Operation должна иметь ровно один CFG block".to_string());
    }

    for block in &body_blocks {
        let operation = body_operations.iter()
            .find(|operation| operation.id == block.operation_id)
            .ok_or_else(|| "Cloned CFG block ссылается на неизвестную operation".to_string())?;
        match (&operation.opcode, &block.terminator) {
            (
                IrOpcode::Branch,
                IrTerminator::Branch {
                    then_target: Some(_),
                    else_target: Some(_),
                    ..
                },
            ) => {
                let exec_inputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
                }).count();
                let exec_outputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                }).count();
                if exec_inputs != 1 || exec_outputs != 2 {
                    return Err("Cloned Branch должен иметь один Exec Input и два Exec Outputs".to_string());
                }
            }
            (IrOpcode::Branch, _) => {
                return Err("Cloned Branch должен иметь оба target: true и false".to_string());
            }
            (IrOpcode::Sequence, IrTerminator::Sequence { targets }) => {
                let sequence_edges = clone.edges.iter().filter(|edge| {
                    edge.kind == IrEdgeKind::Execution
                        && edge.from_node == operation.source_node_id
                }).collect::<Vec<_>>();
                sequence_successors(
                    &clone.call_graph_id,
                    operation,
                    targets,
                    &sequence_edges,
                ).map_err(str::to_string)?;
            }
            (IrOpcode::Sequence, _) => {
                return Err("Cloned Sequence должен иметь корректный Sequence terminator".to_string());
            }
            (_, IrTerminator::Exit) => {
                if operation.pins.iter().any(|pin| pin.data_type == IrType::Execution) {
                    return Err("Pure Data Node не должен иметь Exec Pins".to_string());
                }
            }
            _ => {
                return Err("Cloned body содержит неподдерживаемый execution block".to_string());
            }
        }
    }

    let entry_block = clone.blocks.iter()
        .find(|block| block.id.node_id == entry_clone_id)
        .ok_or_else(|| "Detached clone не содержит Entry block".to_string())?;
    let entry_target = match &entry_block.terminator {
        IrTerminator::Jump { target } => target,
        _ => return Err("Detached Entry должен иметь единственный Jump target".to_string()),
    };
    let mut entry_exec_edges = clone.edges.iter().filter(|edge| {
        edge.kind == IrEdgeKind::Execution && edge.from_node == entry_clone_id
    });
    let entry_exec_edge = entry_exec_edges.next()
        .ok_or_else(|| "Detached Entry не имеет Execution Edge".to_string())?;
    if entry_exec_edges.next().is_some()
        || entry_exec_edge.to_node != entry_target.block_id.node_id
        || entry_exec_edge.from_pin != entry_target.source_pin_id
    {
        return Err("Detached Entry CFG target не соответствует единственному Exec Edge".to_string());
    }

    let cloned_return_block_id = clone.return_blocks.first()
        .cloned()
        .ok_or_else(|| "Detached clone не содержит Return block".to_string())?;
    if cloned_return_block_id.node_id != return_clone_id {
        return Err("Detached Return block не соответствует Return operation".to_string());
    }

    let (first_inline_node, first_inline_pin) =
        if entry_exec_edge.to_node == return_clone_id {
            (continuation_node.clone(), continuation_pin.clone())
        } else {
            if !body_operations.iter().any(|operation| {
                operation.source_node_id == entry_exec_edge.to_node
                    && matches!(&operation.opcode, IrOpcode::Branch | IrOpcode::Sequence)
            }) {
                return Err("Entry должен вести непосредственно на Branch, Sequence или Return".to_string());
            }
            (entry_exec_edge.to_node.clone(), entry_exec_edge.to_pin.clone())
        };
    let first_inline_block_id = IrBlockId {
        graph_id: clone.call_graph_id.clone(),
        node_id: first_inline_node.clone(),
    };

    for block in &mut body_blocks {
        redirect_cfg_target(
            &mut block.terminator,
            &cloned_return_block_id,
            &continuation_block,
        );
    }

    for operation in &body_operations {
        let mapping = clone.source_mappings.iter()
            .find(|mapping| mapping.cloned_operation_id == operation.id)
            .ok_or_else(|| "Для cloned operation отсутствует source mapping".to_string())?;
        if !next_source_map.insert_cloned_operation(
            mapping.cloned_operation_id.clone(),
            &mapping.source_operation_id,
        ) {
            return Err(format!("Для исходной операции '{}' отсутствует SourceMap", mapping.source_operation_id.node_id));
        }
    }

    let mut cloned_data_edges = Vec::new();
    let mut cloned_execution_edges = Vec::new();
    for edge in &clone.edges {
        match edge.kind {
            IrEdgeKind::Execution => {
                if edge.from_node == entry_clone_id {
                    // Entry -> first cloned block заменяется входящими связями caller.
                    if edge.id != entry_exec_edge.id {
                        return Err("Detached Entry содержит лишний Execution Edge".to_string());
                    }
                    continue;
                }
                if edge.to_node == entry_clone_id || edge.from_node == return_clone_id {
                    return Err("Detached clone содержит некорректный Exec Edge около Entry/Return".to_string());
                }

                let mut mapped = edge.clone();
                if mapped.to_node == return_clone_id {
                    mapped.to_node = continuation_node.clone();
                    mapped.to_pin = continuation_pin.clone();
                }
                let source_is_supported_flow = body_operations.iter().any(|operation| {
                    operation.source_node_id == mapped.from_node
                        && matches!(&operation.opcode, IrOpcode::Branch | IrOpcode::Sequence)
                });
                if !source_is_supported_flow {
                    return Err("Встроенные Execution Edges должны исходить из Branch или Sequence Nodes".to_string());
                }
                cloned_execution_edges.push(mapped);
            }
            IrEdgeKind::Data => {
                if edge.to_node == return_clone_id {
                    continue;
                }
                if edge.to_node == entry_clone_id || edge.from_node == return_clone_id {
                    return Err("Detached clone содержит некорректную Data Edge около Entry/Return".to_string());
                }
                let mut mapped = edge.clone();
                if edge.from_node == entry_clone_id {
                    match entry_edge_source(edge, original_entry, &function, &arguments)? {
                        IrDataInputSource::Connection { source_node_id, source_pin_id } => {
                            mapped.from_node = source_node_id;
                            mapped.from_pin = source_pin_id;
                        }
                        IrDataInputSource::Literal { .. } | IrDataInputSource::Unbound => continue,
                    }
                }
                cloned_data_edges.push(mapped);
            }
        }
    }

    let mut caller_graph = caller_snapshot.clone();
    let mut exec_predecessors = 0usize;
    for block in &mut caller_graph.control_flow.blocks {
        if block.id != call_block_id {
            exec_predecessors = exec_predecessors.saturating_add(
                redirect_cfg_target(&mut block.terminator, &call_block_id, &first_inline_block_id)
            );
        }
    }
    if exec_predecessors != incoming_exec.len() {
        return Err("CFG predecessor count не совпадает с incoming Exec edges".to_string());
    }

    let replacement_source = operand_to_data_source(&return_value)?;
    let mut data_consumers = 0usize;
    for operation in &mut caller_graph.operations {
        if operation.source_node_id == clone.call_node_id { continue; }
        for input in &mut operation.data_inputs {
            if matches!(
                &input.source,
                IrDataInputSource::Connection { source_node_id, source_pin_id }
                    if source_node_id == &clone.call_node_id && source_pin_id == &output_pin.id
            ) {
                input.source = replacement_source.clone();
                data_consumers = data_consumers.saturating_add(1);
            }
        }
    }
    for expression in &mut caller_graph.expressions.expressions {
        match &mut expression.kind {
            IrExpressionKind::Operation { operands, .. }
            | IrExpressionKind::Constant { operands, .. } => {
                for operand in operands {
                    replace_expression_operand(operand, &call_value_id, &return_value);
                }
            }
            IrExpressionKind::EventParameter { .. }
            | IrExpressionKind::EntryParameter { .. }
            | IrExpressionKind::VariableRead { .. } => {}
        }
    }
    for block in &mut caller_graph.control_flow.blocks {
        if block.id != call_block_id {
            if let IrTerminator::Branch { condition, .. } = &mut block.terminator {
                replace_expression_operand(condition, &call_value_id, &return_value);
            }
        }
    }

    let mut rewritten_edges = Vec::new();
    for mut edge in caller_graph.edges.into_iter() {
        if edge.kind == IrEdgeKind::Execution {
            if edge.to_node == clone.call_node_id {
                edge.to_node = first_inline_node.clone();
                edge.to_pin = first_inline_pin.clone();
                rewritten_edges.push(edge);
            } else if edge.from_node != clone.call_node_id {
                rewritten_edges.push(edge);
            }
            continue;
        }
        if edge.to_node == clone.call_node_id {
            continue;
        }
        if edge.from_node == clone.call_node_id {
            if edge.from_pin != output_pin.id {
                return Err("FunctionCall Data Edge использует неизвестный output pin".to_string());
            }
            match &return_value {
                IrExpressionOperand::Value(value_id) => {
                    edge.from_node = value_id.node_id.clone();
                    edge.from_pin = value_id.pin_id.clone();
                    rewritten_edges.push(edge);
                }
                IrExpressionOperand::Literal { .. } => {}
                IrExpressionOperand::Unbound { .. } => return Err("Unbound Return Value нельзя использовать в Data Edge".to_string()),
            }
        } else {
            rewritten_edges.push(edge);
        }
    }

    let mut edge_ids = rewritten_edges.iter()
        .map(|edge| edge.id.clone())
        .collect::<BTreeSet<_>>();
    let cloned_edge_count = cloned_data_edges.len();
    let cloned_execution_edge_count = cloned_execution_edges.len();
    for edge in cloned_data_edges.into_iter().chain(cloned_execution_edges.into_iter()) {
        if !edge_ids.insert(edge.id.clone()) {
            return Err(format!("Edge ID '{}' конфликтует с caller graph", edge.id));
        }
        rewritten_edges.push(edge);
    }

    caller_graph.operations.retain(|operation| operation.source_node_id != clone.call_node_id);
    caller_graph.operations.extend(body_operations.iter().cloned());
    caller_graph.expressions.expressions.retain(|expression| expression.id != call_value_id);
    caller_graph.expressions.expressions.extend(clone.expressions.iter().cloned());
    caller_graph.edges = rewritten_edges;
    caller_graph.control_flow.blocks.retain(|block| block.id != call_block_id);
    caller_graph.control_flow.blocks.extend(body_blocks);
    super::validation::validate_ir_graph(&caller_graph)
        .map_err(|error| format!("Caller Graph после inlining не прошёл IR Validation: {error}"))?;

    next_ir.graphs[caller_index] = caller_graph;
    let retained_ids = next_ir.graphs.iter()
        .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
        .collect::<Vec<_>>();
    next_source_map.retain_operations(&retained_ids);

    let operations_total = next_ir.graphs.iter().map(|graph| graph.operations.len()).sum::<usize>();
    if next_source_map.len() != operations_total {
        return Err("SourceMap entry count не совпадает с числом operations после inlining".to_string());
    }
    for graph in &next_ir.graphs {
        for operation in &graph.operations {
            let origin = next_source_map.get(&operation.id)
                .ok_or_else(|| format!("Для операции '{}' отсутствует SourceMap", operation.source_node_id))?;
            let origin_exists = next_ir.graphs.iter().any(|source_graph| {
                source_graph.id == origin.graph_id
                    && source_graph.operations.iter().any(|source_operation| {
                        source_operation.source_node_id == origin.node_id
                    })
            });
            if !origin_exists {
                return Err(format!("SourceMap origin {}::{} больше не существует", origin.graph_id, origin.node_id));
            }
        }
    }

    *ir = next_ir;
    *source_map = next_source_map;

    Ok(FunctionInliningApplyReport {
        function_id: clone.function_id.clone(),
        call_graph_id: clone.call_graph_id.clone(),
        call_node_id: clone.call_node_id.clone(),
        cloned_operations: body_operations.len(),
        cloned_expressions: clone.expressions.len(),
        cloned_data_edges: cloned_edge_count,
        cloned_execution_edges: cloned_execution_edge_count,
        rewired_exec_predecessors: exec_predecessors,
        rewired_data_consumers: data_consumers,
    })
}

/// Применяет Safe Function Inline plans в bottom-up раундах.
///
/// Вложенный вызов сначала встраивается в Function Graph вызывающей функции.
/// После этого следующий analysis round повторно проверяет вызывающую функцию:
/// если её тело стало линейным Pure Data Graph, она может быть встроена уровнем выше.
///
/// Все work/growth budgets общие для всего проекта и всех раундов. Ошибка одного
/// call site атомарна: исходный FunctionCall остаётся на месте и не блокирует
/// остальные независимые кандидаты.
pub fn apply_safe_function_inlining(
    ir: &mut VisualIr,
    source_map: &mut SourceMap,
    cross_graph_report: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
) -> FunctionInliningReport {
    let mut report = FunctionInliningReport {
        max_inlining_rounds: config.max_inlining_rounds,
        max_total_inlined_calls: config.max_total_inlined_calls,
        max_total_inlined_operations: config.max_total_inlined_operations,
        max_total_inlined_expressions: config.max_total_inlined_expressions,
        max_total_inlined_data_edges: config.max_total_inlined_data_edges,
        max_total_inlined_execution_edges: config.max_total_inlined_execution_edges,
        ..FunctionInliningReport::default()
    };

    let mut remaining_work_items = config.max_work_items;
    let mut failed_sites = BTreeSet::<(String, String, String)>::new();
    let mut budget_skipped_sites = BTreeSet::<(String, String, String)>::new();
    let mut latest_candidates = BTreeMap::<String, FunctionInliningCandidate>::new();

    for round_index in 0..config.max_inlining_rounds {
        if report.inlined_calls >= config.max_total_inlined_calls {
            break;
        }
        if remaining_work_items == 0 {
            report.budget_exhausted = true;
            break;
        }

        let mut round_config = config;
        round_config.max_work_items = remaining_work_items;

        // Analysis заново читает уже изменённый IR. Благодаря этому Function,
        // освобождённая от nested FunctionCall предыдущим раундом, становится
        // кандидатом только после фактического удаления вложенного вызова.
        let round_report = analyze_function_inlining(ir, cross_graph_report, round_config);
        report.inlining_rounds = report.inlining_rounds.saturating_add(1);
        report.functions_analyzed = report.functions_analyzed
            .saturating_add(round_report.functions_analyzed);
        report.call_sites_analyzed = report.call_sites_analyzed
            .saturating_add(round_report.call_sites_analyzed);
        report.work_items = report.work_items.saturating_add(round_report.work_items);
        remaining_work_items = remaining_work_items.saturating_sub(round_report.work_items);

        for candidate in &round_report.candidates_detail {
            latest_candidates.insert(candidate.function_id.clone(), candidate.clone());
        }

        if round_report.budget_exhausted {
            report.budget_exhausted = true;
            break;
        }

        let mut round_applied = 0usize;

        for candidate in round_report.candidates_detail {
            if !candidate.eligible {
                continue;
            }

            for plan in candidate.planned_sites {
                let call_graph_id = plan.call_graph_id.clone();
                let call_node_id = plan.call_node_id.clone();
                let site_key = (
                    candidate.function_id.clone(),
                    call_graph_id.clone(),
                    call_node_id.clone(),
                );

                if failed_sites.contains(&site_key) || budget_skipped_sites.contains(&site_key) {
                    continue;
                }

                if report.inlined_calls >= config.max_total_inlined_calls {
                    report.growth_budget_exhausted = true;
                    report.budget_skipped_calls = report.budget_skipped_calls.saturating_add(1);
                    budget_skipped_sites.insert(site_key);
                    report.budget_skip_details.push(FunctionInliningBudgetSkip {
                        function_id: candidate.function_id.clone(),
                        call_graph_id,
                        call_node_id,
                        reason: "исчерпан project-wide лимит встроенных вызовов".to_string(),
                    });
                    continue;
                }

                // До materialization оцениваем стоимость по всем remapped IDs,
                // операциям и связям исходной функции.
                let callee_graph_id = format!("function:{}", candidate.function_id);
                let Some(callee_graph) = ir.graphs.iter()
                    .find(|graph| graph.id == callee_graph_id)
                else {
                    failed_sites.insert(site_key);
                    report.apply_failures = report.apply_failures.saturating_add(1);
                    report.apply_failure_details.push(FunctionInliningApplyFailure {
                        function_id: candidate.function_id.clone(),
                        call_graph_id,
                        call_node_id,
                        reason: "Function Graph исчез до materialization".to_string(),
                    });
                    continue;
                };
                let estimated_materialization_work = plan.operation_mappings.len()
                    .saturating_add(plan.block_mappings.len())
                    .saturating_add(plan.value_mappings.len())
                    .saturating_add(callee_graph.edges.len())
                    .saturating_add(callee_graph.operations.len())
                    .saturating_add(callee_graph.expressions.expressions.len());

                if estimated_materialization_work > remaining_work_items {
                    report.budget_exhausted = true;
                    report.budget_skipped_calls = report.budget_skipped_calls.saturating_add(1);
                    budget_skipped_sites.insert(site_key);
                    report.budget_skip_details.push(FunctionInliningBudgetSkip {
                        function_id: candidate.function_id.clone(),
                        call_graph_id,
                        call_node_id,
                        reason: "исчерпан общий CPU budget подготовки и materialization".to_string(),
                    });
                    break;
                }

                round_config.max_work_items = remaining_work_items;
                let detached = match materialize_function_inline_clone(
                    ir,
                    &candidate.function_id,
                    &plan,
                    cross_graph_report,
                    round_config,
                ) {
                    Ok(clone) => clone,
                    Err(reason) => {
                        remaining_work_items = remaining_work_items
                            .saturating_sub(estimated_materialization_work);
                        report.work_items = report.work_items
                            .saturating_add(estimated_materialization_work);
                        failed_sites.insert(site_key);
                        report.apply_failures = report.apply_failures.saturating_add(1);
                        report.apply_failure_details.push(FunctionInliningApplyFailure {
                            function_id: candidate.function_id.clone(),
                            call_graph_id,
                            call_node_id,
                            reason,
                        });
                        continue;
                    }
                };

                remaining_work_items = remaining_work_items
                    .saturating_sub(estimated_materialization_work);
                report.work_items = report.work_items
                    .saturating_add(estimated_materialization_work);

                let clone_operations = detached.operations.iter()
                    .filter(|operation| !matches!(&operation.opcode, IrOpcode::Entry | IrOpcode::Return))
                    .count();
                let clone_expressions = detached.expressions.len();
                // Growth preflight counts the full detached Data Edge set as an
                // upper bound; actual telemetry counts only inserted edges.
                let estimated_data_edges = detached.edges.iter()
                    .filter(|edge| edge.kind == IrEdgeKind::Data)
                    .count();
                // Entry -> first block заменяется входящими связями caller;
                // остальные Execution Edges реально переносятся в caller graph.
                let entry_clone_node_id = detached.operations.iter()
                    .find(|operation| matches!(&operation.opcode, IrOpcode::Entry))
                    .map(|operation| operation.source_node_id.as_str());
                let estimated_execution_edges = detached.edges.iter()
                    .filter(|edge| {
                        edge.kind == IrEdgeKind::Execution
                            && Some(edge.from_node.as_str()) != entry_clone_node_id
                    })
                    .count();

                let operations_after = report.inlined_operations.saturating_add(clone_operations);
                let expressions_after = report.inlined_expressions.saturating_add(clone_expressions);
                let data_edges_after = report.inlined_data_edges.saturating_add(estimated_data_edges);
                let execution_edges_after = report.inlined_execution_edges
                    .saturating_add(estimated_execution_edges);

                let budget_reason = if operations_after > config.max_total_inlined_operations {
                    Some("исчерпан project-wide лимит добавленных Data Operations")
                } else if expressions_after > config.max_total_inlined_expressions {
                    Some("исчерпан project-wide лимит Expression Values")
                } else if data_edges_after > config.max_total_inlined_data_edges {
                    Some("исчерпан project-wide лимит Data Edges")
                } else if execution_edges_after > config.max_total_inlined_execution_edges {
                    Some("исчерпан project-wide лимит Execution Edges")
                } else {
                    None
                };

                if let Some(reason) = budget_reason {
                    report.growth_budget_exhausted = true;
                    report.budget_skipped_calls = report.budget_skipped_calls.saturating_add(1);
                    budget_skipped_sites.insert(site_key);
                    report.budget_skip_details.push(FunctionInliningBudgetSkip {
                        function_id: candidate.function_id.clone(),
                        call_graph_id,
                        call_node_id,
                        reason: reason.to_string(),
                    });
                    continue;
                }

                match apply_function_inline_clone(ir, source_map, &detached) {
                    Ok(applied) => {
                        report.inlined_calls = report.inlined_calls.saturating_add(1);
                        report.inlined_operations = report.inlined_operations
                            .saturating_add(applied.cloned_operations);
                        report.inlined_expressions = report.inlined_expressions
                            .saturating_add(applied.cloned_expressions);
                        report.inlined_data_edges = report.inlined_data_edges
                            .saturating_add(applied.cloned_data_edges);
                        report.inlined_execution_edges = report.inlined_execution_edges
                            .saturating_add(applied.cloned_execution_edges);
                        report.rewired_exec_predecessors = report.rewired_exec_predecessors
                            .saturating_add(applied.rewired_exec_predecessors);
                        report.rewired_data_consumers = report.rewired_data_consumers
                            .saturating_add(applied.rewired_data_consumers);
                        if plan.call_graph_id.starts_with("function:") {
                            report.nested_call_sites_inlined =
                                report.nested_call_sites_inlined.saturating_add(1);
                        }
                        round_applied = round_applied.saturating_add(1);
                    }
                    Err(reason) => {
                        failed_sites.insert(site_key);
                        report.apply_failures = report.apply_failures.saturating_add(1);
                        report.apply_failure_details.push(FunctionInliningApplyFailure {
                            function_id: candidate.function_id.clone(),
                            call_graph_id,
                            call_node_id,
                            reason,
                        });
                    }
                }
            }

            if report.budget_exhausted {
                break;
            }
        }

        if report.budget_exhausted || round_applied == 0 {
            break;
        }

        if round_index + 1 == config.max_inlining_rounds {
            // Следующий раунд нужен, чтобы повторно проверить функции,
            // освобождённые от nested calls текущим раундом.
            report.round_budget_exhausted = true;
        }
    }

    report.candidates_detail = latest_candidates.into_values().collect();
    report.candidates = report.candidates_detail.len();
    report.eligible_candidates = report.candidates_detail.iter()
        .filter(|candidate| candidate.eligible)
        .count();
    report.rejected_candidates = report.candidates.saturating_sub(report.eligible_candidates);

    report.apply_failure_details.sort_by(|left, right| {
        (&left.function_id, &left.call_graph_id, &left.call_node_id)
            .cmp(&(&right.function_id, &right.call_graph_id, &right.call_node_id))
    });
    report.budget_skip_details.sort_by(|left, right| {
        (&left.function_id, &left.call_graph_id, &left.call_node_id)
            .cmp(&(&right.function_id, &right.call_graph_id, &right.call_node_id))
    });
    report
}

fn rejection_reason(
    ir: &VisualIr,
    graph: &IrGraph,
    function_id: &str,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
    budget: &mut usize,
) -> Result<(), String> {
    let function = ir.functions.iter().find(|function| function.id == function_id)
        .ok_or_else(|| "Function IR отсутствует".to_string())?;
    // Pure ABI не является обязательным условием для inlining:
    // Impure-функция также безопасна, если анализ доказал отсутствие side effects.
    if cross_graph.side_effecting_function_ids.iter().any(|id| id == function_id) {
        return Err("обнаружены прямые или транзитивные side effects".to_string());
    }
    if cross_graph.components.iter().any(|component| {
        component.recursive && component.function_ids.iter().any(|id| id == function_id)
    }) {
        return Err("функция входит в рекурсивную SCC".to_string());
    }
    if function.inputs.iter().any(|pin| !is_scalar(pin.data_type))
        || function.outputs.len() != 1
        || !is_scalar(function.outputs[0].data_type)
    {
        return Err("разрешены только scalar inputs и ровно один scalar output".to_string());
    }
    if !function.local_variables.is_empty() {
        return Err("локальные переменные пока не поддерживаются безопасным inlining".to_string());
    }
    if graph.operations.len() > config.max_inline_operations {
        return Err("тело функции превышает лимит inline operations".to_string());
    }
    for operation in &graph.operations {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан общий бюджет inlining analysis".to_string()); }
        if matches!(&operation.opcode, IrOpcode::FunctionCall { .. }) {
            return Err("Function Graph содержит nested FunctionCall; вызывающая функция будет повторно проверена после bottom-up раунда".to_string());
        }
        if !is_inline_opcode(&operation.opcode) {
            return Err(format!("операция '{}' пока не поддерживается", operation.title));
        }
    }
    for expression in &graph.expressions.expressions {
        *budget = budget.saturating_sub(1);
        if *budget == 0 { return Err("исчерпан общий бюджет inlining analysis".to_string()); }
        match &expression.kind {
            IrExpressionKind::EntryParameter { function_id: owner, .. }
                if owner == function_id => {}
            IrExpressionKind::Constant { opcode, .. } if is_inline_opcode(opcode) => {}
            IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { .. },
                ..
            } => {
                return Err("Expression IR содержит nested FunctionCall; вызывающая функция будет повторно проверена после bottom-up раунда".to_string());
            }
            IrExpressionKind::Operation { opcode, .. } if is_inline_opcode(opcode) => {}
            _ => return Err("Expression IR содержит состояние или неподдерживаемый opcode".to_string()),
        }
    }
    has_inlineable_cfg(graph, budget).map_err(str::to_string)
}

/// Строит детерминированный список потенциально встраиваемых функций.
/// Не изменяет IR: пока не реализованы безопасное CFG cloning и SourceMap remapping.
pub fn analyze_function_inlining(
    ir: &VisualIr,
    cross_graph: &CrossGraphOptimizationReport,
    config: FunctionInliningConfig,
) -> FunctionInliningReport {
    let mut report = FunctionInliningReport {
        functions_analyzed: ir.functions.len(),
        max_inlining_rounds: config.max_inlining_rounds,
        max_total_inlined_calls: config.max_total_inlined_calls,
        max_total_inlined_operations: config.max_total_inlined_operations,
        max_total_inlined_expressions: config.max_total_inlined_expressions,
        max_total_inlined_data_edges: config.max_total_inlined_data_edges,
        ..FunctionInliningReport::default()
    };
    let mut budget = config.max_work_items;
    let call_sites_by_function = match collect_call_sites(ir, &mut budget) {
        Ok(sites) => sites,
        Err(()) => {
            report.budget_exhausted = true;
            return report;
        }
    };
    let mut reserved_by_graph = BTreeMap::<String, BTreeSet<String>>::new();
    for graph in &ir.graphs {
        let reserved = reserved_by_graph.entry(graph.id.clone()).or_default();
        reserved.extend(graph.operations.iter().map(|operation| operation.source_node_id.clone()));
        reserved.extend(graph.control_flow.blocks.iter().map(|block| block.id.node_id.clone()));
        reserved.extend(graph.expressions.expressions.iter().map(|expression| expression.id.node_id.clone()));
    }

    for function in &ir.functions {
        if budget == 0 {
            report.budget_exhausted = true;
            break;
        }
        let graph_id = format!("function:{}", function.id);
        let Some(graph) = ir.graphs.iter().find(|graph| {
            graph.id == graph_id
                && matches!(&graph.kind, IrGraphKind::Function { function_id } if function_id == &function.id)
        }) else {
            report.rejected_candidates += 1;
            report.candidates += 1;
            report.candidates_detail.push(FunctionInliningCandidate {
                function_id: function.id.clone(),
                graph_id,
                call_sites: 0,
                operation_count: 0,
                expression_count: 0,
                eligible: false,
                reason: "Function Graph отсутствует или имеет несовпадающий owner".to_string(),
                planned_sites: Vec::new(),
            });
            continue;
        };

        let function_call_sites = call_sites_by_function.get(&function.id)
            .cloned()
            .unwrap_or_default();
        let call_sites = function_call_sites.len();
        report.call_sites_analyzed = report.call_sites_analyzed.saturating_add(call_sites);

        let reason = if cross_graph.analysis_budget_exhausted
            || cross_graph.conservative_fallback
        {
            Err("межграфовый анализ не дал полного доказательства безопасности".to_string())
        } else if call_sites == 0 {
            Err("нет разрешённых call sites".to_string())
        } else if call_sites > config.max_call_sites_per_function {
            Err("количество call sites превышает лимит".to_string())
        } else {
            rejection_reason(ir, graph, &function.id, cross_graph, config, &mut budget)
        };

        let eligible = reason.is_ok();
        if eligible { report.eligible_candidates += 1; }
        else { report.rejected_candidates += 1; }
        report.candidates += 1;
        let mut planned_sites = Vec::new();
        if eligible {
            for call_site in &function_call_sites {
                let reserved = reserved_by_graph.entry(call_site.graph_id.clone()).or_default();
                match build_site_plan(graph, &call_site.graph_id, call_site, reserved, &mut budget) {
                    Ok(plan) => planned_sites.push(plan),
                    Err(()) => {
                        report.budget_exhausted = true;
                        break;
                    }
                }
            }
        }
        report.work_items = config.max_work_items.saturating_sub(budget);
        report.candidates_detail.push(FunctionInliningCandidate {
            function_id: function.id.clone(),
            graph_id,
            call_sites,
            operation_count: graph.operations.len(),
            expression_count: graph.expressions.expressions.len(),
            eligible: eligible && !report.budget_exhausted,
            reason: if report.budget_exhausted {
                "исчерпан бюджет подготовки remapping plan".to_string()
            } else {
                reason.err().unwrap_or_else(|| {
                    "Pure scalar acyclic CFG; no recursion, side effects, locals or unknown operations".to_string()
                })
            },
            planned_sites,
        });
    }

    report.work_items = config.max_work_items.saturating_sub(budget);
    report.candidates_detail.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::compiler::ir::{
        IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrEdge, IrEdgeKind,
        IrFunction, IrPin, IrPinDirection, IrGraph, IrGraphKind, IrType,
    };

    fn fixture() -> (VisualIr, CrossGraphOptimizationReport) {
        let function_id = "fn_add".to_string();
        let graph_id = format!("function:{function_id}");
        let entry = IrBlockId { graph_id: graph_id.clone(), node_id: "entry".to_string() };
        let ret = IrBlockId { graph_id: graph_id.clone(), node_id: "return".to_string() };
        let ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Inlining test".to_string(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: vec![IrFunction {
                id: function_id.clone(),
                name: "Add".to_string(),
                pure: true,
                inputs: vec![
                    IrPin { id: "a".to_string(), name: "a".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "b".to_string(), name: "b".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                ],
                outputs: vec![IrPin { id: "result".to_string(), name: "result".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,}],
                local_variables: Vec::new(),
            }],
            graphs: vec![
                IrGraph {
                    id: graph_id.clone(),
                    kind: IrGraphKind::Function { function_id: function_id.clone() },
                    operations: vec![
                        crate::visual::compiler::ir::IrOperation {
                            id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "entry".to_string(), ordinal: 0 },
                            source_node_id: "entry".to_string(),
                            opcode: IrOpcode::Entry,
                            title: "Entry".to_string(),
                            // Сначала Exec Then, затем параметры функции — как требует Visual IR contract.
                            pins: vec![
                                IrPin { id: "then".to_string(), name: "Then".to_string(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                                    container_kind: None,
                                    structure_id: None,},
                                IrPin { id: "a".to_string(), name: "a".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                                    container_kind: None,
                                    structure_id: None,},
                                IrPin { id: "b".to_string(), name: "b".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                                    container_kind: None,
                                    structure_id: None,},
                            ],
                            data_inputs: Vec::new(),
                            pin_values: Default::default(), variable_id: None, function_id: None,
                        },
                        crate::visual::compiler::ir::IrOperation {
                            id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "return".to_string(), ordinal: 0 },
                            source_node_id: "return".to_string(),
                            opcode: IrOpcode::Return,
                            title: "Return".to_string(),
                            // Exec In должен предшествовать выходным значениям функции.
                            pins: vec![
                                IrPin { id: "in".to_string(), name: "In".to_string(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                                    container_kind: None,
                                    structure_id: None,},
                                IrPin { id: "result".to_string(), name: "result".to_string(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                                    container_kind: None,
                                    structure_id: None,},
                            ],
                            data_inputs: Vec::new(),
                            pin_values: Default::default(), variable_id: None, function_id: None,
                        },
                    ],
                    edges: vec![IrEdge {
                        id: "entry-return".to_string(),
                        from_node: "entry".to_string(),
                        from_pin: "then".to_string(),
                        to_node: "return".to_string(),
                        to_pin: "in".to_string(),
                        kind: IrEdgeKind::Execution,
                    }],
                    expressions: Default::default(),
                    control_flow: IrControlFlowGraph {
                        entry_blocks: vec![entry.clone()],
                        blocks: vec![
                            IrBasicBlock {
                                id: entry.clone(),
                                operation_id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "entry".to_string(), ordinal: 0 },
                                terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: ret.clone(), source_pin_id: "then".to_string(), target_pin_id: "in".to_string() } },
                            },
                            IrBasicBlock {
                                id: ret.clone(),
                                operation_id: crate::visual::compiler::ir::OperationId { graph_id: graph_id.clone(), node_id: "return".to_string(), ordinal: 0 },
                                terminator: IrTerminator::Return,
                            },
                        ],
                    },
                },
                IrGraph {
                    id: "eventGraph".to_string(),
                    kind: IrGraphKind::Event,
                    operations: vec![crate::visual::compiler::ir::IrOperation {
                        id: crate::visual::compiler::ir::OperationId { graph_id: "eventGraph".to_string(), node_id: "call_add".to_string(), ordinal: 0 },
                        source_node_id: "call_add".to_string(),
                        opcode: IrOpcode::FunctionCall { function_id: Some(function_id.clone()), symbol: "Add".to_string() },
                        title: "Add".to_string(),
                        pins: Vec::new(), data_inputs: Vec::new(),
                        pin_values: Default::default(), variable_id: None, function_id: Some(function_id.clone()),
                    }],
                    edges: Vec::new(), expressions: Default::default(),
                    control_flow: Default::default(),
                },
            ],
        };
        (ir, CrossGraphOptimizationReport::default())
    }

    #[test]
    fn approves_only_pure_scalar_linear_non_recursive_function() {
        let (ir, cross_graph) = fixture();
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.candidates, 1);
        assert_eq!(report.eligible_candidates, 1);
        assert!(report.candidates_detail[0].eligible);
    }

    #[test]
    fn deduplicates_call_sites_mirrored_in_operations_and_expressions() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionKind, IrExpressionOperand, IrValueId,
        };

        let (mut ir, cross_graph) = fixture();
        ir.graphs[1].expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "call_add".to_string(),
                pin_id: "return".to_string(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall {
                    function_id: Some("fn_add".to_string()),
                    symbol: "Add".to_string(),
                },
                operands: vec![
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "2".into() },
                ],
            },
        });

        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.candidates_detail[0].call_sites, 1);
    }

    #[test]
    fn plans_deterministic_unique_operation_block_and_value_ids_per_call_site() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionKind, IrPin, IrPinDirection, IrValueId,
        };

        let (mut ir, cross_graph) = fixture();
        let function_graph = &mut ir.graphs[0];
        function_graph.operations[0].pins.push(IrPin {
            id: "result".into(), name: "result".into(),
            data_type: IrType::Integer, direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        function_graph.expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: function_graph.id.clone(),
                node_id: "entry".into(),
                pin_id: "result".into(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::EntryParameter {
                function_id: "fn_add".into(), parameter_name: "a".into(),
            },
        });

        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 1);
        let candidate = &report.candidates_detail[0];
        assert_eq!(candidate.planned_sites.len(), 1);
        let plan = &candidate.planned_sites[0];
        assert_eq!(plan.clone_graph_id, "eventGraph");
        assert_eq!(plan.operation_mappings.len(), 2);
        assert_eq!(plan.block_mappings.len(), 2);
        assert_eq!(plan.value_mappings.len(), 1);

        let cloned_ids = plan.operation_mappings.iter()
            .map(|mapping| mapping.cloned_id.clone())
            .chain(plan.block_mappings.iter().map(|mapping| mapping.cloned_id.clone()))
            .chain(plan.value_mappings.iter().map(|mapping| mapping.cloned_id.clone()))
            .collect::<BTreeSet<_>>();
        let total_ids = plan.operation_mappings.len()
            + plan.block_mappings.len()
            + plan.value_mappings.len();
        assert_eq!(cloned_ids.len(), total_ids);
        assert!(cloned_ids.iter().all(|id| id.starts_with("eventGraph::")));

        let repeated = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(candidate.planned_sites, repeated.candidates_detail[0].planned_sites);
    }

    fn materializable_add_fixture() -> (VisualIr, CrossGraphOptimizationReport) {
        use crate::visual::compiler::ir::{
            IrDataInput, IrDataInputSource, IrEdge, IrEdgeKind,
            IrExpression, IrExpressionKind, IrExpressionOperand, IrOperation, IrPin,
            IrPinDirection, IrValueId,
        };

        let function_id = "fn_add".to_string();
        let function_graph_id = "function:fn_add".to_string();
        let mut function_ir = IrFunction {
            id: function_id.clone(),
            name: "Add".to_string(),
            pure: true,
            inputs: vec![
                IrPin { id: "arg_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "arg_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
            ],
            outputs: vec![
                IrPin { id: "result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            local_variables: Vec::new(),
        };

        let entry = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "entry".into(), ordinal: 0 },
            source_node_id: "entry".into(),
            opcode: IrOpcode::Entry,
            title: "Entry".into(),
            pins: vec![
                // Exec-пин идёт первым, за ним — параметры сигнатуры.
                IrPin { id: "then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "entry_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "entry_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: Vec::new(),
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        let add = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "add".into(), ordinal: 0 },
            source_node_id: "add".into(),
            opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
            title: "Add".into(),
            pins: vec![
                IrPin { id: "left".into(), name: "left".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "right".into(), name: "right".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "sum".into(), name: "sum".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "left".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry".into(), source_pin_id: "entry_a".into() },
                },
                IrDataInput {
                    target_pin_id: "right".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry".into(), source_pin_id: "entry_b".into() },
                },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        let ret = IrOperation {
            id: OperationId { graph_id: function_graph_id.clone(), node_id: "return".into(), ordinal: 0 },
            source_node_id: "return".into(),
            opcode: IrOpcode::Return,
            title: "Return".into(),
            pins: vec![
                // Exec-пин Return располагается перед возвращаемыми значениями.
                IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "return_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "return_result".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "add".into(), source_pin_id: "sum".into() },
                },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };

        let entry_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "entry".into() };
        let add_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "add".into() };
        let return_id = IrBlockId { graph_id: function_graph_id.clone(), node_id: "return".into() };
        let function_graph = IrGraph {
            id: function_graph_id.clone(),
            kind: IrGraphKind::Function { function_id: function_id.clone() },
            operations: vec![entry, add, ret],
            edges: vec![
                IrEdge { id: "entry-return".into(), from_node: "entry".into(), from_pin: "then".into(), to_node: "return".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
                IrEdge { id: "entry-add-a".into(), from_node: "entry".into(), from_pin: "entry_a".into(), to_node: "add".into(), to_pin: "left".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "entry-add-b".into(), from_node: "entry".into(), from_pin: "entry_b".into(), to_node: "add".into(), to_pin: "right".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "add-return".into(), from_node: "add".into(), from_pin: "sum".into(), to_node: "return".into(), to_pin: "return_result".into(), kind: IrEdgeKind::Data },
            ],
            expressions: super::super::ir::IrExpressionGraph {
                expressions: vec![
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_a".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "a".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_b".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "b".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: function_graph_id.clone(), node_id: "add".into(), pin_id: "sum".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::Operation {
                            opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
                            operands: vec![
                                IrExpressionOperand::Value(IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_a".into() }),
                                IrExpressionOperand::Value(IrValueId { graph_id: function_graph_id.clone(), node_id: "entry".into(), pin_id: "entry_b".into() }),
                            ],
                        },
                    },
                ],
            },
            control_flow: IrControlFlowGraph {
                entry_blocks: vec![entry_id.clone()],
                blocks: vec![
                    IrBasicBlock {
                        id: entry_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "entry".into(), ordinal: 0 },
                        terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: return_id.clone(), source_pin_id: "then".into(), target_pin_id: "in".into() } },
                    },
                    IrBasicBlock {
                        id: add_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "add".into(), ordinal: 0 },
                        terminator: IrTerminator::Exit,
                    },
                    IrBasicBlock {
                        id: return_id.clone(),
                        operation_id: OperationId { graph_id: function_graph_id.clone(), node_id: "return".into(), ordinal: 0 },
                        terminator: IrTerminator::Return,
                    },
                ],
            },
        };

        let caller_operation = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "call_add".into(), ordinal: 0 },
            source_node_id: "call_add".into(),
            opcode: IrOpcode::FunctionCall { function_id: Some(function_id.clone()), symbol: "Add".into() },
            title: "Add".into(),
            pins: vec![
                IrPin { id: "call_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "call_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "call_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput { target_pin_id: "call_a".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "19".into() } },
                IrDataInput { target_pin_id: "call_b".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "23".into() } },
            ],
            pin_values: Default::default(),
            variable_id: None,
            function_id: Some(function_id.clone()),
        };
        let caller_graph = IrGraph {
            id: "eventGraph".into(),
            kind: IrGraphKind::Event,
            operations: vec![caller_operation],
            edges: Vec::new(),
            expressions: Default::default(),
            control_flow: Default::default(),
        };

        function_ir.pure = true;
        let ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Function inline clone".into(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: vec![function_ir],
            graphs: vec![function_graph, caller_graph],
        };
        (ir, CrossGraphOptimizationReport::default())
    }

    #[test]
    fn materializes_deep_clone_with_parameter_substitution_and_remapped_cfg() {
        let (ir, cross_graph) = materializable_add_fixture();
        let eligibility = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        let candidate = &eligibility.candidates_detail[0];
        assert!(candidate.eligible, "Candidate rejected: {}", candidate.reason);
        assert_eq!(candidate.planned_sites.len(), 1);

        let cloned = materialize_function_inline_clone(
            &ir,
            "fn_add",
            &candidate.planned_sites[0],
            &cross_graph,
            FunctionInliningConfig::default(),
        ).expect("Deep clone должен успешно материализоваться");

        assert_eq!(cloned.operations.len(), 3);
        assert_eq!(cloned.edges.len(), 4);
        assert_eq!(cloned.blocks.len(), 3);
        assert_eq!(cloned.entry_blocks.len(), 1);
        assert_eq!(cloned.return_blocks.len(), 1);
        assert_eq!(cloned.expressions.len(), 1);
        assert_eq!(cloned.source_mappings.len(), 3);

        let add_operation = cloned.operations.iter()
            .find(|operation| matches!(&operation.opcode, IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add)))
            .expect("Cloned Add operation должен существовать");
        assert_eq!(add_operation.data_inputs.len(), 2);
        assert!(add_operation.data_inputs.iter().all(|input| {
            matches!(&input.source, IrDataInputSource::Literal { .. })
        }));
        assert_eq!(add_operation.data_inputs[0].source, IrDataInputSource::Literal { value: "19".into() });
        assert_eq!(add_operation.data_inputs[1].source, IrDataInputSource::Literal { value: "23".into() });

        let expression = &cloned.expressions[0];
        assert!(matches!(
            &expression.kind,
            IrExpressionKind::Operation { operands, .. }
                if operands == &vec![
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "19".into() },
                    IrExpressionOperand::Literal { data_type: IrType::Integer, value: "23".into() },
                ]
        ));

        let return_value = cloned.return_value.as_ref().expect("Function должен вернуть expression");
        assert!(matches!(return_value, IrExpressionOperand::Value(value)
            if value.graph_id == "eventGraph"
                && value.node_id.starts_with("__se_inline_")
                && value.node_id.contains("_op_")));

        assert!(cloned.blocks.iter().all(|block| block.id.graph_id == "eventGraph"));
        assert!(cloned.blocks.iter().all(|block| {
            block.id.node_id == block.operation_id.node_id
        }), "CFG Block ID должен совпадать с owning Operation node ID");
        assert!(cloned.blocks.iter().all(|block| block.operation_id.graph_id == "eventGraph"));
        assert!(cloned.expressions.iter().all(|value| value.id.graph_id == "eventGraph"));
        assert!(cloned.expressions.iter().all(|expression| {
            cloned.operations.iter().any(|operation| {
                operation.source_node_id == expression.id.node_id
            })
        }), "Expression Value ID должен принадлежать клонированной Operation");
        assert!(cloned.operations.iter().all(|operation| operation.id.graph_id == "eventGraph"));
        assert!(cloned.edges.iter().all(|edge| edge.id.starts_with("__se_inline_")));
    }

    #[test]
    fn rejects_stale_inline_plan_when_function_body_changes() {
        let (mut ir, cross_graph) = materializable_add_fixture();
        let eligibility = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        let plan = eligibility.candidates_detail[0].planned_sites[0].clone();
        ir.graphs[0].operations.pop();

        let error = materialize_function_inline_clone(
            &ir, "fn_add", &plan, &cross_graph, FunctionInliningConfig::default()
        ).expect_err("Устаревший plan должен отклоняться");
        assert!(error.contains("Function Graph") || error.contains("CFG"));
    }

    fn multi_call_site_apply_fixture(
        call_count: usize,
    ) -> (VisualIr, CrossGraphOptimizationReport, SourceMap) {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget,
            IrControlFlowGraph, IrDataInput, IrDataInputSource, IrEdge, IrEdgeKind,
            IrExpression, IrExpressionKind, IrExpressionOperand, IrOperation, IrPin,
            IrPinDirection, IrValueId,
        };
        use crate::visual::compiler::source_map::SourceOrigin;

        let (mut ir, cross_graph) = materializable_add_fixture();

        // Этот fixture моделирует Exec-вызовы функции с CFG.
        // Для такого ABI функция должна быть Impure, даже если её тело выполняет чистые вычисления.
        let function = ir.functions.iter_mut()
            .find(|function| function.id == "fn_add")
            .expect("Function fn_add должен существовать");
        function.pure = false;

        let caller = &mut ir.graphs[1];
        caller.operations.clear();
        caller.edges.clear();
        caller.expressions.expressions.clear();

        let event_id = IrBlockId {
            graph_id: "eventGraph".into(),
            node_id: "event".into(),
        };
        let event = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "event".into(), ordinal: 0 },
            source_node_id: "event".into(),
            opcode: IrOpcode::Event { kind: "event_connect".into() },
            title: "OnPlayerConnect".into(),
            pins: vec![IrPin {
                id: "event_then".into(),
                name: "Then".into(),
                data_type: IrType::Execution,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,}],
            data_inputs: Vec::new(),
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        caller.operations.push(event);
        let mut blocks = vec![IrBasicBlock {
            id: event_id.clone(),
            operation_id: caller.operations[0].id.clone(),
            terminator: if call_count == 0 {
                IrTerminator::Exit
            } else {
                IrTerminator::Jump {
                    target: IrBlockTarget {
                        block_id: IrBlockId {
                            graph_id: "eventGraph".into(),
                            node_id: "call_add_0".into(),
                        },
                        source_pin_id: "event_then".into(),
                    
                        target_pin_id: "in".to_string(),},
                }
            },
        }];
        let mut edges = Vec::new();
        if call_count > 0 {
            edges.push(IrEdge {
                id: "event-call-0".into(),
                from_node: "event".into(),
                from_pin: "event_then".into(),
                to_node: "call_add_0".into(),
                to_pin: "in".into(),
                kind: IrEdgeKind::Execution,
            });
        }

        for index in 0..call_count {
            let call_id = format!("call_add_{index}");
            let consumer_id = format!("consumer_{index}");
            let next_exec_node = if index + 1 == call_count {
                "after".to_string()
            } else {
                format!("call_add_{}", index + 1)
            };
            let call = IrOperation {
                id: OperationId { graph_id: "eventGraph".into(), node_id: call_id.clone(), ordinal: 0 },
                source_node_id: call_id.clone(),
                opcode: IrOpcode::FunctionCall {
                    function_id: Some("fn_add".into()),
                    symbol: "Add".into(),
                },
                title: "Add".into(),
                pins: vec![
                    // Порядок обязан соответствовать Function ABI: Exec In,
                    // параметры, Exec Then, затем возвращаемые значения.
                    IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "call_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "call_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "call_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                        container_kind: None,
                        structure_id: None,},
                ],
                data_inputs: vec![
                    IrDataInput { target_pin_id: "call_a".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: (10 + index).to_string() } },
                    IrDataInput { target_pin_id: "call_b".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "7".into() } },
                ],
                pin_values: Default::default(),
                variable_id: None,
                function_id: Some("fn_add".into()),
            };
            let call_block_id = IrBlockId {
                graph_id: "eventGraph".into(),
                node_id: call_id.clone(),
            };
            blocks.push(IrBasicBlock {
                id: call_block_id.clone(),
                operation_id: call.id.clone(),
                terminator: IrTerminator::Jump {
                    target: IrBlockTarget {
                        block_id: IrBlockId {
                            graph_id: "eventGraph".into(),
                            node_id: next_exec_node.clone(),
                        },
                        source_pin_id: if next_exec_node == "after" { "then".into() } else { "then".into() },
                    
                        target_pin_id: "in".to_string(),},
                },
            });
            edges.push(IrEdge {
                id: format!("{call_id}-next"),
                from_node: call_id.clone(),
                from_pin: "then".into(),
                to_node: next_exec_node.clone(),
                to_pin: if next_exec_node == "after" { "in".into() } else { "in".into() },
                kind: IrEdgeKind::Execution,
            });
            edges.push(IrEdge {
                id: format!("{call_id}-consumer"),
                from_node: call_id.clone(),
                from_pin: "call_result".into(),
                to_node: consumer_id.clone(),
                to_pin: "a".into(),
                kind: IrEdgeKind::Data,
            });

            let consumer = IrOperation {
                id: OperationId { graph_id: "eventGraph".into(), node_id: consumer_id.clone(), ordinal: 0 },
                source_node_id: consumer_id.clone(),
                opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
                title: "Consumer".into(),
                pins: vec![
                    IrPin { id: "a".into(), name: "A".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "b".into(), name: "B".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                        container_kind: None,
                        structure_id: None,},
                    IrPin { id: "result".into(), name: "Result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                        container_kind: None,
                        structure_id: None,},
                ],
                data_inputs: vec![
                    IrDataInput { target_pin_id: "a".into(), data_type: IrType::Integer, source: IrDataInputSource::Connection { source_node_id: call_id.clone(), source_pin_id: "call_result".into() } },
                    IrDataInput { target_pin_id: "b".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "1".into() } },
                ],
                pin_values: Default::default(),
                variable_id: None,
                function_id: None,
            };
            caller.operations.push(call.clone());
            caller.operations.push(consumer);
            blocks.push(IrBasicBlock {
                id: IrBlockId { graph_id: "eventGraph".into(), node_id: consumer_id.clone() },
                operation_id: caller.operations.last().expect("consumer inserted").id.clone(),
                terminator: IrTerminator::Exit,
            });
            caller.expressions.expressions.push(IrExpression {
                id: IrValueId { graph_id: "eventGraph".into(), node_id: call_id.clone(), pin_id: "call_result".into() },
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode: IrOpcode::FunctionCall { function_id: Some("fn_add".into()), symbol: "Add".into() },
                    operands: vec![
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: (10 + index).to_string() },
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: "7".into() },
                    ],
                },
            });
            caller.expressions.expressions.push(IrExpression {
                id: IrValueId { graph_id: "eventGraph".into(), node_id: consumer_id.clone(), pin_id: "result".into() },
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
                    operands: vec![
                        IrExpressionOperand::Value(IrValueId { graph_id: "eventGraph".into(), node_id: call_id, pin_id: "call_result".into() }),
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                    ],
                },
            });
        }

        let after = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "after".into(), ordinal: 0 },
            source_node_id: "after".into(),
            opcode: IrOpcode::Return,
            title: "Return".into(),
            pins: vec![IrPin {
                id: "in".into(), name: "In".into(),
                data_type: IrType::Execution, direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,}],
            data_inputs: Vec::new(),
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        caller.operations.push(after);
        blocks.push(IrBasicBlock {
            id: IrBlockId { graph_id: "eventGraph".into(), node_id: "after".into() },
            operation_id: caller.operations.last().expect("after inserted").id.clone(),
            terminator: IrTerminator::Return,
        });
        caller.edges = edges;
        caller.control_flow = IrControlFlowGraph {
            entry_blocks: vec![event_id],
            blocks,
        };

        // Каждая original operation получает свой проверенный SourceOrigin.
        let mut source_map = SourceMap::new();
        for graph in &ir.graphs {
            for operation in &graph.operations {
                source_map.insert(
                    operation.id.clone(),
                    SourceOrigin {
                        graph_id: graph.id.clone(),
                        node_id: operation.source_node_id.clone(),
                    },
                );
            }
        }

        (ir, cross_graph, source_map)
    }

    #[test]
    fn applies_safe_inlining_to_branching_exec_function_cfg() {
        let (mut ir, cross_graph, mut source_map) = branching_apply_fixture();
        let analysis = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        let candidate = analysis.candidates_detail.iter()
            .find(|candidate| candidate.function_id == "fn_add")
            .expect("Branching candidate должен существовать");
        assert!(candidate.eligible, "Branching function rejected: {}", candidate.reason);

        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        assert_eq!(report.inlined_calls, 1);
        assert_eq!(report.inlined_execution_edges, 2);
        assert_eq!(report.apply_failures, 0);

        let caller = ir.graphs.iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Caller graph");
        let cloned_branch = caller.operations.iter()
            .find(|operation| {
                operation.source_node_id.starts_with("__se_inline_")
                    && matches!(&operation.opcode, IrOpcode::Branch)
            })
            .expect("Cloned Branch operation");
        let branch_block = caller.control_flow.blocks.iter()
            .find(|block| block.id.node_id == cloned_branch.source_node_id)
            .expect("Cloned Branch CFG block");
        assert!(matches!(
            &branch_block.terminator,
            IrTerminator::Branch {
                then_target: Some(then_target),
                else_target: Some(else_target),
                ..
            } if then_target.block_id.node_id == "after"
                && else_target.block_id.node_id == "after"
                && then_target.source_pin_id == "true"
                && else_target.source_pin_id == "false"
        ));

        let event_block = caller.control_flow.blocks.iter()
            .find(|block| block.id.node_id == "event")
            .expect("Event block");
        assert!(matches!(
            &event_block.terminator,
            IrTerminator::Jump { target }
                if target.block_id.node_id == cloned_branch.source_node_id
        ));

        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("Branching inline result должен проходить Visual IR Validation");
    }

    #[test]
    fn incomplete_branch_target_is_never_inline_eligible() {
        let (mut ir, cross_graph, _) = branching_apply_fixture();
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:fn_add")
            .expect("Function graph");
        let branch_block = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == "branch")
            .expect("Branch block");
        let IrTerminator::Branch { else_target, .. } = &mut branch_block.terminator else {
            panic!("Branch block must contain Branch terminator");
        };
        *else_target = None;

        let report = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        let candidate = report.candidates_detail.iter()
            .find(|candidate| candidate.function_id == "fn_add")
            .expect("Function candidate");
        assert!(!candidate.eligible);
        assert!(candidate.reason.contains("Branch должен иметь оба target"));
    }

    #[test]
    fn execution_edge_growth_budget_preserves_branching_function_call() {
        let (mut ir, cross_graph, mut source_map) = branching_apply_fixture();
        let original_ir = ir.clone();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_execution_edges: 1,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 0);
        assert_eq!(report.inlined_execution_edges, 0);
        assert_eq!(report.budget_skipped_calls, 1);
        assert!(report.growth_budget_exhausted);
        assert!(report.budget_skip_details[0].reason.contains("Execution Edges"));
        assert_eq!(ir.graphs, original_ir.graphs);
    }

    #[test]
    fn applies_inline_clone_and_rewires_exec_data_cfg_and_source_map_atomically() {
        use crate::visual::compiler::ir::{
            IrDataInput, IrDataInputSource, IrExpression,
            IrExpressionKind, IrExpressionOperand, IrOperation, IrPin, IrPinDirection,
            IrValueId,
        };
        use crate::visual::compiler::source_map::SourceOrigin;

        let (mut ir, cross_graph) = materializable_add_fixture();
        {
            let function_graph = &mut ir.graphs[0];
            let entry_id = IrBlockId { graph_id: function_graph.id.clone(), node_id: "entry".into() };
            let add_id = IrBlockId { graph_id: function_graph.id.clone(), node_id: "add".into() };
            let return_id = IrBlockId { graph_id: function_graph.id.clone(), node_id: "return".into() };
            function_graph.edges = vec![
                IrEdge { id: "fn-exec".into(), from_node: "entry".into(), from_pin: "then".into(), to_node: "return".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
                IrEdge { id: "fn-a".into(), from_node: "entry".into(), from_pin: "entry_a".into(), to_node: "add".into(), to_pin: "left".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "fn-b".into(), from_node: "entry".into(), from_pin: "entry_b".into(), to_node: "add".into(), to_pin: "right".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "fn-return".into(), from_node: "add".into(), from_pin: "sum".into(), to_node: "return".into(), to_pin: "return_result".into(), kind: IrEdgeKind::Data },
            ];
            function_graph.control_flow.blocks = vec![
                IrBasicBlock {
                    id: entry_id.clone(), operation_id: function_graph.operations[0].id.clone(),
                    terminator: IrTerminator::Jump {
                        target: IrBlockTarget { block_id: return_id.clone(), source_pin_id: "then".into(), target_pin_id: "in".into() },
                    },
                },
                IrBasicBlock {
                    id: add_id, operation_id: function_graph.operations[1].id.clone(),
                    terminator: IrTerminator::Exit,
                },
                IrBasicBlock {
                    id: return_id, operation_id: function_graph.operations[2].id.clone(),
                    terminator: IrTerminator::Return,
                },
            ];
        }

        let caller = &mut ir.graphs[1];
        caller.operations[0].pins.extend([
            IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                container_kind: None,
                structure_id: None,},
            IrPin { id: "then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                container_kind: None,
                structure_id: None,},
        ]);
        let call = caller.operations[0].clone();
        let event = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "event".into(), ordinal: 0 },
            source_node_id: "event".into(), opcode: IrOpcode::Event { kind: "event_connect".into() },
            title: "Event".into(),
            pins: vec![IrPin { id: "event_then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                container_kind: None,
                structure_id: None,}],
            data_inputs: Vec::new(), pin_values: Default::default(), variable_id: None, function_id: None,
        };
        let after = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "after".into(), ordinal: 0 },
            source_node_id: "after".into(), opcode: IrOpcode::Return, title: "Return".into(),
            pins: vec![IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                container_kind: None,
                structure_id: None,}],
            data_inputs: Vec::new(), pin_values: Default::default(), variable_id: None, function_id: None,
        };
        let consumer = IrOperation {
            id: OperationId { graph_id: "eventGraph".into(), node_id: "consumer".into(), ordinal: 0 },
            source_node_id: "consumer".into(),
            opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add), title: "Consumer".into(),
            pins: vec![
                IrPin { id: "a".into(), name: "A".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "b".into(), name: "B".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "result".into(), name: "Result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput { target_pin_id: "a".into(), data_type: IrType::Integer, source: IrDataInputSource::Connection { source_node_id: "call_add".into(), source_pin_id: "call_result".into() } },
                IrDataInput { target_pin_id: "b".into(), data_type: IrType::Integer, source: IrDataInputSource::Literal { value: "1".into() } },
            ],
            pin_values: Default::default(), variable_id: None, function_id: None,
        };
        caller.operations = vec![event, call, after, consumer];
        caller.edges = vec![
            IrEdge { id: "event-call".into(), from_node: "event".into(), from_pin: "event_then".into(), to_node: "call_add".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
            IrEdge { id: "call-after".into(), from_node: "call_add".into(), from_pin: "then".into(), to_node: "after".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
            IrEdge { id: "call-consumer".into(), from_node: "call_add".into(), from_pin: "call_result".into(), to_node: "consumer".into(), to_pin: "a".into(), kind: IrEdgeKind::Data },
        ];
        caller.expressions.expressions = vec![
            IrExpression {
                id: IrValueId { graph_id: "eventGraph".into(), node_id: "call_add".into(), pin_id: "call_result".into() },
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode: IrOpcode::FunctionCall { function_id: Some("fn_add".into()), symbol: "Add".into() },
                    operands: vec![
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: "19".into() },
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: "23".into() },
                    ],
                },
            },
            IrExpression {
                id: IrValueId { graph_id: "eventGraph".into(), node_id: "consumer".into(), pin_id: "result".into() },
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode: IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add),
                    operands: vec![
                        IrExpressionOperand::Value(IrValueId { graph_id: "eventGraph".into(), node_id: "call_add".into(), pin_id: "call_result".into() }),
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: "1".into() },
                    ],
                },
            },
        ];
        let event_id = IrBlockId { graph_id: "eventGraph".into(), node_id: "event".into() };
        let call_id = IrBlockId { graph_id: "eventGraph".into(), node_id: "call_add".into() };
        let after_id = IrBlockId { graph_id: "eventGraph".into(), node_id: "after".into() };
        let consumer_id = IrBlockId { graph_id: "eventGraph".into(), node_id: "consumer".into() };
        caller.control_flow = IrControlFlowGraph {
            entry_blocks: vec![event_id.clone()],
            blocks: vec![
                IrBasicBlock { id: event_id, operation_id: caller.operations[0].id.clone(), terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: call_id.clone(), source_pin_id: "event_then".into(), target_pin_id: "in".into() } } },
                IrBasicBlock { id: call_id, operation_id: caller.operations[1].id.clone(), terminator: IrTerminator::Jump { target: IrBlockTarget { block_id: after_id.clone(), source_pin_id: "then".into(), target_pin_id: "in".into() } } },
                IrBasicBlock { id: after_id, operation_id: caller.operations[2].id.clone(), terminator: IrTerminator::Return },
                IrBasicBlock { id: consumer_id, operation_id: caller.operations[3].id.clone(), terminator: IrTerminator::Exit },
            ],
        };

        let eligibility = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        let candidate = &eligibility.candidates_detail[0];
        assert!(candidate.eligible, "Candidate rejected: {}", candidate.reason);
        let detached = materialize_function_inline_clone(
            &ir, "fn_add", &candidate.planned_sites[0], &cross_graph, FunctionInliningConfig::default()
        ).expect("Detached clone должен материализоваться");

        let mut source_map = SourceMap::new();
        for graph in &ir.graphs {
            for operation in &graph.operations {
                source_map.insert(
                    operation.id.clone(),
                    SourceOrigin { graph_id: graph.id.clone(), node_id: operation.source_node_id.clone() },
                );
            }
        }
        let report = apply_function_inline_clone(&mut ir, &mut source_map, &detached)
            .expect("Inline clone должен применяться атомарно");

        assert_eq!(report.cloned_operations, 1);
        assert_eq!(report.rewired_exec_predecessors, 1);
        assert_eq!(report.rewired_data_consumers, 1);
        let caller = ir.graphs.iter().find(|graph| graph.id == "eventGraph").expect("Caller graph");
        assert!(!caller.operations.iter().any(|operation| operation.source_node_id == "call_add"));
        assert_eq!(caller.operations.len(), 4);
        assert_eq!(caller.control_flow.blocks.len(), caller.operations.len());
        let event_block = caller.control_flow.blocks.iter().find(|block| block.id.node_id == "event").expect("Event block");
        assert!(matches!(&event_block.terminator, IrTerminator::Jump { target } if target.block_id.node_id == "after"));
        let consumer = caller.operations.iter().find(|operation| operation.source_node_id == "consumer").expect("Consumer");
        assert!(matches!(&consumer.data_inputs[0].source,
            IrDataInputSource::Connection { source_node_id, source_pin_id }
                if source_node_id.starts_with("__se_inline_") && source_pin_id == "sum"));
        let clone_operation = caller.operations.iter().find(|operation| operation.source_node_id.starts_with("__se_inline_")).expect("Cloned operation");
        let origin = source_map.get(&clone_operation.id).expect("Cloned SourceMap");
        assert_eq!(origin.graph_id, "function:fn_add");
        assert_eq!(origin.node_id, "add");
        super::super::validation::validate_ir_graph(caller).expect("Caller graph должен пройти IR Validation");
    }

    #[test]
    fn rejects_recursive_function_component() {
        let (ir, mut cross_graph) = fixture();
        cross_graph.components.push(super::super::cross_graph::CrossGraphComponent {
            function_ids: vec!["fn_add".to_string()],
            recursive: true,
        });
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 0);
        assert!(report.candidates_detail[0].reason.contains("рекурсивную SCC"));
    }

    #[test]
    fn rejects_unknown_call_graph_fallback() {
        let (ir, mut cross_graph) = fixture();
        cross_graph.conservative_fallback = true;
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig::default());
        assert_eq!(report.eligible_candidates, 0);
        assert!(report.candidates_detail[0].reason.contains("полного доказательства"));
    }

    #[test]
    fn stops_when_analysis_budget_is_exhausted() {
        let (ir, cross_graph) = fixture();
        let report = analyze_function_inlining(&ir, &cross_graph, FunctionInliningConfig {
            max_work_items: 1,
            ..FunctionInliningConfig::default()
        });
        assert!(report.budget_exhausted);
        assert_eq!(report.eligible_candidates, 0);
    }
    fn nested_call_apply_fixture() -> (VisualIr, CrossGraphOptimizationReport, SourceMap) {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph,
            IrDataInput, IrDataInputSource, IrEdge, IrEdgeKind,
            IrExpression, IrExpressionKind, IrExpressionOperand, IrFunction,
            IrGraph, IrGraphKind, IrOperation, IrPin, IrPinDirection, IrType,
            IrValueId, OperationId, IrOpcode,
        };
        use crate::visual::compiler::source_map::SourceOrigin;

        let (mut ir, _, mut source_map) = multi_call_site_apply_fixture(1);
        let event_graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph");
        let root_call = event_graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "call_add_0")
            .expect("Root FunctionCall");
        root_call.opcode = IrOpcode::FunctionCall {
            function_id: Some("fn_parent".into()),
            symbol: "Parent".into(),
        };
        root_call.function_id = Some("fn_parent".into());
        root_call.title = "Parent".into();

        let root_expression = event_graph.expressions.expressions.iter_mut()
            .find(|expression| {
                expression.id.node_id == "call_add_0"
                    && expression.id.pin_id == "call_result"
            })
            .expect("Root FunctionCall Expression");
        let IrExpressionKind::Operation { opcode, .. } = &mut root_expression.kind else {
            panic!("Root call expression must be an operation");
        };
        *opcode = IrOpcode::FunctionCall {
            function_id: Some("fn_parent".into()),
            symbol: "Parent".into(),
        };

        let function_id = "fn_parent".to_string();
        let graph_id = "function:fn_parent".to_string();
        let function = IrFunction {
            id: function_id.clone(),
            name: "Parent".into(),
            pure: true,
            inputs: vec![
                IrPin { id: "arg_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "arg_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
            ],
            outputs: vec![
                IrPin { id: "result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            local_variables: Vec::new(),
        };
        let entry = IrOperation {
            id: OperationId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), ordinal: 0 },
            source_node_id: "entry_parent".into(),
            opcode: IrOpcode::Entry,
            title: "Entry".into(),
            pins: vec![
                // Exec-пин идёт первым, за ним — параметры сигнатуры.
                IrPin { id: "then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "entry_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "entry_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: Vec::new(),
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };
        let nested_call = IrOperation {
            id: OperationId { graph_id: graph_id.clone(), node_id: "nested_add".into(), ordinal: 0 },
            source_node_id: "nested_add".into(),
            opcode: IrOpcode::FunctionCall { function_id: Some("fn_add".into()), symbol: "Add".into() },
            title: "Add".into(),
            pins: vec![
                IrPin { id: "call_a".into(), name: "a".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "call_b".into(), name: "b".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "call_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "then".into(), name: "Then".into(), data_type: IrType::Execution, direction: IrPinDirection::Output, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "call_a".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry_parent".into(), source_pin_id: "entry_a".into() },
                },
                IrDataInput {
                    target_pin_id: "call_b".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "entry_parent".into(), source_pin_id: "entry_b".into() },
                },
            ],
            pin_values: Default::default(), variable_id: None, function_id: Some("fn_add".into()),
        };
        let ret = IrOperation {
            id: OperationId { graph_id: graph_id.clone(), node_id: "return_parent".into(), ordinal: 0 },
            source_node_id: "return_parent".into(),
            opcode: IrOpcode::Return,
            title: "Return".into(),
            pins: vec![
                // Exec-пин Return располагается перед возвращаемыми значениями.
                IrPin { id: "in".into(), name: "In".into(), data_type: IrType::Execution, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
                IrPin { id: "return_result".into(), name: "result".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                    container_kind: None,
                    structure_id: None,},
            ],
            data_inputs: vec![
                IrDataInput {
                    target_pin_id: "return_result".into(), data_type: IrType::Integer,
                    source: IrDataInputSource::Connection { source_node_id: "nested_add".into(), source_pin_id: "call_result".into() },
                },
            ],
            pin_values: Default::default(), variable_id: None, function_id: None,
        };

        let entry_id = IrBlockId { graph_id: graph_id.clone(), node_id: "entry_parent".into() };
        let nested_id = IrBlockId { graph_id: graph_id.clone(), node_id: "nested_add".into() };
        let return_id = IrBlockId { graph_id: graph_id.clone(), node_id: "return_parent".into() };
        let parent_graph = IrGraph {
            id: graph_id.clone(),
            kind: IrGraphKind::Function { function_id: function_id.clone() },
            operations: vec![entry, nested_call, ret],
            edges: vec![
                IrEdge { id: "parent-exec-entry-call".into(), from_node: "entry_parent".into(), from_pin: "then".into(), to_node: "nested_add".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
                IrEdge { id: "parent-exec-call-return".into(), from_node: "nested_add".into(), from_pin: "then".into(), to_node: "return_parent".into(), to_pin: "in".into(), kind: IrEdgeKind::Execution },
                IrEdge { id: "parent-data-a".into(), from_node: "entry_parent".into(), from_pin: "entry_a".into(), to_node: "nested_add".into(), to_pin: "call_a".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "parent-data-b".into(), from_node: "entry_parent".into(), from_pin: "entry_b".into(), to_node: "nested_add".into(), to_pin: "call_b".into(), kind: IrEdgeKind::Data },
                IrEdge { id: "parent-data-return".into(), from_node: "nested_add".into(), from_pin: "call_result".into(), to_node: "return_parent".into(), to_pin: "return_result".into(), kind: IrEdgeKind::Data },
            ],
            expressions: super::super::ir::IrExpressionGraph {
                expressions: vec![
                    IrExpression {
                        id: IrValueId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), pin_id: "entry_a".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "a".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), pin_id: "entry_b".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::EntryParameter { function_id: function_id.clone(), parameter_name: "b".into() },
                    },
                    IrExpression {
                        id: IrValueId { graph_id: graph_id.clone(), node_id: "nested_add".into(), pin_id: "call_result".into() },
                        data_type: IrType::Integer,
                        kind: IrExpressionKind::Operation {
                            opcode: IrOpcode::FunctionCall { function_id: Some("fn_add".into()), symbol: "Add".into() },
                            operands: vec![
                                IrExpressionOperand::Value(IrValueId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), pin_id: "entry_a".into() }),
                                IrExpressionOperand::Value(IrValueId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), pin_id: "entry_b".into() }),
                            ],
                        },
                    },
                ],
            },
            control_flow: IrControlFlowGraph {
                entry_blocks: vec![entry_id.clone()],
                blocks: vec![
                    IrBasicBlock {
                        id: entry_id,
                        operation_id: OperationId { graph_id: graph_id.clone(), node_id: "entry_parent".into(), ordinal: 0 },
                        terminator: IrTerminator::Jump {
                            target: IrBlockTarget { block_id: nested_id.clone(), source_pin_id: "then".into(), target_pin_id: "in".into() },
                        },
                    },
                    IrBasicBlock {
                        id: nested_id,
                        operation_id: OperationId { graph_id: graph_id.clone(), node_id: "nested_add".into(), ordinal: 0 },
                        terminator: IrTerminator::Jump {
                            target: IrBlockTarget { block_id: return_id.clone(), source_pin_id: "then".into(), target_pin_id: "in".into() },
                        },
                    },
                    IrBasicBlock {
                        id: return_id,
                        operation_id: OperationId { graph_id: graph_id.clone(), node_id: "return_parent".into(), ordinal: 0 },
                        terminator: IrTerminator::Return,
                    },
                ],
            },
        };

        ir.functions.push(function);
        ir.graphs.push(parent_graph);
        let parent_graph = ir.graphs.iter().find(|graph| graph.id == graph_id)
            .expect("Parent Function Graph");
        for operation in &parent_graph.operations {
            source_map.insert(
                operation.id.clone(),
                SourceOrigin {
                    graph_id: graph_id.clone(),
                    node_id: operation.source_node_id.clone(),
                },
            );
        }

        let cross_graph = super::super::cross_graph::run_cross_graph_optimization(&mut ir);
        (ir, cross_graph, source_map)
    }

    fn branching_apply_fixture() -> (VisualIr, CrossGraphOptimizationReport, SourceMap) {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource,
            IrEdge, IrEdgeKind, IrOpcode, IrPin, IrPinDirection, IrTerminator, IrType,
        };
        use crate::visual::compiler::source_map::SourceOrigin;

        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(1);
        let function_graph_index = ir.graphs.iter()
            .position(|graph| graph.id == "function:fn_add")
            .expect("Function Graph");
        let graph_id = "function:fn_add".to_string();

        {
            let graph = &mut ir.graphs[function_graph_index];
            let entry = graph.operations.iter()
                .find(|operation| matches!(&operation.opcode, IrOpcode::Entry))
                .expect("Entry operation")
                .clone();
            let add = graph.operations.iter()
                .find(|operation| operation.source_node_id == "add")
                .expect("Data operation")
                .clone();
            let ret = graph.operations.iter()
                .find(|operation| matches!(&operation.opcode, IrOpcode::Return))
                .expect("Return operation")
                .clone();

            let branch = IrOperation {
                id: OperationId {
                    graph_id: graph_id.clone(),
                    node_id: "branch".into(),
                    ordinal: 0,
                },
                source_node_id: "branch".into(),
                opcode: IrOpcode::Branch,
                title: "Branch".into(),
                pins: vec![
                    IrPin {
                        id: "in".into(),
                        name: "In".into(),
                        data_type: IrType::Execution,
                        direction: IrPinDirection::Input,
                    
                        container_kind: None,
                        structure_id: None,},
                    IrPin {
                        id: "condition".into(),
                        name: "Condition".into(),
                        data_type: IrType::Boolean,
                        direction: IrPinDirection::Input,
                    
                        container_kind: None,
                        structure_id: None,},
                    IrPin {
                        id: "true".into(),
                        name: "True".into(),
                        data_type: IrType::Execution,
                        direction: IrPinDirection::Output,
                    
                        container_kind: None,
                        structure_id: None,},
                    IrPin {
                        id: "false".into(),
                        name: "False".into(),
                        data_type: IrType::Execution,
                        direction: IrPinDirection::Output,
                    
                        container_kind: None,
                        structure_id: None,},
                ],
                data_inputs: vec![IrDataInput {
                    target_pin_id: "condition".into(),
                    data_type: IrType::Boolean,
                    source: IrDataInputSource::Literal { value: "true".into() },
                }],
                pin_values: Default::default(),
                variable_id: None,
                function_id: None,
            };

            graph.operations.push(branch.clone());
            graph.edges.retain(|edge| edge.kind != IrEdgeKind::Execution);
            graph.edges.extend([
                IrEdge {
                    id: "entry-branch".into(),
                    from_node: entry.source_node_id.clone(),
                    from_pin: "then".into(),
                    to_node: "branch".into(),
                    to_pin: "in".into(),
                    kind: IrEdgeKind::Execution,
                },
                IrEdge {
                    id: "branch-true-return".into(),
                    from_node: "branch".into(),
                    from_pin: "true".into(),
                    to_node: ret.source_node_id.clone(),
                    to_pin: "in".into(),
                    kind: IrEdgeKind::Execution,
                },
                IrEdge {
                    id: "branch-false-return".into(),
                    from_node: "branch".into(),
                    from_pin: "false".into(),
                    to_node: ret.source_node_id.clone(),
                    to_pin: "in".into(),
                    kind: IrEdgeKind::Execution,
                },
            ]);

            let entry_id = IrBlockId {
                graph_id: graph_id.clone(),
                node_id: entry.source_node_id.clone(),
            };
            let branch_id = IrBlockId {
                graph_id: graph_id.clone(),
                node_id: "branch".into(),
            };
            let add_id = IrBlockId {
                graph_id: graph_id.clone(),
                node_id: add.source_node_id.clone(),
            };
            let return_id = IrBlockId {
                graph_id: graph_id.clone(),
                node_id: ret.source_node_id.clone(),
            };
            graph.control_flow.blocks = vec![
                IrBasicBlock {
                    id: entry_id.clone(),
                    operation_id: entry.id.clone(),
                    terminator: IrTerminator::Jump {
                        target: IrBlockTarget {
                            block_id: branch_id.clone(),
                            source_pin_id: "then".into(),
                        
                            target_pin_id: "in".to_string(),},
                    },
                },
                IrBasicBlock {
                    id: branch_id,
                    operation_id: branch.id.clone(),
                    terminator: IrTerminator::Branch {
                        condition: IrExpressionOperand::Literal {
                            data_type: IrType::Boolean,
                            value: "true".into(),
                        },
                        then_target: Some(IrBlockTarget {
                            block_id: return_id.clone(),
                            source_pin_id: "true".into(),
                        
                            target_pin_id: "in".to_string(),}),
                        else_target: Some(IrBlockTarget {
                            block_id: return_id.clone(),
                            source_pin_id: "false".into(),
                        
                            target_pin_id: "in".to_string(),}),
                    },
                },
                IrBasicBlock {
                    id: add_id,
                    operation_id: add.id.clone(),
                    terminator: IrTerminator::Exit,
                },
                IrBasicBlock {
                    id: return_id,
                    operation_id: ret.id.clone(),
                    terminator: IrTerminator::Return,
                },
            ];
            source_map.insert(
                branch.id.clone(),
                SourceOrigin {
                    graph_id: graph_id.clone(),
                    node_id: "branch".into(),
                },
            );
        }

        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("Branch fixture должен проходить Visual IR Validation");
        (ir, cross_graph, source_map)
    }

    fn sequence_apply_fixture() -> (VisualIr, CrossGraphOptimizationReport, SourceMap) {
        use crate::visual::compiler::ir::{
            IrBlockId, IrBlockTarget, IrEdgeKind, IrOpcode, IrPin, IrPinDirection,
            IrTerminator, IrType,
        };

        let (mut ir, cross_graph, source_map) = branching_apply_fixture();
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:fn_add")
            .expect("Function Graph");

        let sequence = graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "branch")
            .expect("Sequence operation");
        sequence.opcode = IrOpcode::Sequence;
        sequence.title = "Sequence".into();
        sequence.data_inputs.clear();
        sequence.pins = vec![
            IrPin {
                id: "in".into(),
                name: "In".into(),
                data_type: IrType::Execution,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "then_0".into(),
                name: "Then 0".into(),
                data_type: IrType::Execution,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "then_1".into(),
                name: "Then 1".into(),
                data_type: IrType::Execution,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
        ];

        for edge in graph.edges.iter_mut().filter(|edge| {
            edge.kind == IrEdgeKind::Execution && edge.from_node == "branch"
        }) {
            edge.from_pin = match edge.id.as_str() {
                "branch-true-return" => "then_0".into(),
                "branch-false-return" => "then_1".into(),
                _ => panic!("Неизвестный Sequence Edge ID: {}", edge.id),
            };
        }

        let sequence_block = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == "branch")
            .expect("Sequence CFG block");
        sequence_block.terminator = IrTerminator::Sequence {
            targets: vec![
                IrBlockTarget {
                    block_id: IrBlockId {
                        graph_id: graph.id.clone(),
                        node_id: "return".into(),
                    },
                    source_pin_id: "then_0".into(),
                
                    target_pin_id: "in".to_string(),},
                IrBlockTarget {
                    block_id: IrBlockId {
                        graph_id: graph.id.clone(),
                        node_id: "return".into(),
                    },
                    source_pin_id: "then_1".into(),
                
                    target_pin_id: "in".to_string(),},
            ],
        };

        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("Sequence fixture должен проходить Visual IR Validation");
        (ir, cross_graph, source_map)
    }

    #[test]
    fn applies_safe_inlining_to_sequence_exec_function_cfg() {
        let (mut ir, cross_graph, mut source_map) = sequence_apply_fixture();
        let analysis = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        let candidate = analysis.candidates_detail.iter()
            .find(|candidate| candidate.function_id == "fn_add")
            .expect("Sequence candidate должен существовать");
        assert!(
            candidate.eligible,
            "Sequence function rejected: {}",
            candidate.reason
        );

        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        assert_eq!(report.inlined_calls, 1);
        assert_eq!(report.inlined_execution_edges, 2);
        assert_eq!(report.apply_failures, 0);

        let caller = ir.graphs.iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Caller graph");
        let cloned_sequence = caller.operations.iter()
            .find(|operation| {
                operation.source_node_id.starts_with("__se_inline_")
                    && matches!(&operation.opcode, IrOpcode::Sequence)
            })
            .expect("Cloned Sequence operation");
        let sequence_block = caller.control_flow.blocks.iter()
            .find(|block| block.id.node_id == cloned_sequence.source_node_id)
            .expect("Cloned Sequence CFG block");

        let IrTerminator::Sequence { targets } = &sequence_block.terminator else {
            panic!("Cloned Sequence должен сохранить Sequence terminator");
        };
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().all(|target| target.block_id.node_id == "after"));
        assert_eq!(targets[0].source_pin_id, "then_0");
        assert_eq!(targets[1].source_pin_id, "then_1");

        let cloned_edges = caller.edges.iter().filter(|edge| {
            edge.kind == IrEdgeKind::Execution
                && edge.from_node == cloned_sequence.source_node_id
        }).collect::<Vec<_>>();
        assert_eq!(cloned_edges.len(), 2);

        let event_block = caller.control_flow.blocks.iter()
            .find(|block| block.id.node_id == "event")
            .expect("Event block");
        assert!(matches!(
            &event_block.terminator,
            IrTerminator::Jump { target }
                if target.block_id.node_id == cloned_sequence.source_node_id
        ));

        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("Sequence inline result должен проходить Visual IR Validation");
    }

    #[test]
    fn rejects_sequence_inline_plans_with_reordered_exec_targets() {
        let (mut ir, cross_graph, _) = sequence_apply_fixture();
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:fn_add")
            .expect("Function Graph");
        let sequence_block = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == "branch")
            .expect("Sequence block");
        let IrTerminator::Sequence { targets } = &mut sequence_block.terminator else {
            panic!("Sequence terminator expected");
        };
        targets.swap(0, 1);

        let report = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        let candidate = report.candidates_detail.iter()
            .find(|candidate| candidate.function_id == "fn_add")
            .expect("Sequence candidate должен существовать");
        assert!(!candidate.eligible);
        assert!(candidate.reason.contains("Sequence targets должны следовать порядку Exec Outputs"));
    }

    #[test]
    fn sequence_execution_edge_growth_budget_preserves_function_call() {
        let (mut ir, cross_graph, mut source_map) = sequence_apply_fixture();
        let original_ir = ir.clone();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_execution_edges: 1,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 0);
        assert_eq!(report.inlined_execution_edges, 0);
        assert_eq!(report.budget_skipped_calls, 1);
        assert!(report.growth_budget_exhausted);
        assert_eq!(ir.graphs, original_ir.graphs);
    }

    #[test]
    fn applies_every_eligible_call_site_under_project_wide_budgets() {
        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(3);
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig::default(),
        );

        assert_eq!(report.inlined_calls, 3);
        assert_eq!(report.inlined_operations, 3);
        assert_eq!(report.inlined_expressions, 3);
        assert_eq!(report.budget_skipped_calls, 0);
        let caller = ir.graphs.iter().find(|graph| graph.id == "eventGraph").expect("event graph");
        assert!(!caller.operations.iter().any(|operation| {
            matches!(&operation.opcode, IrOpcode::FunctionCall { .. })
        }));
        assert_eq!(
            caller.operations.iter().filter(|operation| {
                matches!(&operation.opcode, IrOpcode::Arithmetic(crate::visual::compiler::ir::ArithmeticOperation::Add))
                    && operation.source_node_id.starts_with("__se_inline_")
            }).count(),
            3
        );

        let dce = super::super::cross_graph::run_post_inlining_function_dce(
            &mut ir,
            super::super::cross_graph::CrossGraphOptimizationConfig::default(),
        );
        assert_eq!(dce.functions_eliminated, 1);
        assert!(ir.functions.is_empty());
        assert!(!ir.graphs.iter().any(|graph| graph.id == "function:fn_add"));

        let retained_ids = ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<Vec<_>>();
        source_map.retain_operations(&retained_ids);
        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("SourceMap cloned nodes должен проходить после удаления исходного Function Graph");
        for graph in &ir.graphs {
            for operation in &graph.operations {
                let origin = source_map.get(&operation.id).expect("SourceMap entry");
                if operation.source_node_id.starts_with("__se_inline_") {
                    assert_eq!(origin.graph_id, "function:fn_add");
                    assert!(source_map.contains_origin(&origin.graph_id, &origin.node_id));
                } else {
                    assert_eq!(origin.graph_id, graph.id);
                    assert_eq!(origin.node_id, operation.source_node_id);
                }
            }
        }
    }

    #[test]
    fn project_wide_call_operation_expression_and_edge_budgets_leave_excess_calls_untouched() {
        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(3);
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_calls: 1,
                max_total_inlined_operations: 1,
                max_total_inlined_expressions: 1,
                max_total_inlined_data_edges: 3,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 1);
        assert_eq!(report.inlined_operations, 1);
        assert_eq!(report.inlined_expressions, 1);
        // При literal call arguments все Entry -> Data edges заменяются
        // значениями, поэтому в caller graph не добавляется новых Data Edges.
        assert_eq!(report.inlined_data_edges, 0);
        assert_eq!(report.budget_skipped_calls, 2);
        assert!(report.growth_budget_exhausted);
        assert_eq!(report.budget_skip_details.len(), 2);
        assert_eq!(report.apply_failures, 0);

        let caller = ir.graphs.iter().find(|graph| graph.id == "eventGraph").expect("event graph");
        assert_eq!(
            caller.operations.iter().filter(|operation| {
                matches!(&operation.opcode, IrOpcode::FunctionCall { .. })
            }).count(),
            2,
            "Вызовы сверх общего growth budget должны оставаться обычными FunctionCall"
        );
    }

    #[test]
    fn project_wide_operation_budget_zero_disables_all_inline_mutations() {
        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(2);
        let original_ir = ir.clone();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_operations: 0,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 0);
        assert_eq!(report.budget_skipped_calls, 2);
        assert!(report.growth_budget_exhausted);
        assert_eq!(ir.graphs, original_ir.graphs);
    }

    #[test]
    fn project_wide_expression_budget_zero_disables_all_inline_mutations() {
        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(2);
        let original_ir = ir.clone();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_expressions: 0,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 0);
        assert_eq!(report.budget_skipped_calls, 2);
        assert!(report.growth_budget_exhausted);
        assert!(report.budget_skip_details.iter().all(|skip| {
            skip.reason.contains("Expression Values")
        }));
        assert_eq!(ir.graphs, original_ir.graphs);
    }

    #[test]
    fn project_wide_data_edge_budget_zero_uses_conservative_clone_upper_bound() {
        let (mut ir, cross_graph, mut source_map) = multi_call_site_apply_fixture(2);
        let original_ir = ir.clone();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_total_inlined_data_edges: 0,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 0);
        assert_eq!(report.budget_skipped_calls, 2);
        assert!(report.growth_budget_exhausted);
        assert!(report.budget_skip_details.iter().all(|skip| {
            skip.reason.contains("Data Edges")
        }));
        assert_eq!(ir.graphs, original_ir.graphs);
    }

    #[test]
    fn inlines_nested_pure_calls_bottom_up_across_function_graphs() {
        let (mut ir, cross_graph, mut source_map) = nested_call_apply_fixture();
        assert_eq!(ir.functions.len(), 2);

        let initial_analysis = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        let parent_candidate = initial_analysis.candidates_detail.iter()
            .find(|candidate| candidate.function_id == "fn_parent")
            .expect("Parent candidate");
        assert!(!parent_candidate.eligible);
        assert!(parent_candidate.reason.contains("nested FunctionCall"));

        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig::default(),
        );

        assert_eq!(report.inlined_calls, 2);
        assert_eq!(report.nested_call_sites_inlined, 1);
        assert!(report.inlining_rounds >= 3);
        assert!(!report.round_budget_exhausted);
        assert_eq!(report.apply_failures, 0);
        assert!(ir.graphs.iter().all(|graph| {
            graph.operations.iter().all(|operation| {
                !matches!(&operation.opcode, IrOpcode::FunctionCall { .. })
            })
        }));

        let event_graph = ir.graphs.iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph");
        assert!(event_graph.operations.iter().any(|operation| {
            operation.source_node_id.starts_with("__se_inline_")
        }));
        let parent_graph = ir.graphs.iter()
            .find(|graph| graph.id == "function:fn_parent")
            .expect("Parent Function Graph");
        assert!(parent_graph.operations.iter().any(|operation| {
            operation.source_node_id.starts_with("__se_inline_")
        }));

        let dce = super::super::cross_graph::run_post_inlining_function_dce(
            &mut ir,
            super::super::cross_graph::CrossGraphOptimizationConfig::default(),
        );
        assert_eq!(dce.functions_eliminated, 2);
        assert!(ir.functions.is_empty());

        let retained_ids = ir.graphs.iter()
            .flat_map(|graph| graph.operations.iter().map(|operation| operation.id.clone()))
            .collect::<Vec<_>>();
        source_map.retain_operations(&retained_ids);
        super::super::validation::validate_visual_ir(&ir, &source_map)
            .expect("SourceMap lineage должен пережить nested inlining и DCE");
    }

    #[test]
    fn bottom_up_round_limit_keeps_outer_function_call_intact() {
        let (mut ir, cross_graph, mut source_map) = nested_call_apply_fixture();
        let report = apply_safe_function_inlining(
            &mut ir,
            &mut source_map,
            &cross_graph,
            FunctionInliningConfig {
                max_inlining_rounds: 1,
                ..FunctionInliningConfig::default()
            },
        );

        assert_eq!(report.inlined_calls, 1);
        assert_eq!(report.nested_call_sites_inlined, 1);
        assert!(report.round_budget_exhausted);
        let event_graph = ir.graphs.iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph");
        assert!(event_graph.operations.iter().any(|operation| {
            matches!(
                &operation.opcode,
                IrOpcode::FunctionCall { function_id: Some(function_id), .. }
                    if function_id == "fn_parent"
            )
        }));
    }

    #[test]
    fn rejects_nested_function_calls_with_an_explicit_reason() {
        let (mut ir, cross_graph) = materializable_add_fixture();
        let function_graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:fn_add")
            .expect("Function Graph");
        function_graph.operations[1].opcode = IrOpcode::FunctionCall {
            function_id: Some("fn_nested".into()),
            symbol: "Nested".into(),
        };

        let report = analyze_function_inlining(
            &ir,
            &cross_graph,
            FunctionInliningConfig::default(),
        );
        assert_eq!(report.eligible_candidates, 0);
        assert!(report.candidates_detail[0].reason.contains("nested FunctionCall"));
    }


}
