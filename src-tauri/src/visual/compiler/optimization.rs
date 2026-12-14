//! Безопасные оптимизации типизированного Visual Expression IR.
//!
//! Оптимизатор работает только с локальными, чистыми арифметическими,
//! сравнительными и Boolean-операциями. Он не меняет CFG, Operations,
//! OperationId, ValueId или SourceMap. Операции с потенциально неопределённым
//! результатом (например, деление на ноль и переполнение MIN / -1) не сворачиваются.

use std::collections::HashMap;

use super::ir::{
    ArithmeticOperation, ComparisonOperation, IrExpression, IrExpressionKind,
    IrExpressionOperand, IrOpcode, IrTerminator, IrType, IrValueId, LogicOperation, VisualIr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptimizationReport {
    pub folded_expressions: usize,
    pub graphs_processed: usize,
    pub iterations: usize,
    pub simplified_branches: usize,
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

/// Запускает Constant Folding / Constant Propagation до неподвижной точки.
///
/// Сохраняет ID выражений, исходные операции и их входы. За счёт этого
/// downstream SourceMap продолжает указывать на те же Blueprint Nodes.
pub fn run_optimization_passes(ir: &mut VisualIr) -> OptimizationReport {
    let mut report = OptimizationReport {
        graphs_processed: ir.graphs.len(),
        ..OptimizationReport::default()
    };

    for graph in &mut ir.graphs {
        let mut constants = ConstantMap::new();
        let max_iterations = graph.expressions.expressions.len().max(1);

        for _ in 0..max_iterations {
            report.iterations = report.iterations.saturating_add(1);
            let mut changed = false;

            for expression in &mut graph.expressions.expressions {
                if let IrExpressionKind::Constant { value, .. } = &expression.kind {
                    constants.insert(
                        expression.id.clone(),
                        (expression.data_type, value.clone()),
                    );
                    continue;
                }

                if let Some((value, opcode, operands)) =
                    fold_expression(expression, &constants)
                {
                    expression.kind = IrExpressionKind::Constant {
                        value: value.clone(),
                        opcode,
                        operands,
                    };
                    constants.insert(
                        expression.id.clone(),
                        (expression.data_type, value),
                    );
                    report.folded_expressions =
                        report.folded_expressions.saturating_add(1);
                    changed = true;
                }
            }

            if !changed {
                break;
            }
        }

        // После свёртки Data Expressions оставляем Branch Terminator,
        // но удаляем невыбранную ветку и её Execution Edge.
        //
        // Сопоставляем Source Pin ID с реальными IR Pins: ID не обязан
        // совпадать с именем "true"/"false".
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
                        Some((condition.clone(), selected, rejected_pin_id))
                    }),
                _ => None,
            };

            if let Some((condition, selected_target, rejected_pin_id)) = replacement {
                let selected_is_true = graph
                    .operations
                    .iter()
                    .find(|operation| operation.source_node_id == block.id.node_id)
                    .and_then(|operation| {
                        operation.pins.iter().find(|pin| pin.id == selected_target.source_pin_id)
                    })
                    .is_some_and(|pin| pin.name.eq_ignore_ascii_case("true"));

                block.terminator = IrTerminator::Branch {
                    condition,
                    then_target: if selected_is_true {
                        Some(selected_target.clone())
                    } else {
                        None
                    },
                    else_target: if selected_is_true {
                        None
                    } else {
                        Some(selected_target)
                    },
                };

                // Удаляем ребро по его реальному Pin ID, не по имени пина.
                if let Some(rejected_pin_id) = rejected_pin_id {
                    graph.edges.retain(|edge| {
                        edge.from_node != block.id.node_id || edge.from_pin != rejected_pin_id
                    });
                }

                report.simplified_branches =
                    report.simplified_branches.saturating_add(1);
            }
        }
    }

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
        };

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
            IrTerminator::Jump { target } if target.block_id.node_id == "then"
        ));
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
