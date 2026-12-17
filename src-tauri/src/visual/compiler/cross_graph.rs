//! Межграфовый анализ и оптимизация Visual IR.
//!
//! Этот проход связывает Function Graphs в единый call graph, обнаруживает
//! рекурсивные компоненты, вычисляет достижимость от Event Graphs и
//! распространяет side-effect summaries по цепочкам вызовов.
//! Недостижимые функции безопасно удаляются до Pawn Backend generation.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::ir::{
    IrDataInputSource, IrExpression, IrExpressionKind, IrExpressionOperand, IrGraph,
    IrGraphKind, IrOpcode, IrPinDirection, IrTerminator, IrType, IrValueId, VisualIr,
};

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

/// Доказанный acyclic execution CFG Pure-функции с одним или несколькими Return.
struct FunctionReturnCfg<'a> {
    entry: &'a super::ir::IrOperation,
    returns: Vec<&'a super::ir::IrOperation>,
}

/// Собирает все Return на достижимых путях и доказывает отсутствие циклов.
///
/// Data-only операции также могут иметь обычный Jump-блок.
/// Каждый BasicBlock должен быть достижим из Entry, а каждый путь — завершаться Return.
fn collect_acyclic_function_return_cfg<'a>(
    graph: &'a IrGraph,
    work_items: &mut usize,
    max_work_items: usize,
) -> Result<Option<FunctionReturnCfg<'a>>, ()> {
    if graph.control_flow.entry_blocks.len() != 1 {
        return Ok(None);
    }

    let entry_id = &graph.control_flow.entry_blocks[0];
    if entry_id.graph_id != graph.id {
        return Ok(None);
    }

    let blocks = graph.control_flow.blocks.iter()
        .map(|block| (block.id.node_id.as_str(), block))
        .collect::<BTreeMap<_, _>>();
    let operations = graph.operations.iter()
        .map(|operation| (operation.source_node_id.as_str(), operation))
        .collect::<BTreeMap<_, _>>();

    if blocks.len() != graph.control_flow.blocks.len()
        || operations.len() != graph.operations.len()
    {
        return Ok(None);
    }

    let Some(entry_operation) = operations.get(entry_id.node_id.as_str()).copied() else {
        return Ok(None);
    };
    if !matches!(&entry_operation.opcode, IrOpcode::Entry) {
        return Ok(None);
    }

    // Сначала проверяем взаимно-однозначную связь Operation и BasicBlock.
    for block in &graph.control_flow.blocks {
        if block.id.graph_id != graph.id {
            return Ok(None);
        }
        let Some(operation) = operations.get(block.id.node_id.as_str()).copied() else {
            return Ok(None);
        };
        if block.operation_id != operation.id
            || operation.id.graph_id != graph.id
            || operation.source_node_id != block.id.node_id
        {
            return Ok(None);
        }
    }

    let mut states = BTreeMap::<String, u8>::new();
    let mut returns = Vec::new();
    let mut stack = vec![(entry_id.node_id.clone(), false)];

    while let Some((node_id, leaving)) = stack.pop() {
        if leaving {
            states.insert(node_id, 2);
            continue;
        }

        match states.get(&node_id).copied() {
            Some(1) => return Ok(None),
            Some(2) => continue,
            _ => {}
        }

        *work_items = (*work_items).saturating_add(1);
        if *work_items > max_work_items {
            return Err(());
        }

        let Some(block) = blocks.get(node_id.as_str()).copied() else {
            return Ok(None);
        };
        let Some(operation) = operations.get(node_id.as_str()).copied() else {
            return Ok(None);
        };

        let is_entry = node_id == entry_id.node_id;
        if (is_entry && !matches!(&operation.opcode, IrOpcode::Entry))
            || (!is_entry && matches!(&operation.opcode, IrOpcode::Entry))
        {
            return Ok(None);
        }

        let successors = match &block.terminator {
            IrTerminator::Jump { target } => {
                if matches!(
                        &operation.opcode,
                        IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
                    )
                    || target.block_id.graph_id != graph.id
                    || !blocks.contains_key(target.block_id.node_id.as_str())
                {
                    return Ok(None);
                }
                vec![target.block_id.node_id.clone()]
            }
            IrTerminator::Branch {
                then_target,
                else_target,
                ..
            } => {
                let exec_inputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
                }).count();
                let exec_outputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                }).count();
                if !matches!(&operation.opcode, IrOpcode::Branch)
                    || exec_inputs != 1
                    || exec_outputs != 2
                {
                    return Ok(None);
                }
                let (Some(then_target), Some(else_target)) = (then_target, else_target) else {
                    return Ok(None);
                };
                if then_target.source_pin_id == else_target.source_pin_id {
                    return Ok(None);
                }
                let has_exec_output = |pin_id: &str| operation.pins.iter().any(|pin| {
                    pin.id == pin_id
                        && pin.direction == IrPinDirection::Output
                        && pin.data_type == IrType::Execution
                });
                if then_target.block_id.graph_id != graph.id
                    || else_target.block_id.graph_id != graph.id
                    || !blocks.contains_key(then_target.block_id.node_id.as_str())
                    || !blocks.contains_key(else_target.block_id.node_id.as_str())
                    || !has_exec_output(&then_target.source_pin_id)
                    || !has_exec_output(&else_target.source_pin_id)
                {
                    return Ok(None);
                }
                vec![
                    then_target.block_id.node_id.clone(),
                    else_target.block_id.node_id.clone(),
                ]
            }
            IrTerminator::Sequence { targets } => {
                let exec_inputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Input && pin.data_type == IrType::Execution
                }).count();
                let exec_outputs = operation.pins.iter().filter(|pin| {
                    pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution
                }).count();
                if !matches!(&operation.opcode, IrOpcode::Sequence)
                    || exec_inputs != 1
                    || exec_outputs < 2
                    || targets.len() < 2
                    || targets.len() > exec_outputs
                {
                    return Ok(None);
                }
                let mut previous_pin_index = None;
                let mut successors = Vec::with_capacity(targets.len());
                for target in targets {
                    if target.block_id.graph_id != graph.id
                        || !blocks.contains_key(target.block_id.node_id.as_str())
                    {
                        return Ok(None);
                    }
                    let Some(pin_index) = operation.pins.iter().position(|pin| {
                        pin.id == target.source_pin_id
                            && pin.direction == IrPinDirection::Output
                            && pin.data_type == IrType::Execution
                    }) else {
                        return Ok(None);
                    };
                    if previous_pin_index.is_some_and(|previous| pin_index <= previous) {
                        return Ok(None);
                    }
                    previous_pin_index = Some(pin_index);
                    successors.push(target.block_id.node_id.clone());
                }
                successors
            }
            IrTerminator::Return => {
                if !matches!(&operation.opcode, IrOpcode::Return) {
                    return Ok(None);
                }
                returns.push(operation);
                Vec::new()
            }
            // Межграфовые summaries ограничены ациклическими Branch/Sequence CFG.
            // Циклы и loop-control не сворачиваем в константные summaries.
            IrTerminator::Exit
            | IrTerminator::Dispatch { .. }
            | IrTerminator::ForEach { .. }
            | IrTerminator::ForLoop { .. }
            | IrTerminator::ForEachWithBreak { .. }
            | IrTerminator::LoopBreak
            | IrTerminator::LoopContinue => return Ok(None),
        };

        states.insert(node_id.clone(), 1);
        stack.push((node_id, true));
        for successor in successors.into_iter().rev() {
            stack.push((successor, false));
        }
    }

    if states.len() != blocks.len() || returns.is_empty() {
        return Ok(None);
    }

    returns.sort_by(|left, right| left.source_node_id.cmp(&right.source_node_id));
    Ok(Some(FunctionReturnCfg {
        entry: entry_operation,
        returns,
    }))
}

/// Доказанный константный scalar return функции.
/// Summary создаётся только для Pure-функций, у которых все пути ациклического
/// CFG заканчиваются одинаковым literal Return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphConstantReturnSummary {
    pub function_id: String,
    pub data_type: String,
    pub value: String,
    pub return_count: usize,
}

/// Доказанная зависимость scalar Return от одного входного параметра.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossGraphParameterReturnSummary {
    pub function_id: String,
    pub parameter_name: String,
    pub data_type: String,
    pub return_count: usize,
}

/// Безопасный шаблон scalar Return чистой функции.
///
/// Разрешены только literal значения, входные параметры текущей функции
/// и вложенные Arithmetic / Compare / Logic операции. Native calls, чтение
/// изменяемого состояния, неизвестные opcode, циклы и Unbound отклоняются.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ConstantReturnTemplate {
    Literal {
        data_type: IrType,
        value: String,
    },
    Parameter {
        parameter_name: String,
        data_type: IrType,
    },
    Operation {
        data_type: IrType,
        opcode: IrOpcode,
        operands: Vec<ConstantReturnTemplate>,
    },
}

impl ConstantReturnTemplate {
    fn contains_operation(&self) -> bool {
        matches!(self, Self::Operation { .. })
    }
}

#[derive(Debug, Clone)]
struct CrossGraphExpressionReturnSummary {
    function_id: String,
    data_type: IrType,
    template: ConstantReturnTemplate,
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
    /// Pure-функции, фактически содержащие прямые или транзитивные side effects.
    #[serde(default)]
    pub declared_pure_violations: Vec<String>,
    #[serde(default)]
    pub edges: Vec<CrossGraphCallEdge>,
    #[serde(default)]
    pub components: Vec<CrossGraphComponent>,
    #[serde(default)]
    pub decisions: Vec<CrossGraphFunctionDecision>,
    /// Количество неразрешённых внутренних FunctionCall.
    #[serde(default)]
    pub unresolved_internal_calls: usize,
    /// Количество worklist-элементов, обработанных анализатором.
    #[serde(default)]
    pub analysis_work_items: usize,
    /// Оптимизация остановлена по бюджету; DCE в этом случае отключается.
    #[serde(default)]
    pub analysis_budget_exhausted: bool,
    /// Все функции сохранены из-за неизвестной цели вызова или лимита анализа.
    #[serde(default)]
    pub conservative_fallback: bool,
    /// Сбор call graph остановлен по общему бюджету сканирования IR.
    #[serde(default)]
    pub call_collection_budget_exhausted: bool,
    /// Межпроцедурные summaries доказанных константных Return.
    #[serde(default)]
    pub constant_return_summaries: Vec<CrossGraphConstantReturnSummary>,
    /// Количество проверенных блоков/операций при анализе Return.
    #[serde(default)]
    pub return_analysis_work_items: usize,
    /// Анализ Return остановлен по общему бюджету.
    #[serde(default)]
    pub return_analysis_budget_exhausted: bool,
    /// Доказанные identity summaries: функция возвращает один из своих входов.
    #[serde(default)]
    pub parameter_return_summaries: Vec<CrossGraphParameterReturnSummary>,
    /// Число блоков, проверенных анализом зависимости Return от параметров.
    #[serde(default)]
    pub parameter_analysis_work_items: usize,
    /// Анализ зависимостей параметров остановлен по общему бюджету.
    #[serde(default)]
    pub parameter_analysis_budget_exhausted: bool,
    /// Число чистых функций с доказанным expression-return template.
    #[serde(default)]
    pub expression_return_summaries: usize,
    /// Work items построения expression-return templates.
    #[serde(default)]
    pub expression_return_analysis_work_items: usize,
    /// Анализ expression-return templates остановлен по бюджету.
    #[serde(default)]
    pub expression_return_analysis_budget_exhausted: bool,
    /// Число вызовов, свёрнутых вычислением expression-return template.
    #[serde(default)]
    pub expression_return_propagations: usize,
    /// Число вызовов, результат которых заменён доказанной константой.
    #[serde(default)]
    pub constant_return_propagations: usize,
    /// Число identity-вызовов, свёрнутых по константному аргументу.
    #[serde(default)]
    pub parameter_return_propagations: usize,
    /// Число expression work items, обработанных propagation pass.
    #[serde(default)]
    pub propagation_work_items: usize,
    /// Propagation остановлен по общему CPU-бюджету.
    #[serde(default)]
    pub propagation_budget_exhausted: bool,
}

