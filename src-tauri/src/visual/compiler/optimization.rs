//! Безопасные оптимизации типизированного Visual Expression IR.
//!
//! Оптимизатор сворачивает безопасные чистые выражения и удаляет
//! недостижимые CFG-операции. Data Dependencies сохраняются рекурсивно,
//! а исходные ID оставшихся операций и SourceMap не переиндексируются.
//! Деление на ноль и MIN / -1 не сворачиваются.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use super::ir::{
    ArithmeticOperation, ComparisonOperation, IrBlockId, IrExpression, IrExpressionKind,
    IrExpressionOperand, IrOpcode, IrTerminator, IrType, IrValueId, LogicOperation, VisualIr,
};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationPassReport {
    pub name: String,
    pub graphs_processed: usize,
    pub iterations: usize,
    pub optimized_items: usize,
    pub removed_items: usize,
    pub preserved_items: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationDecision {
    pub pass: String,
    pub action: String,
    pub graph_id: String,
    pub node_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationReport {
    pub folded_expressions: usize,
    /// Число найденных producer -> consumer зависимостей.
    #[serde(default)]
    pub resolved_expression_dependencies: usize,
    /// Число ссылок на отсутствующие или чужие Expression Value.
    #[serde(default)]
    pub unresolved_expression_dependencies: usize,
    /// Число expressions, заблокированных циклом/неразрешённой ссылкой.
    #[serde(default)]
    pub blocked_expression_dependencies: usize,
    /// Work items анализа зависимостей во всех графах.
    #[serde(default)]
    pub dependency_analysis_work_items: usize,
    /// Анализ зависимостей остановлен по лимиту.
    #[serde(default)]
    pub dependency_analysis_budget_exhausted: bool,
    pub graphs_processed: usize,
    pub iterations: usize,
    pub simplified_branches: usize,
    /// Количество удалённых недостижимых CFG-блоков.
    pub eliminated_blocks: usize,
    /// Количество удалённых Execution Edges недостижимых блоков.
    pub removed_execution_edges: usize,
    /// Количество сохранённых Data Edges.
    pub preserved_data_edges: usize,
    /// Количество живых Expression Values после Expression DCE.
    pub live_expressions: usize,
    /// Количество удалённых неиспользуемых Expression Values.
    pub eliminated_expressions: usize,
    /// Количество выражений, сохранённых из-за потенциальных побочных эффектов.
    pub preserved_side_effect_expressions: usize,
    /// Количество объединённых доказанно чистых одинаковых выражений.
    pub eliminated_common_subexpressions: usize,
    /// Детерминированная статистика отдельных фаз оптимизатора.
    #[serde(default)]
    pub passes: Vec<OptimizationPassReport>,
    /// Объяснения изменений IR с привязкой к исходным Blueprint Nodes.
    #[serde(default)]
    pub decisions: Vec<OptimizationDecision>,
    /// Межграфовый call graph, SCC, reachability и side-effect summary.
    #[serde(default)]
    pub cross_graph: super::cross_graph::CrossGraphOptimizationReport,
    /// Консервативный план кандидатов Safe Function Inlining (без изменения IR).
    #[serde(default)]
    pub function_inlining: super::inlining::FunctionInliningReport,
}

type ConstantMap = HashMap<IrValueId, (IrType, String)>;

/// Получает значение константного операнда, не пытаясь вычислять динамические данные.
fn resolve_constant_operand(
    operand: &IrExpressionOperand,
    constants: &ConstantMap,
) -> Option<(IrType, String)> {
    match operand {
        IrExpressionOperand::Literal { data_type, value } => {
            Some((*data_type, value.trim().to_string()))
        }
        IrExpressionOperand::Value(value_id) => constants.get(value_id).cloned(),
        IrExpressionOperand::Unbound { .. } => None,
    }
}

fn parse_boolean(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn evaluate_arithmetic(
    operation: ArithmeticOperation,
    data_type: IrType,
    values: &[String],
) -> Option<String> {
    if values.len() < 2 {
        return None;
    }

    match data_type {
        IrType::Integer => {
            let mut numbers = values.iter().map(|value| value.parse::<i32>().ok());
            let mut result = numbers.next()??;

            for number in numbers {
                let right = number?;
                result = match operation {
                    ArithmeticOperation::Add => result.wrapping_add(right),
                    ArithmeticOperation::Subtract => result.wrapping_sub(right),
                    ArithmeticOperation::Multiply => result.wrapping_mul(right),
                    // Деление с нулём и MIN / -1 не сворачиваем.
                    ArithmeticOperation::Divide => result.checked_div(right)?,
                };
            }

            Some(result.to_string())
        }
        IrType::Float => {
            let mut numbers = values.iter().map(|value| value.parse::<f32>().ok());
            let mut result = numbers.next()??;

            if !result.is_finite() {
                return None;
            }

            for number in numbers {
                let right = number?;
                result = match operation {
                    ArithmeticOperation::Add => result + right,
                    ArithmeticOperation::Subtract => result - right,
                    ArithmeticOperation::Multiply => result * right,
                    ArithmeticOperation::Divide if right != 0.0 => result / right,
                    ArithmeticOperation::Divide => return None,
                };

                if !result.is_finite() {
                    return None;
                }
            }

            Some(result.to_string())
        }
        _ => None,
    }
}

fn compare_constants(
    operation: ComparisonOperation,
    data_type: IrType,
    values: &[String],
) -> Option<bool> {
    if values.len() < 2 {
        return None;
    }

    let compare_pair = |left: &str, right: &str| -> Option<bool> {
        match data_type {
            IrType::Integer => {
                let left = left.parse::<i32>().ok()?;
                let right = right.parse::<i32>().ok()?;
                Some(match operation {
                    ComparisonOperation::Equal => left == right,
                    ComparisonOperation::NotEqual => left != right,
                    ComparisonOperation::Less => left < right,
                    ComparisonOperation::LessOrEqual => left <= right,
                    ComparisonOperation::Greater => left > right,
                    ComparisonOperation::GreaterOrEqual => left >= right,
                })
            }
            IrType::Float => {
                let left = left.parse::<f32>().ok()?;
                let right = right.parse::<f32>().ok()?;
                if !left.is_finite() || !right.is_finite() {
                    return None;
                }
                Some(match operation {
                    ComparisonOperation::Equal => left == right,
                    ComparisonOperation::NotEqual => left != right,
                    ComparisonOperation::Less => left < right,
                    ComparisonOperation::LessOrEqual => left <= right,
                    ComparisonOperation::Greater => left > right,
                    ComparisonOperation::GreaterOrEqual => left >= right,
                })
            }
            IrType::Boolean if matches!(
                operation,
                ComparisonOperation::Equal | ComparisonOperation::NotEqual
            ) => {
                let left = parse_boolean(left)?;
                let right = parse_boolean(right)?;
                Some(if operation == ComparisonOperation::Equal {
                    left == right
                } else {
                    left != right
                })
            }
            _ => None,
        }
    };

    if operation == ComparisonOperation::NotEqual {
        for left in 0..values.len() {
            for right in (left + 1)..values.len() {
                if !compare_pair(&values[left], &values[right])? {
                    return Some(false);
                }
            }
        }
        return Some(true);
    }

    for pair in values.windows(2) {
        if !compare_pair(&pair[0], &pair[1])? {
            return Some(false);
        }
    }

    Some(true)
}

fn evaluate_logic(operation: LogicOperation, values: &[String]) -> Option<bool> {
    let booleans = values
        .iter()
        .map(|value| parse_boolean(value))
        .collect::<Option<Vec<_>>>()?;

    match operation {
        LogicOperation::Not if booleans.len() == 1 => Some(!booleans[0]),
        LogicOperation::And if booleans.len() >= 2 => {
            Some(booleans.into_iter().all(|value| value))
        }
        LogicOperation::Or if booleans.len() >= 2 => {
            Some(booleans.into_iter().any(|value| value))
        }
        _ => None,
    }
}

/// Сворачивает одну операцию, только если все её входы уже являются константами.
fn fold_expression(
    expression: &IrExpression,
    constants: &ConstantMap,
) -> Option<(String, IrOpcode, Vec<IrExpressionOperand>)> {
    let IrExpressionKind::Operation { opcode, operands } = &expression.kind else {
        return None;
    };

    let resolved = operands
        .iter()
        .map(|operand| resolve_constant_operand(operand, constants))
        .collect::<Option<Vec<_>>>()?;

    let input_type = resolved.first().map(|(data_type, _)| *data_type)?;
    if resolved.iter().any(|(data_type, _)| *data_type != input_type) {
        return None;
    }

    let values = resolved
        .into_iter()
        .map(|(_, value)| value)
        .collect::<Vec<_>>();

    let folded = match opcode {
        IrOpcode::Arithmetic(operation)
            if expression.data_type == input_type
                && matches!(input_type, IrType::Integer | IrType::Float) =>
        {
            evaluate_arithmetic(*operation, input_type, &values)?
        }
        IrOpcode::Compare(operation) if expression.data_type == IrType::Boolean => {
            compare_constants(*operation, input_type, &values)?.to_string()
        }
        IrOpcode::Logic(operation)
            if expression.data_type == IrType::Boolean && input_type == IrType::Boolean =>
        {
            evaluate_logic(*operation, &values)?.to_string()
        }
        _ => return None,
    };

    Some((folded, opcode.clone(), operands.clone()))
}

/// Вычисляет pure scalar operation из уже разрешённых literal operands.
///
/// Межпроцедурный анализ вызывает тот же evaluator, что и обычный
/// Constant Folding, поэтому обе фазы имеют одинаковые правила Pawn cell
/// overflow, finite float arithmetic, Boolean semantics и checked division.
pub(super) fn evaluate_constant_operation(
    data_type: IrType,
    opcode: &IrOpcode,
    operands: &[IrExpressionOperand],
) -> Option<String> {
    let expression = IrExpression {
        id: IrValueId {
            graph_id: String::new(),
            node_id: String::new(),
            pin_id: String::new(),
        },
        data_type,
        kind: IrExpressionKind::Operation {
            opcode: opcode.clone(),
            operands: operands.to_vec(),
        },
    };

    fold_expression(&expression, &ConstantMap::new()).map(|(value, _, _)| value)
}

/// Возвращает все CFG successor-ы без изменения исходного Terminator.
fn cfg_successors(terminator: &IrTerminator) -> Vec<&IrBlockId> {
    match terminator {
        IrTerminator::Jump { target } => vec![&target.block_id],
        IrTerminator::Branch {
            then_target,
            else_target,
            ..
        } => then_target
            .iter()
            .chain(else_target.iter())
            .map(|target| &target.block_id)
            .collect(),
        IrTerminator::Sequence { targets } | IrTerminator::Dispatch { targets } => {
            targets.iter().map(|target| &target.block_id).collect()
        }
        IrTerminator::ForEach { body_target, completed_target }
        | IrTerminator::ForLoop { body_target, completed_target }
        | IrTerminator::ForEachWithBreak { body_target, completed_target } => body_target
            .iter()
            .chain(completed_target.iter())
            .map(|target| &target.block_id)
            .collect(),
        // Break/Continue имеют динамическую цель, которую разрешает loop stack
        // во время генерации; статический reachability pass не выдумывает target.
        IrTerminator::LoopBreak | IrTerminator::LoopContinue => Vec::new(),
        IrTerminator::Return | IrTerminator::Exit => Vec::new(),
    }
}

/// Удаляет только недостижимую исполнительную структуру.
///
/// Все Entry Points участвуют в обходе. От достижимых операций рекурсивно
/// вычисляется Data Liveness, поэтому используемые чистые Data Nodes остаются
/// в IR даже при отсутствии исполнительного пути к ним. Operations, Blocks,
/// Expressions и Edges удаляются согласованно, без переиндексации оставшихся ID.
fn eliminate_unreachable_control_flow(
    graph: &mut super::ir::IrGraph,
) -> (usize, usize, usize) {
    // Pure Function Graph может не содержать CFG вообще:
    // его операции и выражения являются вычислительным графом данных.
    // Без исполнительных блоков нельзя считать их недостижимыми.
    if graph.control_flow.blocks.is_empty() {
        return (0, 0, 0);
    }

    let blocks_by_id = graph
        .control_flow
        .blocks
        .iter()
        .map(|block| (block.id.clone(), &block.terminator))
        .collect::<HashMap<_, _>>();

    let mut reachable = HashSet::<IrBlockId>::new();
    let mut pending = VecDeque::<IrBlockId>::new();

    // Учитываем каждый Entry Point графа, а не только первый.
    for entry in &graph.control_flow.entry_blocks {
        if blocks_by_id.contains_key(entry) && reachable.insert(entry.clone()) {
            pending.push_back(entry.clone());
        }
    }

    while let Some(block_id) = pending.pop_front() {
        let Some(terminator) = blocks_by_id.get(&block_id) else {
            continue;
        };

        for successor in cfg_successors(terminator) {
            if blocks_by_id.contains_key(successor) && reachable.insert(successor.clone()) {
                pending.push_back(successor.clone());
            }
        }
    }

    // Достижимые исполнительные узлы являются корнями Data Liveness.
    // Рекурсивно сохраняем производителей всех подключённых Data Inputs,
    // даже если их собственный Exec Block не достижим.
    let mut retained_nodes = reachable
        .iter()
        .map(|block| block.node_id.clone())
        .collect::<HashSet<_>>();
    let operations_by_node = graph
        .operations
        .iter()
        .map(|operation| (operation.source_node_id.as_str(), operation))
        .collect::<HashMap<_, _>>();
    let mut data_pending = retained_nodes.iter().cloned().collect::<VecDeque<_>>();

    while let Some(node_id) = data_pending.pop_front() {
        let Some(operation) = operations_by_node.get(node_id.as_str()) else {
            continue;
        };

        for input in &operation.data_inputs {
            if let super::ir::IrDataInputSource::Connection {
                source_node_id, ..
            } = &input.source
            {
                if retained_nodes.insert(source_node_id.clone()) {
                    data_pending.push_back(source_node_id.clone());
                }
            }
        }
    }

    // IR Validation требует строгого соответствия Operations и Basic Blocks.
    // Поэтому исполнительные узлы и их блоки удаляются синхронно.
    // Data Dependencies сохраняются вместе с их блоками/выражениями.
    let original_block_count = graph.control_flow.blocks.len();
    graph
        .control_flow
        .blocks
        .retain(|block| retained_nodes.contains(&block.id.node_id));
    let eliminated_blocks = original_block_count.saturating_sub(graph.control_flow.blocks.len());

    let original_execution_edges = graph
        .edges
        .iter()
        .filter(|edge| edge.kind == super::ir::IrEdgeKind::Execution)
        .count();
    let mut preserved_data_edges = 0usize;
    let graph_id = graph.id.clone();

    graph.edges.retain(|edge| {
        if edge.kind == super::ir::IrEdgeKind::Data {
            let keep = retained_nodes.contains(&edge.from_node)
                && retained_nodes.contains(&edge.to_node);
            if keep {
                preserved_data_edges = preserved_data_edges.saturating_add(1);
            }
            return keep;
        }

        // Data-only producer может иметь Exec pins, но не становится
        // исполняемым только из-за того, что его значение используется.
        reachable.contains(&IrBlockId {
            graph_id: graph_id.clone(),
            node_id: edge.from_node.clone(),
        }) && reachable.contains(&IrBlockId {
            graph_id: graph_id.clone(),
            node_id: edge.to_node.clone(),
        })
    });

    graph
        .operations
        .retain(|operation| retained_nodes.contains(&operation.source_node_id));
    graph
        .expressions
        .expressions
        .retain(|expression| retained_nodes.contains(&expression.id.node_id));

    let retained_execution_edges = graph
        .edges
        .iter()
        .filter(|edge| edge.kind == super::ir::IrEdgeKind::Execution)
        .count();
    let removed_execution_edges =
        original_execution_edges.saturating_sub(retained_execution_edges);

    (
        eliminated_blocks,
        removed_execution_edges,
        preserved_data_edges,
    )
}

/// Запускает Constant Folding / Constant Propagation до неподвижной точки.
///
/// Сохраняет ID выражений, исходные операции и их входы. За счёт этого
/// downstream SourceMap продолжает указывать на те же Blueprint Nodes.
pub fn run_optimization_passes(ir: &mut VisualIr) -> OptimizationReport {
    let graph_count = ir.graphs.len();
    let mut report = OptimizationReport {
        graphs_processed: graph_count,
        ..OptimizationReport::default()
    };

    // PASS 1: Expression Dependency Resolution.
    // Строим детерминированный DAG schedule, чтобы вычислять producers раньше
    // consumers за один проход, включая выражения с несколькими Value inputs.
    const MAX_EXPRESSION_DEPENDENCY_WORK_ITEMS: usize = 2_000_000;
    let mut dependency_budget = MAX_EXPRESSION_DEPENDENCY_WORK_ITEMS;
    let mut dependency_graphs_processed = 0usize;

    for graph in &mut ir.graphs {
        let dependency_report =
            super::expression_optimization::resolve_expression_dependencies(
                graph,
                dependency_budget,
            );

        report.dependency_analysis_work_items = report
            .dependency_analysis_work_items
            .saturating_add(dependency_report.work_items);
        report.resolved_expression_dependencies = report
            .resolved_expression_dependencies
            .saturating_add(dependency_report.dependency_edges);
        report.unresolved_expression_dependencies = report
            .unresolved_expression_dependencies
            .saturating_add(dependency_report.unresolved_dependencies);
        report.blocked_expression_dependencies = report
            .blocked_expression_dependencies
            .saturating_add(dependency_report.blocked_expressions);
        dependency_budget = dependency_budget.saturating_sub(dependency_report.work_items);
        dependency_graphs_processed = dependency_graphs_processed.saturating_add(1);

        if dependency_report.budget_exhausted {
            report.dependency_analysis_budget_exhausted = true;
            // При превышении лимита этот граф остаётся без оптимизаций:
            // partial schedule не должен менять результат компиляции.
            continue;
        }

        let mut constants = ConstantMap::new();
        for expression_index in dependency_report.execution_order {
            let expression = &graph.expressions.expressions[expression_index];

            if let IrExpressionKind::Constant { value, .. } = &expression.kind {
                constants.insert(
                    expression.id.clone(),
                    (expression.data_type, value.clone()),
                );
                continue;
            }

            if let Some((value, opcode, operands)) = fold_expression(expression, &constants) {
                let expression_id = expression.id.clone();
                let expression_type = expression.data_type;
                graph.expressions.expressions[expression_index].kind =
                    IrExpressionKind::Constant {
                        value: value.clone(),
                        opcode,
                        operands,
                    };
                constants.insert(expression_id, (expression_type, value));
                report.folded_expressions = report.folded_expressions.saturating_add(1);
            }
        }

        if !graph.expressions.expressions.is_empty() {
            report.iterations = report.iterations.saturating_add(1);
        }
    }

    report.passes.push(OptimizationPassReport {
        name: "expression-dependency-resolution".to_string(),
        graphs_processed: dependency_graphs_processed,
        iterations: dependency_graphs_processed,
        optimized_items: report.resolved_expression_dependencies,
        removed_items: report.unresolved_expression_dependencies,
        preserved_items: report.blocked_expression_dependencies,
    });
    report.passes.push(OptimizationPassReport {
        name: "constant-folding".to_string(),
        graphs_processed: graph_count,
        iterations: report.iterations,
        optimized_items: report.folded_expressions,
        preserved_items: report.blocked_expression_dependencies,
        ..OptimizationPassReport::default()
    });

    // PASS 2: Branch Simplification.
    // Константное условие оставляет только выбранную Exec-ветку,
    // удаляя rejected edge по фактическому Source Pin ID.
    for graph in &mut ir.graphs {
        let constants = graph
            .expressions
            .expressions
            .iter()
            .filter_map(|expression| match &expression.kind {
                IrExpressionKind::Constant { value, .. } => Some((
                    expression.id.clone(),
                    (expression.data_type, value.clone()),
                )),
                _ => None,
            })
            .collect::<ConstantMap>();

        for block in &mut graph.control_flow.blocks {
            let replacement = match &block.terminator {
                IrTerminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } => resolve_constant_operand(condition, &constants)
                    .filter(|(data_type, _)| *data_type == IrType::Boolean)
                    .and_then(|(_, value)| parse_boolean(&value))
                    .and_then(|condition_value| {
                        let (selected, rejected) = if condition_value {
                            (then_target.as_ref(), else_target.as_ref())
                        } else {
                            (else_target.as_ref(), then_target.as_ref())
                        };
                        let selected = selected.cloned()?;
                        let rejected_pin_id = rejected.map(|target| target.source_pin_id.clone());
                        Some((condition.clone(), condition_value, selected, rejected_pin_id))
                    }),
                _ => None,
            };

            if let Some((condition, condition_value, selected_target, rejected_pin_id)) = replacement {
                block.terminator = IrTerminator::Branch {
                    condition,
                    then_target: if condition_value {
                        Some(selected_target.clone())
                    } else {
                        None
                    },
                    else_target: if condition_value {
                        None
                    } else {
                        Some(selected_target)
                    },
                };

                if let Some(rejected_pin_id) = rejected_pin_id {
                    graph.edges.retain(|edge| {
                        edge.from_node != block.id.node_id || edge.from_pin != rejected_pin_id
                    });
                }

                report.simplified_branches = report.simplified_branches.saturating_add(1);
            }
        }
    }
    report.passes.push(OptimizationPassReport {
        name: "branch-simplification".to_string(),
        graphs_processed: graph_count,
        optimized_items: report.simplified_branches,
        ..OptimizationPassReport::default()
    });

    // PASS 3: CFG Dead Code Elimination.
    // Сохраняем достижимые Exec-блоки и все необходимые им Data Dependencies.
    for graph in &mut ir.graphs {
        let (blocks, execution_edges, data_edges) = eliminate_unreachable_control_flow(graph);
        report.eliminated_blocks = report.eliminated_blocks.saturating_add(blocks);
        report.removed_execution_edges = report
            .removed_execution_edges
            .saturating_add(execution_edges);
        report.preserved_data_edges = report.preserved_data_edges.saturating_add(data_edges);
    }
    report.passes.push(OptimizationPassReport {
        name: "cfg-dead-code-elimination".to_string(),
        graphs_processed: graph_count,
        removed_items: report
            .eliminated_blocks
            .saturating_add(report.removed_execution_edges),
        preserved_items: report.preserved_data_edges,
        ..OptimizationPassReport::default()
    });

    // PASS 4: Expression Liveness / Expression DCE.
    // Сначала отмечаем реальные потребители, Entry/Event outputs и side effects,
    // затем удаляем только доказанно чистые неиспользуемые выражения.
    for graph in &mut ir.graphs {
        let expression_report =
            super::expression_optimization::eliminate_dead_expressions(graph);
        report.live_expressions = report
            .live_expressions
            .saturating_add(expression_report.live_expressions);
        report.eliminated_expressions = report
            .eliminated_expressions
            .saturating_add(expression_report.eliminated_expressions);
        report.preserved_side_effect_expressions = report
            .preserved_side_effect_expressions
            .saturating_add(expression_report.preserved_side_effect_expressions);
    }
    report.passes.push(OptimizationPassReport {
        name: "expression-liveness-dce".to_string(),
        graphs_processed: graph_count,
        optimized_items: report.live_expressions,
        removed_items: report.eliminated_expressions,
        preserved_items: report.preserved_side_effect_expressions,
        ..OptimizationPassReport::default()
    });

    // PASS 5: Common Subexpression Elimination.
    // Объединяем только доказанно pure expressions и сохраняем canonical Value IDs.
    for graph in &mut ir.graphs {
        let eliminated =
            super::expression_optimization::eliminate_common_subexpressions(graph);
        report.eliminated_common_subexpressions = report
            .eliminated_common_subexpressions
            .saturating_add(eliminated);
    }
    report.passes.push(OptimizationPassReport {
        name: "common-subexpression-elimination".to_string(),
        graphs_processed: graph_count,
        removed_items: report.eliminated_common_subexpressions,
        ..OptimizationPassReport::default()
    });

    report
}

#[cfg(test)]
mod tests {
    use super::{evaluate_arithmetic, evaluate_logic, compare_constants};
    use crate::visual::compiler::ir::{
        ArithmeticOperation, ComparisonOperation, IrExpressionOperand, IrType, LogicOperation,
    };

    #[test]
    fn folds_expression_chains_and_preserves_value_identity() {
        use crate::visual::compiler::ir::{
            IrExpression, IrExpressionGraph, IrExpressionKind, IrGraph, IrGraphKind,
            IrExpressionOperand, IrOpcode, IrType, IrValueId, VisualIr,
        };

        let producer_id = IrValueId {
            graph_id: "eventGraph".to_string(),
            node_id: "math_producer".to_string(),
            pin_id: "result".to_string(),
        };
        let consumer_id = IrValueId {
            graph_id: "eventGraph".to_string(),
            node_id: "math_consumer".to_string(),
            pin_id: "result".to_string(),
        };

        // Consumer намеренно расположен раньше producer:
        // оптимизатор должен повторить проход и распространить результат.
        let consumer = IrExpression {
            id: consumer_id.clone(),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Multiply),
                operands: vec![
                    IrExpressionOperand::Value(producer_id.clone()),
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "4".to_string(),
                    },
                ],
            },
        };
        let producer = IrExpression {
            id: producer_id.clone(),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "10".to_string(),
                    },
                    IrExpressionOperand::Literal {
                        data_type: IrType::Integer,
                        value: "2".to_string(),
                    },
                ],
            },
        };

        let mut ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Optimization test".to_string(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: Vec::new(),
            graphs: vec![IrGraph {
                id: "eventGraph".to_string(),
                kind: IrGraphKind::Event,
                operations: Vec::new(),
                edges: Vec::new(),
                expressions: IrExpressionGraph {
                    expressions: vec![consumer, producer],
                },
                control_flow: Default::default(),
            }],
        };

        let report = super::run_optimization_passes(&mut ir);
        assert_eq!(report.folded_expressions, 2);
        assert_eq!(
            report.passes.iter().map(|pass| pass.name.as_str()).collect::<Vec<_>>(),
            vec![
                "expression-dependency-resolution",
                "constant-folding",
                "branch-simplification",
                "cfg-dead-code-elimination",
                "expression-liveness-dce",
                "common-subexpression-elimination"
            ]
        );
        assert_eq!(report.passes[0].optimized_items, 1);
        assert_eq!(report.passes[1].optimized_items, 2);
        assert_eq!(report.passes.len(), 6);

        let expressions = &ir.graphs[0].expressions.expressions;
        assert_eq!(expressions[0].id, consumer_id);
        assert_eq!(expressions[1].id, producer_id);
        assert!(matches!(
            &expressions[0].kind,
            IrExpressionKind::Constant { value, .. } if value == "48"
        ));
        assert!(matches!(
            &expressions[1].kind,
            IrExpressionKind::Constant { value, .. } if value == "12"
        ));
    }

    #[test]
    fn folds_multi_input_dependency_dag_with_topological_schedule() {
        use crate::visual::compiler::ir::{
            ArithmeticOperation, IrExpression, IrExpressionGraph, IrExpressionKind,
            IrExpressionOperand, IrGraph, IrGraphKind, IrOpcode, IrType, IrValueId, VisualIr,
        };

        let value = |node: &str| IrValueId {
            graph_id: "eventGraph".to_string(),
            node_id: node.to_string(),
            pin_id: "result".to_string(),
        };
        let constant_expression = |node: &str, opcode: IrOpcode, left: &str, right: &str| {
            IrExpression {
                id: value(node),
                data_type: IrType::Integer,
                kind: IrExpressionKind::Operation {
                    opcode,
                    operands: vec![
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: left.into() },
                        IrExpressionOperand::Literal { data_type: IrType::Integer, value: right.into() },
                    ],
                },
            }
        };

        // Consumer располагается первым и зависит сразу от двух producers.
        let consumer = IrExpression {
            id: value("consumer"),
            data_type: IrType::Integer,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                operands: vec![
                    IrExpressionOperand::Value(value("left")),
                    IrExpressionOperand::Value(value("right")),
                ],
            },
        };
        let left = constant_expression(
            "left",
            IrOpcode::Arithmetic(ArithmeticOperation::Add),
            "10",
            "2",
        );
        let right = constant_expression(
            "right",
            IrOpcode::Arithmetic(ArithmeticOperation::Multiply),
            "6",
            "7",
        );
        let mut ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "Multi input dependency test".to_string(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: Vec::new(),
            graphs: vec![IrGraph {
                id: "eventGraph".to_string(),
                kind: IrGraphKind::Event,
                operations: Vec::new(),
                edges: Vec::new(),
                expressions: IrExpressionGraph {
                    expressions: vec![consumer, left, right],
                },
                control_flow: Default::default(),
            }],
        };

        let report = super::run_optimization_passes(&mut ir);
        assert_eq!(report.resolved_expression_dependencies, 2);
        assert_eq!(report.blocked_expression_dependencies, 0);
        assert!(!report.dependency_analysis_budget_exhausted);
        assert_eq!(report.folded_expressions, 3);

        let expressions = &ir.graphs[0].expressions.expressions;
        assert!(matches!(
            &expressions[0].kind,
            IrExpressionKind::Constant { value, .. } if value == "54"
        ));
        assert!(matches!(
            &expressions[1].kind,
            IrExpressionKind::Constant { value, .. } if value == "12"
        ));
        assert!(matches!(
            &expressions[2].kind,
            IrExpressionKind::Constant { value, .. } if value == "42"
        ));
    }

    #[test]
    fn simplifies_branch_when_boolean_expression_is_constant() {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrExpression,
            IrExpressionGraph, IrExpressionKind, IrGraph, IrGraphKind, IrOpcode,
            IrTerminator, IrType, IrValueId, OperationId, VisualIr,
        };

        let condition_id = IrValueId {
            graph_id: "eventGraph".to_string(),
            node_id: "constant_condition".to_string(),
            pin_id: "result".to_string(),
        };
        let block_id = |node: &str| IrBlockId {
            graph_id: "eventGraph".to_string(),
            node_id: node.to_string(),
        };
        let target = |node: &str| IrBlockTarget {
            block_id: block_id(node),
            source_pin_id: format!("pin_{node}"),
        
            target_pin_id: "in".to_string(),};

        let condition = IrExpression {
            id: condition_id.clone(),
            data_type: IrType::Boolean,
            kind: IrExpressionKind::Operation {
                opcode: IrOpcode::Logic(LogicOperation::Not),
                operands: vec![IrExpressionOperand::Literal {
                    data_type: IrType::Boolean,
                    value: "false".to_string(),
                }],
            },
        };

        let mut ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "CFG simplification test".to_string(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: Vec::new(),
            graphs: vec![IrGraph {
                id: "eventGraph".to_string(),
                kind: IrGraphKind::Event,
                operations: Vec::new(),
                edges: Vec::new(),
                expressions: IrExpressionGraph {
                    expressions: vec![condition],
                },
                control_flow: IrControlFlowGraph {
                    entry_blocks: vec![block_id("branch")],
                    blocks: vec![IrBasicBlock {
                        id: block_id("branch"),
                        operation_id: OperationId {
                            graph_id: "eventGraph".to_string(),
                            node_id: "branch".to_string(),
                            ordinal: 0,
                        },
                        terminator: IrTerminator::Branch {
                            condition: IrExpressionOperand::Value(condition_id),
                            then_target: Some(target("then")),
                            else_target: Some(target("else")),
                        },
                    }],
                },
            }],
        };

        let report = super::run_optimization_passes(&mut ir);
        assert_eq!(report.folded_expressions, 1);
        assert_eq!(report.simplified_branches, 1);
        assert!(matches!(
            &ir.graphs[0].control_flow.blocks[0].terminator,
            IrTerminator::Branch {
                then_target: Some(target),
                else_target: None,
                ..
            } if target.block_id.node_id == "then"
        ));
    }

    #[test]
    fn eliminates_unreachable_blocks_from_every_entry_and_preserves_data_edges() {
        use crate::visual::compiler::ir::{
            IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrDataInput,
            IrDataInputSource, IrEdge, IrEdgeKind, IrExpressionGraph, IrGraph, IrGraphKind,
            IrOpcode, IrOperation, IrTerminator, IrType, OperationId, VisualIr,
        };

        let id = |node: &str| IrBlockId {
            graph_id: "eventGraph".to_string(),
            node_id: node.to_string(),
        };
        let target = |node: &str| IrBlockTarget {
            block_id: id(node),
            source_pin_id: format!("exec_{node}"),
        
            target_pin_id: "in".to_string(),};
        let block = |node: &str, terminator: IrTerminator| IrBasicBlock {
            id: id(node),
            operation_id: OperationId {
                graph_id: "eventGraph".to_string(),
                node_id: node.to_string(),
                ordinal: 0,
            },
            terminator,
        };
        let operation = |node: &str| IrOperation {
            id: OperationId {
                graph_id: "eventGraph".to_string(),
                node_id: node.to_string(),
                ordinal: 0,
            },
            source_node_id: node.to_string(),
            opcode: IrOpcode::Entry,
            title: node.to_string(),
            pins: Vec::new(),
            data_inputs: if node == "live" {
                vec![IrDataInput {
                    target_pin_id: "input".to_string(),
                    data_type: IrType::Integer,
                    source: IrDataInputSource::Connection {
                        source_node_id: "pure_value".to_string(),
                        source_pin_id: "value".to_string(),
                    },
                }]
            } else {
                Vec::new()
            },
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        };

        let mut ir = VisualIr {
            source_version: 1,
            project_id: None,
            project_name: "DCE test".to_string(),
            globals: Vec::new(),
            structs: Vec::new(),
            functions: Vec::new(),
            graphs: vec![IrGraph {
                id: "eventGraph".to_string(),
                kind: IrGraphKind::Event,
                operations: [
                    "entry_a", "live", "entry_b", "orphan", "dead", "pure_value",
                ]
                .into_iter()
                .map(operation)
                .collect(),
                edges: vec![
                    IrEdge {
                        id: "live_exec".to_string(),
                        from_node: "entry_a".to_string(),
                        from_pin: "exec_live".to_string(),
                        to_node: "live".to_string(),
                        to_pin: "exec_in".to_string(),
                        kind: IrEdgeKind::Execution,
                    },
                    IrEdge {
                        id: "dead_exec".to_string(),
                        from_node: "orphan".to_string(),
                        from_pin: "exec_dead".to_string(),
                        to_node: "dead".to_string(),
                        to_pin: "exec_in".to_string(),
                        kind: IrEdgeKind::Execution,
                    },
                    IrEdge {
                        id: "data_dependency".to_string(),
                        from_node: "pure_value".to_string(),
                        from_pin: "value".to_string(),
                        to_node: "live".to_string(),
                        to_pin: "input".to_string(),
                        kind: IrEdgeKind::Data,
                    },
                ],
                expressions: IrExpressionGraph::default(),
                control_flow: IrControlFlowGraph {
                    // Несколько независимых Entry Points поддерживаются.
                    entry_blocks: vec![id("entry_a"), id("entry_b")],
                    blocks: vec![
                        block("entry_a", IrTerminator::Jump { target: target("live") }),
                        block("live", IrTerminator::Exit),
                        block("entry_b", IrTerminator::Exit),
                        block("pure_value", IrTerminator::Exit),
                        block("orphan", IrTerminator::Jump { target: target("dead") }),
                        block("dead", IrTerminator::Exit),
                    ],
                },
            }],
        };

        let report = super::run_optimization_passes(&mut ir);
        let graph = &ir.graphs[0];

        assert_eq!(report.eliminated_blocks, 2);
        assert_eq!(report.removed_execution_edges, 1);
        assert_eq!(report.preserved_data_edges, 1);
        assert_eq!(
            graph.control_flow.blocks.iter().map(|block| block.id.node_id.as_str()).collect::<Vec<_>>(),
            vec!["entry_a", "live", "entry_b", "pure_value"]
        );
        assert_eq!(graph.operations.len(), graph.control_flow.blocks.len());
        assert!(graph.operations.iter().any(|operation| operation.source_node_id == "pure_value"));
        assert!(graph.edges.iter().any(|edge| edge.id == "data_dependency"));
        assert!(!graph.edges.iter().any(|edge| edge.id == "dead_exec"));
    }

    #[test]
    fn folds_integer_arithmetic_with_pawn_cell_wrapping() {
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Add, IrType::Integer, &["2147483647".into(), "1".into()]),
            Some(i32::MIN.to_string())
        );
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Multiply, IrType::Integer, &["6".into(), "7".into()]),
            Some("42".to_string())
        );
    }

    #[test]
    fn does_not_fold_undefined_integer_or_float_division() {
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Divide, IrType::Integer, &["10".into(), "0".into()]),
            None
        );
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Divide, IrType::Float, &["10.0".into(), "0.0".into()]),
            None
        );
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Divide, IrType::Integer, &["-2147483648".into(), "-1".into()]),
            None
        );
    }

    #[test]
    fn folds_float_arithmetic_using_single_precision_values() {
        assert_eq!(
            evaluate_arithmetic(ArithmeticOperation::Multiply, IrType::Float, &["1.5".into(), "2.0".into()]),
            Some("3".to_string())
        );
    }

    #[test]
    fn folds_comparisons_and_boolean_logic() {
        assert_eq!(
            compare_constants(ComparisonOperation::Less, IrType::Integer, &["2".into(), "3".into(), "4".into()]),
            Some(true)
        );
        assert_eq!(
            compare_constants(ComparisonOperation::NotEqual, IrType::Integer, &["2".into(), "3".into(), "2".into()]),
            Some(false)
        );
        assert_eq!(
            evaluate_logic(LogicOperation::And, &["true".into(), "1".into()]),
            Some(true)
        );
        assert_eq!(
            evaluate_logic(LogicOperation::Not, &["false".into()]),
            Some(true)
        );
    }
}