/// Результат повторного Function DCE после фактического inlining.
///
/// Сканирование повторно использует production call-graph resolver. Если
/// неизвестный target или любой бюджет делает reachability недоказанной,
/// все оставшиеся функции сохраняются.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostInliningFunctionDceReport {
    pub functions_before: usize,
    pub functions_retained: usize,
    pub functions_eliminated: usize,
    pub work_items: usize,
    pub budget_exhausted: bool,
    pub conservative_fallback: bool,
    #[serde(default)]
    pub removed_function_ids: Vec<String>,
}

/// Жёсткие лимиты межграфового анализа.
/// Значения ограничивают CPU и память на проектах с огромными графами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrossGraphOptimizationConfig {
    pub max_functions: usize,
    pub max_call_edges: usize,
    pub max_work_items: usize,
}

impl Default for CrossGraphOptimizationConfig {
    fn default() -> Self {
        Self {
            max_functions: 100_000,
            max_call_edges: 1_000_000,
            max_work_items: 1_000_000,
        }
    }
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

fn collect_calls(ir: &VisualIr, max_work_items: usize) -> (Vec<ResolvedCall>, usize, bool) {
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
    let mut work_items = 0usize;
    for graph in &ir.graphs {
        let caller = match &graph.kind {
            IrGraphKind::Event => None,
            IrGraphKind::Function { function_id } => Some(function_id.clone()),
        };

        for operation in &graph.operations {
            work_items = work_items.saturating_add(1);
            if work_items > max_work_items {
                return (calls, work_items, true);
            }
            if let IrOpcode::FunctionCall { function_id, symbol } = &operation.opcode {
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

        // FunctionCall может одновременно присутствовать как Operation и как
        // Data Expression (например, функция возвращает значение в Data Pin).
        // Обязательно анализируем Expression IR, иначе такой вызов потеряется
        // из call graph и функция может быть ошибочно удалена.
        for expression in &graph.expressions.expressions {
            work_items = work_items.saturating_add(1);
            if work_items > max_work_items {
                return (calls, work_items, true);
            }
            let IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id, symbol },
                ..
            } = &expression.kind else {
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
                node_id: expression.id.node_id.clone(),
            });
        }
    }

    calls.sort_by(|left, right| {
        left.graph_id
            .cmp(&right.graph_id)
            .then_with(|| left.node_id.cmp(&right.node_id))
            .then_with(|| left.display_callee.cmp(&right.display_callee))
    });
    calls.dedup_by(|left, right| {
        left.caller == right.caller
            && left.callee == right.callee
            && left.graph_id == right.graph_id
            && left.node_id == right.node_id
    });
    (calls, work_items, false)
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
    max_work_items: usize,
) -> (BTreeSet<String>, usize, bool) {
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

    let mut work_items = 0usize;
    while let Some(caller) = pending.pop_front() {
        work_items = work_items.saturating_add(1);
        if work_items > max_work_items {
            // При превышении лимита запрещаем DCE: неполный обход
            // не имеет права доказывать недостижимость функции.
            return (function_ids.clone(), work_items, true);
        }
        if let Some(callees) = outgoing.get(&caller) {
            for callee in callees {
                if reachable.insert(callee.clone()) {
                    pending.push_back(callee.clone());
                }
            }
        }
    }

    (reachable, work_items, false)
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
    // Строим reverse call graph: когда callee имеет side effect,
    // этот факт распространяется к каждому caller ровно один раз.
    let mut callers_by_callee = BTreeMap::<String, BTreeSet<String>>::new();
    let mut effectful = BTreeSet::<String>::new();

    for graph in &ir.graphs {
        let IrGraphKind::Function { function_id } = &graph.kind else {
            continue;
        };

        let has_operation_effect = graph
            .operations
            .iter()
            .any(|operation| has_direct_side_effect(&operation.opcode));
        let has_expression_effect = graph.expressions.expressions.iter().any(|expression| {
            matches!(
                &expression.kind,
                IrExpressionKind::Operation { opcode, .. }
                    if has_direct_side_effect(opcode)
            )
        });

        if has_operation_effect || has_expression_effect {
            effectful.insert(function_id.clone());
        }
    }

    // Неизвестный target трактуется консервативно как effectful external call.
    for call in calls {
        let Some(caller) = &call.caller else {
            continue;
        };
        if let Some(callee) = &call.callee {
            callers_by_callee
                .entry(callee.clone())
                .or_default()
                .insert(caller.clone());
        } else {
            effectful.insert(caller.clone());
        }
    }

    // Worklist даёт O(V + E) вместо повторного полного прохода по всем рёбрам.
    let mut pending = effectful.iter().cloned().collect::<VecDeque<_>>();
    while let Some(callee) = pending.pop_front() {
        if let Some(callers) = callers_by_callee.get(&callee) {
            for caller in callers {
                if effectful.insert(caller.clone()) {
                    pending.push_back(caller.clone());
                }
            }
        }
    }

    effectful
}

/// Преобразует тип IR в стабильное имя для сериализуемого summary.
fn ir_type_name(data_type: IrType) -> &'static str {
    match data_type {
        IrType::Execution => "execution",
        IrType::Boolean => "boolean",
        IrType::Integer => "integer",
        IrType::Float => "float",
        IrType::String => "string",
        IrType::Vector3 => "vector3",
        IrType::Vector2 => "vector2",
        IrType::Rotator => "rotator",
        IrType::Transform => "transform",
    }
}

/// Ищет общий literal Return во всех путях ациклического Pure CFG.
///
/// Branch/Sequence допускаются только при совпадении результата всех
/// достижимых Return. Циклы, Dispatch, ref/out ABI, неизвестные значения
/// или побочные эффекты исключают summary без изменения исходного IR.
fn collect_constant_return_summaries(
    ir: &VisualIr,
    side_effects: &BTreeSet<String>,
    max_work_items: usize,
) -> (Vec<CrossGraphConstantReturnSummary>, usize, bool) {
    let functions = ir.functions
        .iter()
        .map(|function| (function.id.as_str(), function))
        .collect::<BTreeMap<_, _>>();
    let mut summaries = Vec::new();
    let mut work_items = 0usize;

    for graph in &ir.graphs {
        let IrGraphKind::Function { function_id } = &graph.kind else {
            continue;
        };
        let Some(function) = functions.get(function_id.as_str()).copied() else {
            continue;
        };
        if !function.pure || function.outputs.len() != 1 || side_effects.contains(function_id) {
            continue;
        }

        let return_cfg = match collect_acyclic_function_return_cfg(
            graph,
            &mut work_items,
            max_work_items,
        ) {
            Ok(Some(return_cfg)) => return_cfg,
            Ok(None) => continue,
            Err(()) => return (Vec::new(), work_items, true),
        };

        let output = &function.outputs[0];
        let mut common_value: Option<String> = None;
        let mut valid = true;

        for operation in &return_cfg.returns {
            let mut pins = operation.pins.iter().filter(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.data_type == output.data_type
                    && pin.name.eq_ignore_ascii_case(&output.name)
            });
            let Some(return_pin) = pins.next() else {
                valid = false;
                break;
            };
            if pins.next().is_some() {
                valid = false;
                break;
            }

            let mut inputs = operation.data_inputs.iter().filter(|input| {
                input.target_pin_id == return_pin.id
            });
            let Some(input) = inputs.next() else {
                valid = false;
                break;
            };
            if inputs.next().is_some() || input.data_type != output.data_type {
                valid = false;
                break;
            }

            let IrDataInputSource::Literal { value } = &input.source else {
                valid = false;
                break;
            };
            if common_value.as_ref().is_some_and(|existing| existing != value) {
                valid = false;
                break;
            }
            common_value = Some(value.clone());
        }

        if valid {
            if let Some(value) = common_value {
                summaries.push(CrossGraphConstantReturnSummary {
                    function_id: function_id.clone(),
                    data_type: ir_type_name(output.data_type).to_string(),
                    value,
                    return_count: return_cfg.returns.len(),
                });
            }
        }
    }

    summaries.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    (summaries, work_items, false)
}

/// Ищет безопасные identity summaries для Pure-функций.
///
/// Каждый путь может содержать Branch/Sequence, но все Return обязаны
/// возвращать один и тот же Entry output. Summary не переписывает IR.
fn collect_parameter_return_summaries(
    ir: &VisualIr,
    side_effects: &BTreeSet<String>,
    max_work_items: usize,
) -> (Vec<CrossGraphParameterReturnSummary>, usize, bool) {
    let functions = ir.functions
        .iter()
        .map(|function| (function.id.as_str(), function))
        .collect::<BTreeMap<_, _>>();
    let mut summaries = Vec::new();
    let mut work_items = 0usize;

    for graph in &ir.graphs {
        let IrGraphKind::Function { function_id } = &graph.kind else {
            continue;
        };
        let Some(function) = functions.get(function_id.as_str()).copied() else {
            continue;
        };
        if !function.pure || function.outputs.len() != 1 || side_effects.contains(function_id) {
            continue;
        }

        let return_cfg = match collect_acyclic_function_return_cfg(
            graph,
            &mut work_items,
            max_work_items,
        ) {
            Ok(Some(return_cfg)) => return_cfg,
            Ok(None) => continue,
            Err(()) => return (Vec::new(), work_items, true),
        };

        let output = &function.outputs[0];
        let mut common_parameter: Option<String> = None;
        let mut valid = true;

        for operation in &return_cfg.returns {
            let mut return_pins = operation.pins.iter().filter(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.name.eq_ignore_ascii_case(&output.name)
                    && pin.data_type == output.data_type
            });
            let Some(return_pin) = return_pins.next() else {
                valid = false;
                break;
            };
            if return_pins.next().is_some() {
                valid = false;
                break;
            }

            let mut inputs = operation.data_inputs.iter().filter(|input| {
                input.target_pin_id == return_pin.id
            });
            let Some(input) = inputs.next() else {
                valid = false;
                break;
            };
            if inputs.next().is_some() || input.data_type != output.data_type {
                valid = false;
                break;
            }

            let IrDataInputSource::Connection { source_node_id, source_pin_id } = &input.source else {
                valid = false;
                break;
            };
            if source_node_id != &return_cfg.entry.source_node_id {
                valid = false;
                break;
            }

            let mut parameter_pins = return_cfg.entry.pins.iter().filter(|pin| {
                pin.id == *source_pin_id
                    && pin.direction == IrPinDirection::Output
                    && pin.data_type == output.data_type
            });
            let Some(parameter_pin) = parameter_pins.next() else {
                valid = false;
                break;
            };
            if parameter_pins.next().is_some() {
                valid = false;
                break;
            }

            let mut parameters = function.inputs.iter().filter(|pin| {
                pin.name.eq_ignore_ascii_case(&parameter_pin.name)
                    && pin.data_type == parameter_pin.data_type
                    && pin.direction == IrPinDirection::Input
            });
            let Some(parameter) = parameters.next() else {
                valid = false;
                break;
            };
            if parameters.next().is_some() {
                valid = false;
                break;
            }

            if common_parameter.as_ref().is_some_and(|existing| {
                !existing.eq_ignore_ascii_case(&parameter.name)
            }) {
                valid = false;
                break;
            }
            common_parameter = Some(parameter.name.clone());
        }

        if valid {
            if let Some(parameter_name) = common_parameter {
                summaries.push(CrossGraphParameterReturnSummary {
                    function_id: function_id.clone(),
                    parameter_name,
                    data_type: ir_type_name(output.data_type).to_string(),
                    return_count: return_cfg.returns.len(),
                });
            }
        }
    }

    summaries.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    (summaries, work_items, false)
}

/// Рекурсивно строит безопасный шаблон выражения, возвращаемого Pure Function.
///
/// Каждое посещение expression и operand учитывается в общем work budget.
/// Цикл, неизвестное значение, чужой EntryParameter или побочная операция
/// приводит к отказу от summary целиком.
fn build_constant_return_template(
    graph: &IrGraph,
    function: &super::ir::IrFunction,
    value_id: &IrValueId,
    expressions: &BTreeMap<IrValueId, &IrExpression>,
    operations: &BTreeMap<&str, &super::ir::IrOperation>,
    visiting: &mut BTreeSet<IrValueId>,
    work_items: &mut usize,
    max_work_items: usize,
) -> (Option<ConstantReturnTemplate>, bool) {
    *work_items = (*work_items).saturating_add(1);
    if *work_items > max_work_items {
        return (None, true);
    }

    if value_id.graph_id != graph.id || !visiting.insert(value_id.clone()) {
        return (None, false);
    }

    let result = if let Some(expression) = expressions.get(value_id).copied() {
        if expression.data_type == IrType::Execution {
            None
        } else {
            match &expression.kind {
                IrExpressionKind::Constant { value, .. } => {
                    Some(ConstantReturnTemplate::Literal {
                        data_type: expression.data_type,
                        value: value.clone(),
                    })
                }
                IrExpressionKind::EntryParameter {
                    function_id,
                    parameter_name,
                } if function_id == &function.id => {
                    let matching_inputs = function.inputs.iter().filter(|pin| {
                        pin.direction == IrPinDirection::Input
                            && pin.name.eq_ignore_ascii_case(parameter_name)
                            && pin.data_type == expression.data_type
                    }).count();

                    (matching_inputs == 1).then(|| ConstantReturnTemplate::Parameter {
                        parameter_name: parameter_name.clone(),
                        data_type: expression.data_type,
                    })
                }
                IrExpressionKind::Operation { opcode, operands }
                    if matches!(
                        opcode,
                        IrOpcode::Arithmetic(_) | IrOpcode::Compare(_) | IrOpcode::Logic(_)
                    ) =>
                {
                    let operation_is_valid = operations
                        .get(value_id.node_id.as_str())
                        .is_some_and(|operation| {
                            &operation.opcode == opcode
                                && operation.pins.iter().filter(|pin| {
                                    pin.id == value_id.pin_id
                                        && pin.direction == IrPinDirection::Output
                                        && pin.data_type == expression.data_type
                                }).count() == 1
                                && operation.data_inputs.len() == operands.len()
                        });

                    if !operation_is_valid {
                        None
                    } else {
                        let mut templates = Vec::with_capacity(operands.len());
                        let mut valid = true;

                        for operand in operands {
                            *work_items = (*work_items).saturating_add(1);
                            if *work_items > max_work_items {
                                visiting.remove(value_id);
                                return (None, true);
                            }

                            let template = match operand {
                                IrExpressionOperand::Value(dependency_id) => {
                                    let (template, dependency_exhausted) =
                                        build_constant_return_template(
                                            graph,
                                            function,
                                            dependency_id,
                                            expressions,
                                            operations,
                                            visiting,
                                            work_items,
                                            max_work_items,
                                        );
                                    if dependency_exhausted {
                                        visiting.remove(value_id);
                                        return (None, true);
                                    }
                                    template
                                }
                                IrExpressionOperand::Literal { data_type, value }
                                    if *data_type != IrType::Execution =>
                                {
                                    Some(ConstantReturnTemplate::Literal {
                                        data_type: *data_type,
                                        value: value.clone(),
                                    })
                                }
                                IrExpressionOperand::Literal { .. }
                                | IrExpressionOperand::Unbound { .. } => None,
                            };

                            match template {
                                Some(template) => templates.push(template),
                                None => {
                                    valid = false;
                                    break;
                                }
                            }
                        }

                        if valid {
                            Some(ConstantReturnTemplate::Operation {
                                data_type: expression.data_type,
                                opcode: opcode.clone(),
                                operands: templates,
                            })
                        } else {
                            None
                        }
                    }
                }
                IrExpressionKind::EventParameter { .. }
                | IrExpressionKind::EntryParameter { .. }
                | IrExpressionKind::VariableRead { .. }
                | IrExpressionKind::Operation { .. } => None,
            }
        }
    } else {
        None
    };

    visiting.remove(value_id);
    (result, false)
}

/// Находит expression-return summaries для ациклического CFG Pure Function.
///
/// Каждый достижимый путь обязан закончиться Return с одним и тем же
/// доказуемо чистым scalar expression tree.
fn collect_expression_return_summaries(
    ir: &VisualIr,
    side_effects: &BTreeSet<String>,
    max_work_items: usize,
) -> (Vec<CrossGraphExpressionReturnSummary>, usize, bool) {
    let functions = ir.functions
        .iter()
        .map(|function| (function.id.as_str(), function))
        .collect::<BTreeMap<_, _>>();
    let mut summaries = Vec::new();
    let mut work_items = 0usize;

    for graph in &ir.graphs {
        let IrGraphKind::Function { function_id } = &graph.kind else {
            continue;
        };
        let Some(function) = functions.get(function_id.as_str()).copied() else {
            continue;
        };
        if !function.pure
            || function.outputs.len() != 1
            || side_effects.contains(function_id)
            || !matches!(function.outputs[0].data_type, IrType::Boolean | IrType::Integer | IrType::Float)
        {
            continue;
        }

        let return_cfg = match collect_acyclic_function_return_cfg(
            graph,
            &mut work_items,
            max_work_items,
        ) {
            Ok(Some(return_cfg)) => return_cfg,
            Ok(None) => continue,
            Err(()) => return (Vec::new(), work_items, true),
        };

        let expressions = graph.expressions.expressions.iter()
            .map(|expression| (expression.id.clone(), expression))
            .collect::<BTreeMap<_, _>>();
        let operations = graph.operations.iter()
            .map(|operation| (operation.source_node_id.as_str(), operation))
            .collect::<BTreeMap<_, _>>();
        if expressions.len() != graph.expressions.expressions.len()
            || operations.len() != graph.operations.len()
        {
            continue;
        }

        let output = &function.outputs[0];
        let mut common_template: Option<ConstantReturnTemplate> = None;
        let mut valid = true;

        for operation in &return_cfg.returns {
            let mut return_pins = operation.pins.iter().filter(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.name.eq_ignore_ascii_case(&output.name)
                    && pin.data_type == output.data_type
            });
            let Some(return_pin) = return_pins.next() else {
                valid = false;
                break;
            };
            if return_pins.next().is_some() {
                valid = false;
                break;
            }

            let mut inputs = operation.data_inputs.iter().filter(|input| {
                input.target_pin_id == return_pin.id
            });
            let Some(input) = inputs.next() else {
                valid = false;
                break;
            };
            if inputs.next().is_some() || input.data_type != output.data_type {
                valid = false;
                break;
            }

            let template = match &input.source {
                IrDataInputSource::Literal { value } => {
                    Some(ConstantReturnTemplate::Literal {
                        data_type: input.data_type,
                        value: value.clone(),
                    })
                }
                IrDataInputSource::Connection {
                    source_node_id,
                    source_pin_id,
                } => {
                    let source_id = IrValueId {
                        graph_id: graph.id.clone(),
                        node_id: source_node_id.clone(),
                        pin_id: source_pin_id.clone(),
                    };
                    let mut visiting = BTreeSet::new();
                    let (template, exhausted) = build_constant_return_template(
                        graph,
                        function,
                        &source_id,
                        &expressions,
                        &operations,
                        &mut visiting,
                        &mut work_items,
                        max_work_items,
                    );
                    if exhausted {
                        return (Vec::new(), work_items, true);
                    }
                    template
                }
                IrDataInputSource::Unbound => None,
            };

            let Some(template) = template else {
                valid = false;
                break;
            };
            if common_template.as_ref().is_some_and(|existing| existing != &template) {
                valid = false;
                break;
            }
            common_template = Some(template);
        }

        if valid {
            if let Some(template) = common_template {
                // Literal и прямой Parameter уже обслуживаются более простыми
                // summaries. Здесь сохраняем expression trees с вычислениями.
                if template.contains_operation() {
                    summaries.push(CrossGraphExpressionReturnSummary {
                        function_id: function_id.clone(),
                        data_type: output.data_type,
                        template,
                    });
                }
            }
        }
    }

    summaries.sort_by(|left, right| left.function_id.cmp(&right.function_id));
    (summaries, work_items, false)
}

/// Разрешает входные аргументы Pure Function только по литералам либо
/// значениям, уже доказанным константами в вызывающем графе.
fn resolve_constant_call_arguments(
    callee: &super::ir::IrFunction,
    call_operation: &super::ir::IrOperation,
    graph_id: &str,
    known_constants: &BTreeMap<IrValueId, (IrType, String)>,
    work_items: &mut usize,
    max_work_items: usize,
) -> (Option<BTreeMap<String, (IrType, String)>>, bool) {
    let call_input_pins = call_operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Input && pin.data_type != IrType::Execution)
        .count();
    if call_input_pins != callee.inputs.len() {
        return (None, false);
    }

    let mut arguments = BTreeMap::new();
    for parameter in &callee.inputs {
        *work_items = (*work_items).saturating_add(1);
        if *work_items > max_work_items {
            return (None, true);
        }
        if parameter.direction != IrPinDirection::Input || parameter.data_type == IrType::Execution {
            return (None, false);
        }

        let mut call_pins = call_operation.pins.iter().filter(|pin| {
            pin.direction == IrPinDirection::Input
                && pin.name.eq_ignore_ascii_case(&parameter.name)
                && pin.data_type == parameter.data_type
        });
        let Some(call_pin) = call_pins.next() else {
            return (None, false);
        };
        if call_pins.next().is_some() {
            return (None, false);
        }

        let mut inputs = call_operation.data_inputs.iter().filter(|input| {
            input.target_pin_id == call_pin.id && input.data_type == parameter.data_type
        });
        let Some(input) = inputs.next() else {
            return (None, false);
        };
        if inputs.next().is_some() {
            return (None, false);
        }

        let value = match &input.source {
            IrDataInputSource::Literal { value } => value.clone(),
            IrDataInputSource::Connection {
                source_node_id,
                source_pin_id,
            } => {
                let source_id = IrValueId {
                    graph_id: graph_id.to_string(),
                    node_id: source_node_id.clone(),
                    pin_id: source_pin_id.clone(),
                };
                let Some((data_type, value)) = known_constants.get(&source_id) else {
                    return (None, false);
                };
                if *data_type != parameter.data_type {
                    return (None, false);
                }
                value.clone()
            }
            IrDataInputSource::Unbound => return (None, false),
        };

        let key = parameter.name.to_ascii_lowercase();
        if arguments.insert(key, (parameter.data_type, value)).is_some() {
            return (None, false);
        }
    }

    (Some(arguments), false)
}

/// Вычисляет template по literal аргументам вызывающей стороны.
fn evaluate_constant_return_template(
    template: &ConstantReturnTemplate,
    arguments: &BTreeMap<String, (IrType, String)>,
    work_items: &mut usize,
    max_work_items: usize,
) -> (Option<(IrType, String)>, bool) {
    *work_items = (*work_items).saturating_add(1);
    if *work_items > max_work_items {
        return (None, true);
    }

    match template {
        ConstantReturnTemplate::Literal { data_type, value } => {
            (Some((*data_type, value.clone())), false)
        }
        ConstantReturnTemplate::Parameter {
            parameter_name,
            data_type,
        } => {
            let Some((argument_type, value)) = arguments.get(&parameter_name.to_ascii_lowercase()) else {
                return (None, false);
            };
            if argument_type != data_type {
                return (None, false);
            }
            (Some((*data_type, value.clone())), false)
        }
        ConstantReturnTemplate::Operation {
            data_type,
            opcode,
            operands,
        } => {
            let mut literal_operands = Vec::with_capacity(operands.len());
            for operand in operands {
                let (resolved, exhausted) = evaluate_constant_return_template(
                    operand,
                    arguments,
                    work_items,
                    max_work_items,
                );
                if exhausted {
                    return (None, true);
                }
                let Some((operand_type, value)) = resolved else {
                    return (None, false);
                };
                literal_operands.push(IrExpressionOperand::Literal {
                    data_type: operand_type,
                    value,
                });
            }

            let Some(value) = super::optimization::evaluate_constant_operation(
                *data_type,
                opcode,
                &literal_operands,
            ) else {
                return (None, false);
            };

            (Some((*data_type, value)), false)
        }
    }
}

/// Применяет только доказанные summaries к результатам FunctionCall.
///
/// IrValueId, тип выражения, исходный opcode и operands сохраняются:
/// меняется только семантика результата, поэтому SourceMap ownership стабилен.
fn propagate_interprocedural_constants(
    ir: &mut VisualIr,
    constant_summaries: &[CrossGraphConstantReturnSummary],
    parameter_summaries: &[CrossGraphParameterReturnSummary],
    expression_summaries: &[CrossGraphExpressionReturnSummary],
    recursive_function_ids: &BTreeSet<String>,
    max_work_items: usize,
) -> (usize, usize, usize, usize, bool, Vec<CrossGraphFunctionDecision>) {
    let functions = ir.functions.iter()
        .map(|function| (function.id.as_str(), function))
        .collect::<BTreeMap<_, _>>();
    let constants = constant_summaries.iter()
        .map(|summary| (summary.function_id.as_str(), summary))
        .collect::<BTreeMap<_, _>>();
    let parameters = parameter_summaries.iter()
        .map(|summary| (summary.function_id.as_str(), summary))
        .collect::<BTreeMap<_, _>>();
    let expression_returns = expression_summaries.iter()
        .map(|summary| (summary.function_id.as_str(), summary))
        .collect::<BTreeMap<_, _>>();

    let mut constant_count = 0usize;
    let mut parameter_count = 0usize;
    let mut expression_count = 0usize;
    let mut work_items = 0usize;
    let mut exhausted = false;
    let mut decisions = Vec::new();

    for graph in &mut ir.graphs {
        let mut known_constants = graph.expressions.expressions.iter()
            .filter_map(|expression| match &expression.kind {
                IrExpressionKind::Constant { value, .. } =>
                    Some((expression.id.clone(), (expression.data_type, value.clone()))),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>();

        // Повторяем проход, чтобы цепочки вызовов сворачивались независимо
        // от порядка expressions в графе.
        loop {
            let mut changed = false;
            for index in 0..graph.expressions.expressions.len() {
                work_items = work_items.saturating_add(1);
                if work_items > max_work_items {
                    exhausted = true;
                    break;
                }

                let expression = &graph.expressions.expressions[index];
                let (opcode, operands) = match &expression.kind {
                    IrExpressionKind::Operation { opcode, operands } =>
                        (opcode.clone(), operands.clone()),
                    _ => continue,
                };
                let IrOpcode::FunctionCall { function_id: Some(callee_id), .. } = &opcode else {
                    continue;
                };
                // Отделяем ID вызываемой функции от opcode: сам opcode далее
                // перемещается в Constant, поэтому ссылка на его поле жить не должна.
                let callee_id = callee_id.clone();
                if recursive_function_ids.contains(&callee_id) {
                    continue;
                }
                let Some(callee) = functions.get(callee_id.as_str()).copied() else {
                    continue;
                };
                if !callee.pure || callee.outputs.len() != 1 {
                    continue;
                }
                let Some(call_operation) = graph.operations.iter().find(|operation| {
                    operation.source_node_id == expression.id.node_id
                        && matches!(&operation.opcode,
                            IrOpcode::FunctionCall { function_id: Some(target), .. } if target == &callee_id)
                }) else {
                    continue;
                };
                let output = &callee.outputs[0];
                let Some(output_pin) = call_operation.pins.iter().find(|pin| {
                    pin.id == expression.id.pin_id
                        && pin.direction == super::ir::IrPinDirection::Output
                        && pin.name.eq_ignore_ascii_case(&output.name)
                        && pin.data_type == output.data_type
                }) else {
                    continue;
                };
                if output_pin.data_type != expression.data_type {
                    continue;
                }

                let (value, action) =
                    if let Some(summary) = constants.get(callee_id.as_str()) {
                        if summary.data_type == ir_type_name(expression.data_type) {
                            (Some(summary.value.clone()), Some("constant-return-propagated"))
                        } else {
                            (None, None)
                        }
                    } else if let Some(summary) = parameters.get(callee_id.as_str()) {
                        if summary.data_type != ir_type_name(expression.data_type) {
                            (None, None)
                        } else {
                            let parameter_pin = callee.inputs.iter().find(|pin| {
                                pin.direction == super::ir::IrPinDirection::Input
                                    && pin.name.eq_ignore_ascii_case(&summary.parameter_name)
                                    && pin.data_type == output.data_type
                            });
                            let argument = parameter_pin.and_then(|parameter_pin| {
                                let call_pin = call_operation.pins.iter().find(|pin| {
                                    pin.direction == super::ir::IrPinDirection::Input
                                        && pin.name.eq_ignore_ascii_case(&parameter_pin.name)
                                        && pin.data_type == parameter_pin.data_type
                                })?;
                                call_operation.data_inputs.iter().find(|input| {
                                    input.target_pin_id == call_pin.id
                                        && input.data_type == parameter_pin.data_type
                                })
                            });
                            let value = argument.and_then(|input| match &input.source {
                                IrDataInputSource::Literal { value } => Some(value.clone()),
                                IrDataInputSource::Connection { source_node_id, source_pin_id } => {
                                    known_constants.get(&IrValueId {
                                        graph_id: graph.id.clone(),
                                        node_id: source_node_id.clone(),
                                        pin_id: source_pin_id.clone(),
                                    }).filter(|(ty, _)| *ty == input.data_type)
                                        .map(|(_, value)| value.clone())
                                }
                                IrDataInputSource::Unbound => None,
                            });
                            (value, Some("parameter-return-propagated"))
                        }
                    } else if let Some(summary) = expression_returns.get(callee_id.as_str()) {
                        if summary.data_type != expression.data_type {
                            (None, None)
                        } else {
                            let (arguments, argument_budget_exhausted) =
                                resolve_constant_call_arguments(
                                    callee,
                                    call_operation,
                                    &graph.id,
                                    &known_constants,
                                    &mut work_items,
                                    max_work_items,
                                );
                            if argument_budget_exhausted {
                                exhausted = true;
                                break;
                            }
                            let Some(arguments) = arguments else {
                                continue;
                            };

                            let (resolved, evaluation_budget_exhausted) =
                                evaluate_constant_return_template(
                                    &summary.template,
                                    &arguments,
                                    &mut work_items,
                                    max_work_items,
                                );
                            if evaluation_budget_exhausted {
                                exhausted = true;
                                break;
                            }

                            let value = resolved.and_then(|(data_type, value)| {
                                (data_type == expression.data_type).then_some(value)
                            });
                            (value, Some("expression-return-propagated"))
                        }
                    } else {
                        (None, None)
                    };

                let Some(value) = value else { continue; };
                let Some(action) = action else { continue; };
                let expression_id = expression.id.clone();
                let expression_type = expression.data_type;
                graph.expressions.expressions[index].kind = IrExpressionKind::Constant {
                    value: value.clone(),
                    opcode,
                    operands,
                };
                known_constants.insert(expression_id.clone(), (expression_type, value));

                match action {
                    "constant-return-propagated" => {
                        constant_count = constant_count.saturating_add(1);
                    }
                    "parameter-return-propagated" => {
                        parameter_count = parameter_count.saturating_add(1);
                    }
                    "expression-return-propagated" => {
                        expression_count = expression_count.saturating_add(1);
                    }
                    _ => {}
                }
                decisions.push(CrossGraphFunctionDecision {
                    function_id: callee_id.clone(),
                    action: action.to_string(),
                    reason: format!("Вызов {}::{} свёрнут по доказанному summary.", graph.id, expression_id.node_id),
                });
                changed = true;
            }
            if exhausted || !changed { break; }
        }
        if exhausted { break; }
    }

    (constant_count, parameter_count, expression_count, work_items, exhausted, decisions)
}

/// Удаляет функции, которые стали недостижимыми после Safe Function Inlining.
///
/// В отличие от полного Cross-Graph pass эта фаза не пересчитывает summaries
/// и не запускает propagation повторно. Она только собирает актуальные
/// FunctionCall targets и доказывает reachability от Event Graph roots.
pub fn run_post_inlining_function_dce(
    ir: &mut VisualIr,
    config: CrossGraphOptimizationConfig,
) -> PostInliningFunctionDceReport {
    let functions_before = ir.functions.len();
    let function_ids = ir.functions.iter()
        .map(|function| function.id.clone())
        .collect::<BTreeSet<_>>();

    let (calls, collection_work_items, collection_budget_exhausted) =
        collect_calls(ir, config.max_work_items);
    let unresolved_calls = calls.iter().filter(|call| call.callee.is_none()).count();
    let exceeds_static_budget = function_ids.len() > config.max_functions
        || calls.len() > config.max_call_edges;

    let remaining_work_items = config.max_work_items.saturating_sub(collection_work_items);
    let (reachable, reachability_work_items, reachability_budget_exhausted) =
        if collection_budget_exhausted || exceeds_static_budget {
            (function_ids.clone(), 0, true)
        } else {
            collect_reachable_functions(&calls, &function_ids, remaining_work_items)
        };

    let work_items = collection_work_items.saturating_add(reachability_work_items);
    let budget_exhausted = collection_budget_exhausted
        || reachability_budget_exhausted
        || exceeds_static_budget;
    let conservative_fallback = budget_exhausted || unresolved_calls > 0;
    let reachable = if conservative_fallback {
        function_ids.clone()
    } else {
        reachable
    };

    let mut removed_function_ids = if conservative_fallback {
        Vec::new()
    } else {
        ir.functions.iter()
            .filter(|function| !reachable.contains(&function.id))
            .map(|function| function.id.clone())
            .collect::<Vec<_>>()
    };
    removed_function_ids.sort();

    if !conservative_fallback {
        ir.functions.retain(|function| reachable.contains(&function.id));
        ir.graphs.retain(|graph| match &graph.kind {
            IrGraphKind::Event => true,
            IrGraphKind::Function { function_id } => reachable.contains(function_id),
        });
    }

    let functions_retained = ir.functions.len();
    PostInliningFunctionDceReport {
        functions_before,
        functions_retained,
        functions_eliminated: functions_before.saturating_sub(functions_retained),
        work_items,
        budget_exhausted,
        conservative_fallback,
        removed_function_ids,
    }
}

/// Использует безопасные лимиты по умолчанию для межграфового анализа.
pub fn run_cross_graph_optimization(ir: &mut VisualIr) -> CrossGraphOptimizationReport {
    run_cross_graph_optimization_with_config(ir, CrossGraphOptimizationConfig::default())
}

/// Строит interprocedural summaries и удаляет функции только при полном анализе.
pub fn run_cross_graph_optimization_with_config(
    ir: &mut VisualIr,
    config: CrossGraphOptimizationConfig,
) -> CrossGraphOptimizationReport {
    let (calls, collection_work_items, call_collection_budget_exhausted) =
        collect_calls(ir, config.max_work_items);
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

    let unresolved_internal_calls = calls.iter().filter(|call| call.callee.is_none()).count();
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

    let exceeds_static_budget = function_ids.len() > config.max_functions
        || edges.len() > config.max_call_edges;
    let remaining_work_items = config.max_work_items.saturating_sub(collection_work_items);
    let (reachable, reachability_work_items, work_budget_exhausted) =
        if exceeds_static_budget || call_collection_budget_exhausted {
            (function_ids.clone(), 0, true)
        } else {
            collect_reachable_functions(&calls, &function_ids, remaining_work_items)
        };
    let analysis_work_items = collection_work_items.saturating_add(reachability_work_items);
    let analysis_budget_exhausted =
        exceeds_static_budget || call_collection_budget_exhausted || work_budget_exhausted;

    // Неизвестный внутренний вызов может ссылаться на любую функцию проекта.
    // Сохраняем всё, пока компилятор не сможет разрешить его однозначно.
    let conservative_fallback = analysis_budget_exhausted || unresolved_internal_calls > 0;
    let reachable = if conservative_fallback {
        function_ids.clone()
    } else {
        reachable
    };

    let (components, side_effects, declared_pure_violations) =
        if analysis_budget_exhausted {
            (Vec::new(), BTreeSet::new(), Vec::new())
        } else {
            let components = strongly_connected_components(&adjacency);
            let side_effects = collect_side_effect_summaries(ir, &calls);
            let violations = ir
                .functions
                .iter()
                .filter(|function| function.pure && side_effects.contains(&function.id))
                .map(|function| function.id.clone())
                .collect::<Vec<_>>();
            (components, side_effects, violations)
        };

    let (constant_return_summaries, return_analysis_work_items, return_analysis_budget_exhausted) =
        if analysis_budget_exhausted {
            (Vec::new(), 0, false)
        } else {
            collect_constant_return_summaries(
                ir,
                &side_effects,
                config.max_work_items.saturating_sub(analysis_work_items),
            )
        };
    let (parameter_return_summaries, parameter_analysis_work_items, parameter_analysis_budget_exhausted) =
        if analysis_budget_exhausted || return_analysis_budget_exhausted {
            (
                Vec::new(),
                0,
                analysis_budget_exhausted || return_analysis_budget_exhausted,
            )
        } else {
            collect_parameter_return_summaries(
                ir,
                &side_effects,
                config.max_work_items
                    .saturating_sub(analysis_work_items)
                    .saturating_sub(return_analysis_work_items),
            )
        };
    let (expression_return_summaries, expression_return_analysis_work_items, expression_return_analysis_budget_exhausted) =
        if analysis_budget_exhausted
            || return_analysis_budget_exhausted
            || parameter_analysis_budget_exhausted
        {
            (
                Vec::new(),
                0,
                analysis_budget_exhausted
                    || return_analysis_budget_exhausted
                    || parameter_analysis_budget_exhausted,
            )
        } else {
            collect_expression_return_summaries(
                ir,
                &side_effects,
                config.max_work_items
                    .saturating_sub(analysis_work_items)
                    .saturating_sub(return_analysis_work_items)
                    .saturating_sub(parameter_analysis_work_items),
            )
        };
    // Рекурсивные SCC исключаются из подстановки: не скрываем циклическую семантику вызовов.
    let recursive_function_ids = components.iter()
        .filter(|component| component.recursive)
        .flat_map(|component| component.function_ids.iter().cloned())
        .collect::<BTreeSet<_>>();

    // Межпроцедурная подстановка использует только summaries, доказанные выше.
    let propagation_budget = config.max_work_items
        .saturating_sub(analysis_work_items)
        .saturating_sub(return_analysis_work_items)
        .saturating_sub(parameter_analysis_work_items)
        .saturating_sub(expression_return_analysis_work_items);
    let (
        constant_return_propagations,
        parameter_return_propagations,
        expression_return_propagations,
        propagation_work_items,
        propagation_budget_exhausted,
        propagation_decisions,
    ) = if analysis_budget_exhausted
        || return_analysis_budget_exhausted
        || parameter_analysis_budget_exhausted
        || expression_return_analysis_budget_exhausted
    {
        (0, 0, 0, 0, false, Vec::new())
    } else {
        propagate_interprocedural_constants(
            ir,
            &constant_return_summaries,
            &parameter_return_summaries,
            &expression_return_summaries,
            &recursive_function_ids,
            propagation_budget,
        )
    };

    let recursive_components = components.iter().filter(|component| component.recursive).count();
    let mut decisions = propagation_decisions;
    for function in &ir.functions {
        if !reachable.contains(&function.id) {
            decisions.push(CrossGraphFunctionDecision {
                function_id: function.id.clone(),
                action: "function-eliminated".to_string(),
                reason: "Функция не достижима ни из одного Event Graph и не вызывается достижимой функцией.".to_string(),
            });
        } else if conservative_fallback {
            decisions.push(CrossGraphFunctionDecision {
                function_id: function.id.clone(),
                action: "function-preserved".to_string(),
                reason: if analysis_budget_exhausted {
                    "Функция сохранена: межграфовый анализ достиг безопасного лимита.".to_string()
                } else {
                    "Функция сохранена: в проекте присутствует неразрешённый внутренний вызов.".to_string()
                },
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
        declared_pure_violations,
        edges,
        components,
        decisions,
        unresolved_internal_calls,
        analysis_work_items,
        analysis_budget_exhausted,
        conservative_fallback,
        call_collection_budget_exhausted,
        constant_return_summaries,
        return_analysis_work_items,
        return_analysis_budget_exhausted,
        parameter_return_summaries,
        parameter_analysis_work_items,
        parameter_analysis_budget_exhausted,
        expression_return_summaries: expression_return_summaries.len(),
        expression_return_analysis_work_items,
        expression_return_analysis_budget_exhausted,
        expression_return_propagations,
        constant_return_propagations,
        parameter_return_propagations,
        propagation_work_items,
        propagation_budget_exhausted,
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
            structs: Vec::new(),
            functions,
            graphs,
        }
    }

    #[test]
    fn post_inlining_dce_removes_function_after_its_last_call_was_inlined() {
        let dead_function = function("fn_dead", true);
        let event_graph = graph("eventGraph", IrGraphKind::Event, Vec::new());
        let function_graph = graph(
            "function:fn_dead",
            IrGraphKind::Function { function_id: "fn_dead".to_string() },
            Vec::new(),
        );
        let mut ir = project(vec![dead_function], vec![event_graph, function_graph]);

        let report = run_post_inlining_function_dce(
            &mut ir,
            CrossGraphOptimizationConfig::default(),
        );

        assert_eq!(report.functions_before, 1);
        assert_eq!(report.functions_retained, 0);
        assert_eq!(report.functions_eliminated, 1);
        assert_eq!(report.removed_function_ids, vec!["fn_dead"]);
        assert!(ir.functions.is_empty());
        assert!(!ir.graphs.iter().any(|graph| graph.id == "function:fn_dead"));
    }

    #[test]
    fn post_inlining_dce_keeps_transitive_function_dependencies() {
        let root = function("fn_root", true);
        let leaf = function("fn_leaf", true);
        let event_graph = graph("eventGraph", IrGraphKind::Event, vec![
            call("eventGraph", "event_call", "fn_root"),
        ]);
        let root_graph = graph(
            "function:fn_root",
            IrGraphKind::Function { function_id: "fn_root".to_string() },
            vec![call("function:fn_root", "nested_call", "fn_leaf")],
        );
        let leaf_graph = graph(
            "function:fn_leaf",
            IrGraphKind::Function { function_id: "fn_leaf".to_string() },
            Vec::new(),
        );
        let mut ir = project(vec![root, leaf], vec![event_graph, root_graph, leaf_graph]);

        let report = run_post_inlining_function_dce(
            &mut ir,
            CrossGraphOptimizationConfig::default(),
        );

        assert_eq!(report.functions_eliminated, 0);
        assert_eq!(ir.functions.len(), 2);
    }

    #[test]
    fn post_inlining_dce_preserves_every_function_for_unresolved_calls() {
        let unused = function("fn_unused", true);
        let event_graph = graph(
            "eventGraph",
            IrGraphKind::Event,
            vec![operation(
                "eventGraph",
                "unknown_call",
                IrOpcode::FunctionCall {
                    function_id: None,
                    symbol: "UnknownInternal".to_string(),
                },
            )],
        );
        let unused_graph = graph(
            "function:fn_unused",
            IrGraphKind::Function { function_id: "fn_unused".to_string() },
            Vec::new(),
        );
        let mut ir = project(vec![unused], vec![event_graph, unused_graph]);

        let report = run_post_inlining_function_dce(
            &mut ir,
            CrossGraphOptimizationConfig::default(),
        );

        assert!(report.conservative_fallback);
        assert_eq!(report.functions_eliminated, 0);
        assert_eq!(ir.functions.len(), 1);
    }

    #[test]
    fn post_inlining_dce_disables_removal_when_static_budget_is_exceeded() {
        let unused = function("fn_unused", true);
        let mut ir = project(
            vec![unused],
            vec![
                graph("eventGraph", IrGraphKind::Event, Vec::new()),
                graph(
                    "function:fn_unused",
                    IrGraphKind::Function { function_id: "fn_unused".to_string() },
                    Vec::new(),
                ),
            ],
        );

        let report = run_post_inlining_function_dce(
            &mut ir,
            CrossGraphOptimizationConfig {
                max_functions: 0,
                ..CrossGraphOptimizationConfig::default()
            },
        );

        assert!(report.budget_exhausted);
        assert!(report.conservative_fallback);
        assert_eq!(report.functions_eliminated, 0);
        assert_eq!(ir.functions.len(), 1);
    }

    #[test]
    fn summarizes_literal_return_for_pure_linear_function() {
        use crate::visual::compiler::ir::{
            IrDataInput, IrDataInputSource, IrPinDirection, IrType, IrBlockId,
            IrBasicBlock, IrBlockTarget,
        };

        let mut pure_function = function("constant", true);
        pure_function.outputs.push(IrPin {
            id: "return_value".to_string(),
            name: "Value".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut entry = operation("function:constant", "entry", IrOpcode::Entry);
        entry.pins.push(IrPin {
            id: "then".to_string(),
            name: "Then".to_string(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut ret = operation("function:constant", "return", IrOpcode::Return);
        ret.pins.push(IrPin {
            id: "in".to_string(),
            name: "In".to_string(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.pins.push(IrPin {
            id: "return_value".to_string(),
            name: "Value".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.data_inputs.push(IrDataInput {
            target_pin_id: "return_value".to_string(),
            data_type: IrType::Integer,
            source: IrDataInputSource::Literal { value: "42".to_string() },
        });
        entry.id.graph_id = "function:constant".to_string();
        let entry_id = IrBlockId { graph_id: "function:constant".to_string(), node_id: "entry".to_string() };
        let return_id = IrBlockId { graph_id: "function:constant".to_string(), node_id: "return".to_string() };
        let mut function_graph = graph(
            "function:constant",
            IrGraphKind::Function { function_id: "constant".to_string() },
            vec![entry, ret],
        );
        function_graph.control_flow.entry_blocks.push(entry_id.clone());
        function_graph.control_flow.blocks = vec![
            IrBasicBlock {
                id: entry_id,
                operation_id: function_graph.operations[0].id.clone(),
                terminator: IrTerminator::Jump {
                    target: IrBlockTarget { block_id: return_id.clone(), source_pin_id: "then".to_string(), target_pin_id: "in".to_string(),},
                },
            },
            IrBasicBlock {
                id: return_id,
                operation_id: function_graph.operations[1].id.clone(),
                terminator: IrTerminator::Return,
            },
        ];
        let ir = project(vec![pure_function], vec![function_graph]);
        let (summaries, work_items, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 10);

        assert!(!exhausted);
        assert_eq!(work_items, 2);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "constant");
        assert_eq!(summaries[0].data_type, "integer");
        assert_eq!(summaries[0].value, "42");
    }

    #[test]
    fn summarizes_direct_entry_parameter_return_for_pure_function() {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInputSource, IrPinDirection, IrType,
        };

        let mut identity = function("identity", true);
        identity.inputs.push(IrPin {
            id: "input_value".to_string(),
            name: "Value".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        identity.outputs.push(IrPin {
            id: "return_value".to_string(),
            name: "Result".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});

        let mut entry = operation("function:identity", "entry", IrOpcode::Entry);
        entry.pins.push(IrPin {
            id: "then".to_string(),
            name: "Then".to_string(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        entry.pins.push(IrPin {
            id: "entry_value".to_string(),
            name: "Value".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut ret = operation("function:identity", "return", IrOpcode::Return);
        ret.pins.push(IrPin {
            id: "in".to_string(),
            name: "In".to_string(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.pins.push(IrPin {
            id: "return_value".to_string(),
            name: "Result".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.data_inputs.push(IrDataInput {
            target_pin_id: "return_value".to_string(),
            data_type: IrType::Integer,
            source: IrDataInputSource::Connection {
                source_node_id: "entry".to_string(),
                source_pin_id: "entry_value".to_string(),
            },
        });

        let entry_id = IrBlockId {
            graph_id: "function:identity".to_string(),
            node_id: "entry".to_string(),
        };
        let return_id = IrBlockId {
            graph_id: "function:identity".to_string(),
            node_id: "return".to_string(),
        };
        let mut function_graph = graph(
            "function:identity",
            IrGraphKind::Function {
                function_id: "identity".to_string(),
            },
            vec![entry, ret],
        );
        function_graph.control_flow.entry_blocks.push(entry_id.clone());
        function_graph.control_flow.blocks = vec![
            IrBasicBlock {
                id: entry_id,
                operation_id: function_graph.operations[0].id.clone(),
                terminator: IrTerminator::Jump {
                    target: IrBlockTarget {
                        block_id: return_id.clone(),
                        source_pin_id: "then".to_string(),
                    
                        target_pin_id: "in".to_string(),},
                },
            },
            IrBasicBlock {
                id: return_id,
                operation_id: function_graph.operations[1].id.clone(),
                terminator: IrTerminator::Return,
            },
        ];

        let ir = project(vec![identity], vec![function_graph]);
        let (summaries, work_items, exhausted) =
            collect_parameter_return_summaries(&ir, &BTreeSet::new(), 10);

        assert!(!exhausted);
        assert_eq!(work_items, 2);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "identity");
        assert_eq!(summaries[0].parameter_name, "Value");
        assert_eq!(summaries[0].data_type, "integer");
        assert_eq!(summaries[0].return_count, 1);

        // Общий бюджет останавливает анализ без выдачи частичных summaries.
        let (partial_summaries, budget_work_items, budget_exhausted) =
            collect_parameter_return_summaries(&ir, &BTreeSet::new(), 1);
        assert!(partial_summaries.is_empty());
        assert_eq!(budget_work_items, 2);
        assert!(budget_exhausted);
    }

    #[test]
    fn refuses_constant_return_summary_for_effectful_function() {
        use crate::visual::compiler::ir::IrType;

        let mut pure_function = function("effectful", true);
        pure_function.outputs.push(IrPin {
            id: "return_value".to_string(),
            name: "Value".to_string(),
            data_type: IrType::Integer,
            direction: super::super::ir::IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let ir = project(
            vec![pure_function],
            vec![graph(
                "function:effectful",
                IrGraphKind::Function { function_id: "effectful".to_string() },
                vec![operation("function:effectful", "native", IrOpcode::Print)],
            )],
        );
        let mut effects = BTreeSet::new();
        effects.insert("effectful".to_string());
        let (summaries, _, exhausted) =
            collect_constant_return_summaries(&ir, &effects, 10);

        assert!(!exhausted);
        assert!(summaries.is_empty());
    }

    #[test]
    fn return_analysis_stops_at_its_work_budget() {
        let ir = project(Vec::new(), vec![]);
        let (summaries, work_items, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 0);

        assert!(!exhausted);
        assert_eq!(work_items, 0);
        assert!(summaries.is_empty());
    }

    #[test]
    fn propagates_constant_return_and_preserves_expression_identity() {
        use crate::visual::compiler::ir::{IrExpression, IrPinDirection, IrType, IrValueId};

        let mut callee = function("constant", true);
        callee.outputs.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut call_operation = call("eventGraph", "constant_call", "constant");
        call_operation.pins.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut event = graph("eventGraph", IrGraphKind::Event, vec![call_operation]);
        let id = IrValueId { graph_id: "eventGraph".into(), node_id: "constant_call".into(), pin_id: "result".into() };
        event.expressions.expressions.push(IrExpression {
            id: id.clone(), data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id: Some("constant".into()), symbol: "constant".into() },
                operands: Vec::new(),
            },
        });
        let mut ir = project(vec![callee], vec![event]);
        let (constants, parameters, _, _, exhausted, _) = propagate_interprocedural_constants(
            &mut ir,
            &[CrossGraphConstantReturnSummary {
                function_id: "constant".into(), data_type: "integer".into(), value: "42".into(), return_count: 1,
            }],
            &[],
            &[],
            &BTreeSet::new(),
            100,
        );
        assert_eq!(constants, 1);
        assert_eq!(parameters, 0);
        assert!(!exhausted);
        let expression = &ir.graphs[0].expressions.expressions[0];
        assert_eq!(expression.id, id);
        assert!(matches!(&expression.kind,
            IrExpressionKind::Constant { value, opcode: IrOpcode::FunctionCall { .. }, .. } if value == "42"));
    }

    #[test]
    fn propagates_identity_return_from_literal_argument_by_pin_name() {
        use crate::visual::compiler::ir::{IrDataInputSource, IrExpression, IrExpressionOperand, IrPinDirection, IrType, IrValueId};

        let mut callee = function("identity", true);
        callee.inputs.push(IrPin {
            id: "value".into(), name: "Value".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        callee.outputs.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut call_operation = call("eventGraph", "identity_call", "identity");
        call_operation.pins = vec![
            IrPin { id: "argument".into(), name: "Value".into(), data_type: IrType::Integer, direction: IrPinDirection::Input, 
                container_kind: None,
                structure_id: None,},
            IrPin { id: "result".into(), name: "Result".into(), data_type: IrType::Integer, direction: IrPinDirection::Output, 
                container_kind: None,
                structure_id: None,},
        ];
        call_operation.data_inputs.push(IrDataInput {
            target_pin_id: "argument".into(), data_type: IrType::Integer,
            source: IrDataInputSource::Literal { value: "17".into() },
        });
        let mut event = graph("eventGraph", IrGraphKind::Event, vec![call_operation]);
        event.expressions.expressions.push(IrExpression {
            id: IrValueId { graph_id: "eventGraph".into(), node_id: "identity_call".into(), pin_id: "result".into() },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id: Some("identity".into()), symbol: "identity".into() },
                operands: vec![IrExpressionOperand::Literal { data_type: IrType::Integer, value: "17".into() }],
            },
        });
        let mut ir = project(vec![callee], vec![event]);
        let (_, propagated, _, _, exhausted, _) = propagate_interprocedural_constants(
            &mut ir,
            &[],
            &[CrossGraphParameterReturnSummary {
                function_id: "identity".into(), parameter_name: "Value".into(),
                data_type: "integer".into(), return_count: 1,
            }],
            &[],
            &BTreeSet::new(),
            100,
        );
        assert_eq!(propagated, 1);
        assert!(!exhausted);
        assert!(matches!(&ir.graphs[0].expressions.expressions[0].kind,
            IrExpressionKind::Constant { value, .. } if value == "17"));
    }

    fn pure_sum_project(
        right_source: crate::visual::compiler::ir::IrDataInputSource,
    ) -> VisualIr {
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInput,
            IrDataInputSource, IrExpression, IrExpressionOperand, IrPinDirection, IrType,
            IrValueId,
        };

        let mut sum = function("sum", true);
        sum.inputs = vec![
            IrPin {
                id: "input_left".to_string(),
                name: "left".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "input_right".to_string(),
                name: "right".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
        ];
        sum.outputs.push(IrPin {
            id: "output_result".to_string(),
            name: "result".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});

        let graph_id = "function:sum";
        let mut entry = operation(graph_id, "sum_entry", IrOpcode::Entry);
        entry.pins = vec![
            IrPin {
                id: "then".to_string(),
                name: "Then".to_string(),
                data_type: IrType::Execution,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "entry_left".to_string(),
                name: "left".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "entry_right".to_string(),
                name: "right".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
        ];

        let mut add = operation(
            graph_id,
            "sum_add",
            IrOpcode::Arithmetic(ArithmeticOperation::Add),
        );
        add.pins = vec![
            IrPin {
                id: "add_a".to_string(),
                name: "A".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "add_b".to_string(),
                name: "B".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "add_result".to_string(),
                name: "Result".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
        ];
        add.data_inputs = vec![
            IrDataInput {
                target_pin_id: "add_a".to_string(),
                data_type: IrType::Integer,
                source: IrDataInputSource::Connection {
                    source_node_id: "sum_entry".to_string(),
                    source_pin_id: "entry_left".to_string(),
                },
            },
            IrDataInput {
                target_pin_id: "add_b".to_string(),
                data_type: IrType::Integer,
                source: IrDataInputSource::Connection {
                    source_node_id: "sum_entry".to_string(),
                    source_pin_id: "entry_right".to_string(),
                },
            },
        ];

        let mut ret = operation(graph_id, "sum_return", IrOpcode::Return);
        ret.pins.push(IrPin {
            id: "in".to_string(),
            name: "In".to_string(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.pins.push(IrPin {
            id: "return_result".to_string(),
            name: "result".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        ret.data_inputs.push(IrDataInput {
            target_pin_id: "return_result".to_string(),
            data_type: IrType::Integer,
            source: IrDataInputSource::Connection {
                source_node_id: "sum_add".to_string(),
                source_pin_id: "add_result".to_string(),
            },
        });

        let entry_id = IrBlockId {
            graph_id: graph_id.to_string(),
            node_id: "sum_entry".to_string(),
        };
        let add_id = IrBlockId {
            graph_id: graph_id.to_string(),
            node_id: "sum_add".to_string(),
        };
        let return_id = IrBlockId {
            graph_id: graph_id.to_string(),
            node_id: "sum_return".to_string(),
        };

        let mut function_graph = graph(
            graph_id,
            IrGraphKind::Function {
                function_id: "sum".to_string(),
            },
            vec![entry, add, ret],
        );
        function_graph.expressions.expressions = vec![
            IrExpression {
                id: IrValueId {
                    graph_id: graph_id.to_string(),
                    node_id: "sum_entry".to_string(),
                    pin_id: "entry_left".to_string(),
                },
                data_type: IrType::Integer,
                kind: IrExpressionKind::EntryParameter {
                    function_id: "sum".to_string(),
                    parameter_name: "left".to_string(),
                },
            },
            IrExpression {
                id: IrValueId {
                    graph_id: graph_id.to_string(),
                    node_id: "sum_entry".to_string(),
                    pin_id: "entry_right".to_string(),
                },
                data_type: IrType::Integer,
                kind: IrExpressionKind::EntryParameter {
                    function_id: "sum".to_string(),
                    parameter_name: "right".to_string(),
                },
            },
            IrExpression {
                id: IrValueId {
                    graph_id: graph_id.to_string(),
                    node_id: "sum_add".to_string(),
                    pin_id: "add_result".to_string(),
                },
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                    operands: vec![
                        IrExpressionOperand::Value(IrValueId {
                            graph_id: graph_id.to_string(),
                            node_id: "sum_entry".to_string(),
                            pin_id: "entry_left".to_string(),
                        }),
                        IrExpressionOperand::Value(IrValueId {
                            graph_id: graph_id.to_string(),
                            node_id: "sum_entry".to_string(),
                            pin_id: "entry_right".to_string(),
                        }),
                    ],
                },
            },
        ];
        function_graph.control_flow.entry_blocks.push(entry_id.clone());
        function_graph.control_flow.blocks = vec![
            IrBasicBlock {
                id: entry_id,
                operation_id: function_graph.operations[0].id.clone(),
                terminator: IrTerminator::Jump {
                    target: IrBlockTarget {
                        block_id: add_id.clone(),
                        source_pin_id: "exec_add".to_string(),
                    
                        target_pin_id: "in".to_string(),},
                },
            },
            IrBasicBlock {
                id: add_id,
                operation_id: function_graph.operations[1].id.clone(),
                terminator: IrTerminator::Jump {
                    target: IrBlockTarget {
                        block_id: return_id.clone(),
                        source_pin_id: "exec_return".to_string(),
                    
                        target_pin_id: "in".to_string(),},
                },
            },
            IrBasicBlock {
                id: return_id,
                operation_id: function_graph.operations[2].id.clone(),
                terminator: IrTerminator::Return,
            },
        ];

        let mut call_operation = call("eventGraph", "sum_call", "sum");
        call_operation.pins = vec![
            IrPin {
                id: "call_left".to_string(),
                name: "left".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "call_right".to_string(),
                name: "right".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,},
            IrPin {
                id: "call_result".to_string(),
                name: "result".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,},
        ];
        call_operation.data_inputs = vec![
            IrDataInput {
                target_pin_id: "call_left".to_string(),
                data_type: IrType::Integer,
                source: IrDataInputSource::Literal {
                    value: "19".to_string(),
                },
            },
            IrDataInput {
                target_pin_id: "call_right".to_string(),
                data_type: IrType::Integer,
                source: right_source,
            },
        ];

        let mut event_graph = graph(
            "eventGraph",
            IrGraphKind::Event,
            vec![call_operation],
        );
        event_graph.expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "sum_call".to_string(),
                pin_id: "call_result".to_string(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall {
                    function_id: Some("sum".to_string()),
                    symbol: "sum".to_string(),
                },
                operands: vec![
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "19".to_string(),
                    },
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "23".to_string(),
                    },
                ],
            },
        });
        event_graph.expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "event_value".to_string(),
                pin_id: "right".to_string(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::EventParameter {
                event_kind: "event_connect".to_string(),
                parameter_name: "right".to_string(),
            },
        });

        project(vec![sum], vec![event_graph, function_graph])
    }

    fn add_branching_return_path(graph: &mut IrGraph, alternate_return_id: &str) {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource,
            IrEdge, IrEdgeKind, IrExpressionOperand, IrPin, IrPinDirection, IrTerminator, IrType,
        };

        let graph_id = graph.id.clone();
        let entry_index = graph.operations.iter()
            .position(|operation| matches!(&operation.opcode, IrOpcode::Entry))
            .expect("Entry operation");
        let return_index = graph.operations.iter()
            .position(|operation| matches!(&operation.opcode, IrOpcode::Return))
            .expect("Return operation");

        // Arithmetic остается Pure Data Node и не получает искусственный CFG block.
        let mut entry = graph.operations[entry_index].clone();
        entry.pins.insert(0, IrPin {
            id: "then".into(),
            name: "Then".into(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        graph.operations[entry_index] = entry.clone();

        let mut first_return = graph.operations[return_index].clone();
        first_return.pins.insert(0, IrPin {
            id: "in".into(),
            name: "In".into(),
            data_type: IrType::Execution,
            direction: IrPinDirection::Input,
        
            container_kind: None,
            structure_id: None,});
        graph.operations[return_index] = first_return.clone();

        let mut alternate_return = first_return.clone();
        alternate_return.id.node_id = alternate_return_id.to_string();
        alternate_return.source_node_id = alternate_return_id.to_string();
        alternate_return.title = "Return".to_string();

        let mut branch = operation(&graph_id, "sum_branch", IrOpcode::Branch);
        branch.pins = vec![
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
        ];
        branch.data_inputs = vec![IrDataInput {
            target_pin_id: "condition".into(),
            data_type: IrType::Boolean,
            source: IrDataInputSource::Literal { value: "true".into() },
        }];

        let branch_id = IrBlockId {
            graph_id: graph_id.clone(),
            node_id: branch.source_node_id.clone(),
        };
        let entry_id = IrBlockId {
            graph_id: graph_id.clone(),
            node_id: entry.source_node_id.clone(),
        };
        let first_return_id = IrBlockId {
            graph_id: graph_id.clone(),
            node_id: first_return.source_node_id.clone(),
        };
        let alternate_id = IrBlockId {
            graph_id: graph_id.clone(),
            node_id: alternate_return_id.to_string(),
        };

        let Some(entry_block) = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id == entry_id) else {
            panic!("Entry BasicBlock");
        };
        entry_block.terminator = IrTerminator::Jump {
            target: IrBlockTarget {
                block_id: branch_id.clone(),
                source_pin_id: "then".into(),
            
                target_pin_id: "in".to_string(),},
        };

        // CFG содержит только исполняемые узлы; арифметика остается в expression graph.
        graph.control_flow.blocks.retain(|block| block.id.node_id != "sum_add");
        graph.control_flow.blocks.push(IrBasicBlock {
            id: branch_id.clone(),
            operation_id: branch.id.clone(),
            terminator: IrTerminator::Branch {
                condition: IrExpressionOperand::Literal {
                    data_type: IrType::Boolean,
                    value: "true".into(),
                },
                then_target: Some(IrBlockTarget {
                    block_id: first_return_id.clone(),
                    source_pin_id: "true".into(),
                
                    target_pin_id: "in".to_string(),}),
                else_target: Some(IrBlockTarget {
                    block_id: alternate_id.clone(),
                    source_pin_id: "false".into(),
                
                    target_pin_id: "in".to_string(),}),
            },
        });
        graph.control_flow.blocks.push(IrBasicBlock {
            id: alternate_id.clone(),
            operation_id: alternate_return.id.clone(),
            terminator: IrTerminator::Return,
        });

        graph.edges.extend([
            IrEdge {
                id: "sum-entry-branch".into(),
                from_node: entry.source_node_id.clone(),
                from_pin: "then".into(),
                to_node: branch.source_node_id.clone(),
                to_pin: "in".into(),
                kind: IrEdgeKind::Execution,
            },
            IrEdge {
                id: "sum-branch-true-return".into(),
                from_node: branch.source_node_id.clone(),
                from_pin: "true".into(),
                to_node: first_return_id.node_id.clone(),
                to_pin: "in".into(),
                kind: IrEdgeKind::Execution,
            },
            IrEdge {
                id: "sum-branch-false-return".into(),
                from_node: branch.source_node_id.clone(),
                from_pin: "false".into(),
                to_node: alternate_return_id.to_string(),
                to_pin: "in".into(),
                kind: IrEdgeKind::Execution,
            },
        ]);

        graph.operations.push(branch);
        graph.operations.push(alternate_return);
    }

    fn convert_branch_to_sequence(graph: &mut IrGraph) {
        use crate::visual::compiler::ir::{
            IrBlockId, IrBlockTarget, IrPin, IrPinDirection, IrTerminator, IrType,
        };

        let graph_id = graph.id.clone();
        let sequence = graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_branch")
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
        let sequence_id = sequence.source_node_id.clone();

        for edge in graph.edges.iter_mut().filter(|edge| {
            edge.kind == crate::visual::compiler::ir::IrEdgeKind::Execution
                && edge.from_node == sequence_id
        }) {
            edge.from_pin = match edge.id.as_str() {
                "sum-branch-true-return" => "then_0".into(),
                "sum-branch-false-return" => "then_1".into(),
                _ => panic!("Unknown Sequence edge {}", edge.id),
            };
        }

        let Some(block) = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == sequence_id) else {
            panic!("Sequence block");
        };
        block.terminator = IrTerminator::Sequence {
            targets: vec![
                IrBlockTarget {
                    block_id: IrBlockId {
                        graph_id: graph_id.clone(),
                        node_id: "sum_return".into(),
                    },
                    source_pin_id: "then_0".into(),
                
                    target_pin_id: "in".to_string(),},
                IrBlockTarget {
                    block_id: IrBlockId {
                        graph_id,
                        node_id: "sum_return_alt".into(),
                    },
                    source_pin_id: "then_1".into(),
                
                    target_pin_id: "in".to_string(),},
            ],
        };
    }

    #[test]
    fn summarizes_expression_returns_with_data_only_operation_outside_cfg() {
        use crate::visual::compiler::ir::{
            IrBlockId, IrBlockTarget, IrDataInputSource, IrTerminator,
        };

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        let return_id = IrBlockId {
            graph_id: graph.id.clone(),
            node_id: "sum_return".into(),
        };
        let Some(entry_block) = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == "sum_entry") else {
            panic!("Entry BasicBlock");
        };
        entry_block.terminator = IrTerminator::Jump {
            target: IrBlockTarget {
                block_id: return_id,
                source_pin_id: "exec_return".into(),
            
                target_pin_id: "in".to_string(),},
        };
        graph.control_flow.blocks.retain(|block| block.id.node_id != "sum_add");

        let (summaries, _, exhausted) =
            collect_expression_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "sum");
        assert!(summaries[0].template.contains_operation());
    }

    #[test]
    fn summarizes_identical_literal_returns_across_branching_cfg() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return")
            .expect("Return operation")
            .data_inputs[0].source = IrDataInputSource::Literal { value: "42".into() };
        add_branching_return_path(graph, "sum_return_alt");

        let (summaries, _, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "sum");
        assert_eq!(summaries[0].data_type, "integer");
        assert_eq!(summaries[0].value, "42");
        assert_eq!(summaries[0].return_count, 2);
    }

    #[test]
    fn rejects_literal_summary_when_branch_returns_different_values() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return")
            .expect("First Return")
            .data_inputs[0].source = IrDataInputSource::Literal { value: "42".into() };
        add_branching_return_path(graph, "sum_return_alt");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return_alt")
            .expect("Second Return")
            .data_inputs[0].source = IrDataInputSource::Literal { value: "43".into() };

        let (summaries, _, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert!(summaries.is_empty());
    }

    #[test]
    fn summarizes_same_entry_parameter_across_branching_cfg() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return")
            .expect("Return operation")
            .data_inputs[0].source = IrDataInputSource::Connection {
                source_node_id: "sum_entry".into(),
                source_pin_id: "entry_left".into(),
            };
        add_branching_return_path(graph, "sum_return_alt");

        let (summaries, _, exhausted) =
            collect_parameter_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "sum");
        assert_eq!(summaries[0].parameter_name, "left");
        assert_eq!(summaries[0].return_count, 2);
    }

    #[test]
    fn summarizes_identical_expression_returns_across_branching_cfg() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        add_branching_return_path(graph, "sum_return_alt");

        let (summaries, _, exhausted) =
            collect_expression_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].function_id, "sum");
        assert_eq!(summaries[0].data_type, IrType::Integer);
        assert!(summaries[0].template.contains_operation());
    }

    #[test]
    fn summarizes_identical_literal_returns_across_sequence_cfg() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return")
            .expect("Return operation")
            .data_inputs[0].source = IrDataInputSource::Literal { value: "42".into() };
        add_branching_return_path(graph, "sum_return_alt");
        convert_branch_to_sequence(graph);

        let (summaries, _, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].value, "42");
        assert_eq!(summaries[0].return_count, 2);
    }

    #[test]
    fn branching_return_analysis_stops_at_shared_work_budget() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let mut ir = pure_sum_project(IrDataInputSource::Literal { value: "23".into() });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        graph.operations.iter_mut()
            .find(|operation| operation.source_node_id == "sum_return")
            .expect("Return operation")
            .data_inputs[0].source = IrDataInputSource::Literal { value: "42".into() };
        add_branching_return_path(graph, "sum_return_alt");

        let (summaries, work_items, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 2);

        assert!(summaries.is_empty());
        assert_eq!(work_items, 3);
        assert!(exhausted);
    }

    #[test]
    fn rejects_cyclic_control_flow_in_return_summary_analysis() {
        use crate::visual::compiler::ir::{IrBlockId, IrBlockTarget, IrTerminator};

        let mut ir = pure_sum_project(crate::visual::compiler::ir::IrDataInputSource::Literal {
            value: "23".into(),
        });
        let graph = ir.graphs.iter_mut()
            .find(|graph| graph.id == "function:sum")
            .expect("Function Graph");
        add_branching_return_path(graph, "sum_return_alt");
        let graph_id = graph.id.clone();
        let Some(branch) = graph.control_flow.blocks.iter_mut()
            .find(|block| block.id.node_id == "sum_branch") else {
            panic!("Branch block");
        };
        branch.terminator = IrTerminator::Branch {
            condition: crate::visual::compiler::ir::IrExpressionOperand::Literal {
                data_type: crate::visual::compiler::ir::IrType::Boolean,
                value: "true".into(),
            },
            then_target: Some(IrBlockTarget {
                block_id: IrBlockId {
                    graph_id: graph_id.clone(),
                    node_id: "sum_return".into(),
                },
                source_pin_id: "true".into(),
            
                target_pin_id: "in".to_string(),}),
            else_target: Some(IrBlockTarget {
                block_id: IrBlockId {
                    graph_id,
                    node_id: "sum_branch".into(),
                },
                source_pin_id: "false".into(),
            
                target_pin_id: "in".to_string(),}),
        };

        let (summaries, _, exhausted) =
            collect_constant_return_summaries(&ir, &BTreeSet::new(), 100);

        assert!(!exhausted);
        assert!(summaries.is_empty());
    }

    #[test]
    fn propagates_pure_expression_return_with_multiple_constant_arguments() {
        use crate::visual::compiler::ir::{IrDataInputSource, IrExpressionKind, IrType};

        let mut ir = pure_sum_project(IrDataInputSource::Literal {
            value: "23".to_string(),
        });
        let original_id = ir.graphs[0].expressions.expressions[0].id.clone();

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.expression_return_summaries, 1);
        assert_eq!(report.expression_return_propagations, 1);
        assert!(report.expression_return_analysis_work_items > 0);
        assert!(!report.expression_return_analysis_budget_exhausted);
        assert!(!report.propagation_budget_exhausted);

        let expression = ir.graphs[0].expressions.expressions
            .iter()
            .find(|expression| expression.id == original_id)
            .expect("Expression ID должен сохраниться");
        assert_eq!(expression.data_type, IrType::Integer);
        assert!(matches!(
            &expression.kind,
            IrExpressionKind::Constant {
                value,
                opcode: IrOpcode::FunctionCall { .. },
                ..
            } if value == "42"
        ));
    }

    #[test]
    fn does_not_propagate_expression_return_when_one_argument_is_dynamic() {
        use crate::visual::compiler::ir::{IrDataInputSource, IrExpressionKind};

        let mut ir = pure_sum_project(IrDataInputSource::Connection {
            source_node_id: "event_value".to_string(),
            source_pin_id: "right".to_string(),
        });
        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.expression_return_summaries, 1);
        assert_eq!(report.expression_return_propagations, 0);
        let expression = ir.graphs[0].expressions.expressions
            .iter()
            .find(|expression| expression.id.node_id == "sum_call")
            .expect("FunctionCall expression должен сохраниться");
        assert!(matches!(&expression.kind, IrExpressionKind::Operation { .. }));
    }

    #[test]
    fn expression_return_analysis_stops_at_its_work_budget() {
        use crate::visual::compiler::ir::IrDataInputSource;

        let ir = pure_sum_project(IrDataInputSource::Literal {
            value: "23".to_string(),
        });
        let (summaries, work_items, exhausted) =
            collect_expression_return_summaries(&ir, &BTreeSet::new(), 0);

        assert!(summaries.is_empty());
        assert_eq!(work_items, 1);
        assert!(exhausted);
    }

    #[test]
    fn does_not_propagate_recursive_function_summaries() {
        use crate::visual::compiler::ir::{IrExpression, IrPinDirection, IrType, IrValueId};

        let mut callee = function("recursive", true);
        callee.outputs.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut call_operation = call("eventGraph", "recursive_call", "recursive");
        call_operation.pins.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut event = graph("eventGraph", IrGraphKind::Event, vec![call_operation]);
        event.expressions.expressions.push(IrExpression {
            id: IrValueId { graph_id: "eventGraph".into(), node_id: "recursive_call".into(), pin_id: "result".into() },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id: Some("recursive".into()), symbol: "recursive".into() },
                operands: Vec::new(),
            },
        });
        let mut ir = project(vec![callee], vec![event]);
        let (count, _, _, _, _, _) = propagate_interprocedural_constants(
            &mut ir,
            &[CrossGraphConstantReturnSummary {
                function_id: "recursive".into(), data_type: "integer".into(), value: "1".into(), return_count: 1,
            }],
            &[],
            &[],
            &BTreeSet::from(["recursive".to_string()]),
            100,
        );
        assert_eq!(count, 0);
        assert!(matches!(&ir.graphs[0].expressions.expressions[0].kind, IrExpressionKind::Operation { .. }));
    }

    #[test]
    fn bounds_interprocedural_propagation_work_items() {
        use crate::visual::compiler::ir::{IrExpression, IrPinDirection, IrType, IrValueId};

        let mut callee = function("constant", true);
        callee.outputs.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut call_operation = call("eventGraph", "budget_call", "constant");
        call_operation.pins.push(IrPin {
            id: "result".into(), name: "Result".into(), data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});
        let mut event = graph("eventGraph", IrGraphKind::Event, vec![call_operation]);
        event.expressions.expressions.push(IrExpression {
            id: IrValueId { graph_id: "eventGraph".into(), node_id: "budget_call".into(), pin_id: "result".into() },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall { function_id: Some("constant".into()), symbol: "constant".into() },
                operands: Vec::new(),
            },
        });
        let mut ir = project(vec![callee], vec![event]);
        let (count, _, _, work, exhausted, _) = propagate_interprocedural_constants(
            &mut ir,
            &[CrossGraphConstantReturnSummary {
                function_id: "constant".into(), data_type: "integer".into(), value: "42".into(), return_count: 1,
            }],
            &[],
            &[],
            &BTreeSet::new(),
            0,
        );
        assert_eq!(count, 0);
        assert_eq!(work, 1);
        assert!(exhausted);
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
    fn preserves_all_functions_when_an_internal_call_is_unresolved() {
        let mut ir = project(
            vec![function("known", true), function("possibly_dynamic", true)],
            vec![
                graph(
                    "eventGraph",
                    IrGraphKind::Event,
                    vec![operation(
                        "eventGraph",
                        "dynamic_call",
                        IrOpcode::FunctionCall {
                            function_id: None,
                            symbol: "RuntimeResolvedName".to_string(),
                        },
                    )],
                ),
                graph(
                    "function:known",
                    IrGraphKind::Function { function_id: "known".to_string() },
                    Vec::new(),
                ),
                graph(
                    "function:possibly_dynamic",
                    IrGraphKind::Function { function_id: "possibly_dynamic".to_string() },
                    Vec::new(),
                ),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.unresolved_internal_calls, 1);
        assert!(report.conservative_fallback);
        assert_eq!(report.eliminated_functions, 0);
        assert_eq!(ir.functions.len(), 2);
    }

    #[test]
    fn disables_dead_function_elimination_when_analysis_budget_is_exceeded() {
        let mut ir = project(
            vec![function("reachable", true), function("unreachable", true)],
            vec![
                graph(
                    "eventGraph",
                    IrGraphKind::Event,
                    vec![call("eventGraph", "event_call", "reachable")],
                ),
                graph(
                    "function:reachable",
                    IrGraphKind::Function { function_id: "reachable".to_string() },
                    Vec::new(),
                ),
                graph(
                    "function:unreachable",
                    IrGraphKind::Function { function_id: "unreachable".to_string() },
                    Vec::new(),
                ),
            ],
        );

        let report = run_cross_graph_optimization_with_config(
            &mut ir,
            CrossGraphOptimizationConfig {
                max_functions: 1,
                max_call_edges: 10,
                max_work_items: 10,
            },
        );

        assert!(report.analysis_budget_exhausted);
        assert!(report.conservative_fallback);
        assert_eq!(report.eliminated_functions, 0);
        assert_eq!(ir.functions.len(), 2);
    }

    #[test]
    fn preserves_all_functions_when_worklist_budget_is_exceeded() {
        let mut ir = project(
            vec![function("entry", true), function("unreachable", true)],
            vec![
                graph(
                    "eventGraph",
                    IrGraphKind::Event,
                    vec![call("eventGraph", "root", "entry")],
                ),
                graph(
                    "function:entry",
                    IrGraphKind::Function { function_id: "entry".to_string() },
                    Vec::new(),
                ),
                graph(
                    "function:unreachable",
                    IrGraphKind::Function { function_id: "unreachable".to_string() },
                    Vec::new(),
                ),
            ],
        );

        let report = run_cross_graph_optimization_with_config(
            &mut ir,
            CrossGraphOptimizationConfig {
                max_functions: 10,
                max_call_edges: 10,
                max_work_items: 0,
            },
        );

        assert!(report.analysis_budget_exhausted);
        assert!(report.conservative_fallback);
        assert_eq!(report.analysis_work_items, 1);
        assert_eq!(report.eliminated_functions, 0);
        assert_eq!(ir.functions.len(), 2);
    }

    #[test]
    fn reports_reachability_work_items_within_budget() {
        let mut ir = project(
            vec![function("entry", true), function("worker", true)],
            vec![
                graph("eventGraph", IrGraphKind::Event, vec![call("eventGraph", "root", "entry")]),
                graph(
                    "function:entry",
                    IrGraphKind::Function { function_id: "entry".to_string() },
                    vec![call("function:entry", "worker_call", "worker")],
                ),
                graph(
                    "function:worker",
                    IrGraphKind::Function { function_id: "worker".to_string() },
                    Vec::new(),
                ),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert!(!report.analysis_budget_exhausted);
        assert!(report.analysis_work_items > 2);
        assert!(!report.call_collection_budget_exhausted);
        assert_eq!(report.reachable_functions, 2);
    }

    #[test]
    fn preserves_functions_referenced_only_by_data_expressions() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionOperand, IrType, IrValueId,
        };

        let mut event_graph = graph("eventGraph", IrGraphKind::Event, Vec::new());
        event_graph.expressions.expressions.push(IrExpression {
            id: IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "data_call".to_string(),
                pin_id: "result".to_string(),
            },
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::FunctionCall {
                    function_id: Some("calculate".to_string()),
                    symbol: "Calculate".to_string(),
                },
                operands: vec![IrExpressionOperand::Literal {
                    data_type: IrType::Integer,
                    value: "5".to_string(),
                }],
            },
        });

        let mut ir = project(
            vec![function("calculate", true), function("unused", true)],
            vec![
                event_graph,
                graph(
                    "function:calculate",
                    IrGraphKind::Function {
                        function_id: "calculate".to_string(),
                    },
                    Vec::new(),
                ),
                graph(
                    "function:unused",
                    IrGraphKind::Function {
                        function_id: "unused".to_string(),
                    },
                    Vec::new(),
                ),
            ],
        );

        let report = run_cross_graph_optimization(&mut ir);

        assert_eq!(report.reachable_functions, 1);
        assert_eq!(report.eliminated_functions, 1);
        assert!(ir.functions.iter().any(|function| function.id == "calculate"));
        assert!(!ir.functions.iter().any(|function| function.id == "unused"));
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
        assert_eq!(
            report.declared_pure_violations,
            vec!["caller".to_string(), "worker".to_string()]
        );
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
