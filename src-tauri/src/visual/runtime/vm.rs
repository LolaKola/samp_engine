//! Исполнитель Visual IR: ограниченный детерминированный runtime для Blueprint-графов.
//!
//! VM исполняет CFG и вычисляет типизированные выражения. Внешние SA-MP API
//! не вызываются напрямую: такие действия возвращаются как RuntimeEffect для
//! последующего безопасного подключения к host adapter.

use std::collections::HashMap;

use super::debugger::{BlueprintDebugSession, DebugSessionStatus};
use crate::visual::compiler::ir::{
    ArithmeticOperation, ComparisonOperation, IrBlockId, IrExpressionKind, IrExpressionOperand,
    IrGraph, IrOpcode, IrTerminator, IrType, IrValueId, IrVariable, LogicOperation, VisualIr,
};

const MAX_EXPRESSION_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeValue {
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Vector2([f64; 2]),
    Vector3([f64; 3]),
    Rotator([f64; 3]),
    Transform { position: [f64; 3], rotation: [f64; 3], scale: [f64; 3] },
    None,
}

impl RuntimeValue {
    fn parse(data_type: IrType, raw: &str) -> Result<Self, String> {
        let value = match data_type {
            IrType::Boolean => Self::Boolean(match raw.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => true,
                "false" | "0" | "" => false,
                _ => return Err(format!("Некорректное Boolean значение: {raw}")),
            }),
            IrType::Integer => Self::Integer(raw.trim().parse().map_err(|_| format!("Некорректное Integer значение: {raw}"))?),
            IrType::Float => Self::Float(raw.trim().parse().map_err(|_| format!("Некорректное Float значение: {raw}"))?),
            IrType::String => Self::String(raw.to_owned()),
            IrType::Execution => Self::None,
            IrType::Vector2 | IrType::Vector3 | IrType::Rotator | IrType::Transform => {
                return Err(format!("Runtime literal пока не поддерживает составной тип {data_type:?}"));
            }
        };
        Ok(value)
    }

    fn as_bool(&self) -> Result<bool, String> {
        match self {
            Self::Boolean(value) => Ok(*value),
            _ => Err("Ожидалось Boolean значение".into()),
        }
    }

    fn as_integer(&self) -> Result<i64, String> {
        match self {
            Self::Integer(value) => Ok(*value),
            _ => Err("Ожидалось Integer значение".into()),
        }
    }

    fn as_float(&self) -> Result<f64, String> {
        match self {
            Self::Float(value) => Ok(*value),
            Self::Integer(value) => Ok(*value as f64),
            _ => Err("Ожидалось числовое значение".into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEffect {
    Print(String),
    NativeCall { symbol: String, arguments: Vec<RuntimeValue> },
    ExternalCall { symbol: String, arguments: Vec<RuntimeValue> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeStatus {
    Completed,
    Paused,
    StepLimitReached,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeExecutionResult {
    pub status: RuntimeStatus,
    pub graph_id: String,
    pub executed_nodes: usize,
    pub values: HashMap<IrValueId, RuntimeValue>,
    pub variables: HashMap<String, RuntimeValue>,
    pub effects: Vec<RuntimeEffect>,
    pub error: Option<String>,
}

struct ExpressionEvaluator<'a> {
    graph: &'a IrGraph,
    // Runtime snapshot владеет переменными, чтобы VM могла безопасно обновлять их.
    variables: HashMap<String, RuntimeValue>,
    values: HashMap<IrValueId, RuntimeValue>,
    active: Vec<IrValueId>,
}

impl<'a> ExpressionEvaluator<'a> {
    fn new(graph: &'a IrGraph, variables: &HashMap<String, RuntimeValue>) -> Self {
        Self { graph, variables: variables.clone(), values: HashMap::new(), active: Vec::new() }
    }

    fn operand(&mut self, operand: &IrExpressionOperand, depth: usize) -> Result<RuntimeValue, String> {
        match operand {
            IrExpressionOperand::Value(id) => self.value(id, depth + 1),
            IrExpressionOperand::Literal { data_type, value } => RuntimeValue::parse(*data_type, value),
            IrExpressionOperand::Unbound { data_type } => match data_type {
                IrType::Boolean => Ok(RuntimeValue::Boolean(false)),
                IrType::Integer => Ok(RuntimeValue::Integer(0)),
                IrType::Float => Ok(RuntimeValue::Float(0.0)),
                IrType::String => Ok(RuntimeValue::String(String::new())),
                _ => Err(format!("Нет значения для неподключённого входа {data_type:?}")),
            },
        }
    }

    fn value(&mut self, id: &IrValueId, depth: usize) -> Result<RuntimeValue, String> {
        if depth > MAX_EXPRESSION_DEPTH { return Err("Превышена глубина вычисления Expression IR".into()); }
        if let Some(value) = self.values.get(id) { return Ok(value.clone()); }
        if self.active.contains(id) { return Err(format!("Обнаружен цикл Data Flow: {}:{}", id.node_id, id.pin_id)); }
        let expression = self.graph.expressions.expressions.iter().find(|item| item.id == *id)
            .ok_or_else(|| format!("Expression IR не содержит значение {}:{}", id.node_id, id.pin_id))?;
        self.active.push(id.clone());
        let kind = expression.kind.clone();
        // Closure гарантирует очистку active stack даже при ошибке вложенного operand.
        let result = (|| -> Result<RuntimeValue, String> {
            match kind {
            IrExpressionKind::VariableRead { variable_id } => {
                let variable_id = variable_id.ok_or_else(|| format!("Variable Read {} не имеет variableId", id.node_id))?;
                self.variables.get(&variable_id).cloned().ok_or_else(|| format!("Переменная {variable_id} не инициализирована"))
            }
            IrExpressionKind::Constant { value, .. } => RuntimeValue::parse(expression.data_type, &value),
            IrExpressionKind::Operation { opcode, operands } => {
                let mut args = Vec::with_capacity(operands.len());
                for operand in &operands { args.push(self.operand(operand, depth + 1)?); }
                evaluate_opcode(&opcode, &args)
            }
            IrExpressionKind::EventParameter { parameter_name, .. } => Err(format!("Event parameter {parameter_name} не передан в Runtime Context")),
            IrExpressionKind::EntryParameter { parameter_name, .. } => Err(format!("Function parameter {parameter_name} не передан в Runtime Context")),
            }
        })();
        self.active.pop();
        let result = result?;
        self.values.insert(id.clone(), result.clone());
        Ok(result)
    }
}

fn evaluate_opcode(opcode: &IrOpcode, args: &[RuntimeValue]) -> Result<RuntimeValue, String> {
    let arg = |index: usize| args.get(index).ok_or_else(|| format!("Недостаточно аргументов для {opcode:?}"));
    match opcode {
        IrOpcode::Arithmetic(operation) => {
            let left = arg(0)?;
            let right = arg(1)?;
            match (left, right) {
                (RuntimeValue::Integer(a), RuntimeValue::Integer(b)) => {
                    let value = match operation {
                        ArithmeticOperation::Add => a.checked_add(*b),
                        ArithmeticOperation::Subtract => a.checked_sub(*b),
                        ArithmeticOperation::Multiply => a.checked_mul(*b),
                        ArithmeticOperation::Divide if *b != 0 => a.checked_div(*b),
                        ArithmeticOperation::Divide => return Err("Деление Integer на ноль".into()),
                    }.ok_or_else(|| "Переполнение Integer арифметики".to_string())?;
                    Ok(RuntimeValue::Integer(value))
                }
                _ => {
                    let a = left.as_float()?; let b = right.as_float()?;
                    if matches!(operation, ArithmeticOperation::Divide) && b == 0.0 { return Err("Деление Float на ноль".into()); }
                    let value = match operation { ArithmeticOperation::Add => a + b, ArithmeticOperation::Subtract => a - b, ArithmeticOperation::Multiply => a * b, ArithmeticOperation::Divide => a / b };
                    if !value.is_finite() { return Err("Float арифметика вернула не конечное значение".into()); }
                    Ok(RuntimeValue::Float(value))
                }
            }
        }
        IrOpcode::Compare(operation) => {
            let a = arg(0)?; let b = arg(1)?;
            let ordering = match (a, b) {
                (RuntimeValue::Integer(a), RuntimeValue::Integer(b)) => a.partial_cmp(b),
                (RuntimeValue::Float(a), RuntimeValue::Float(b)) => a.partial_cmp(b),
                (RuntimeValue::Integer(_), RuntimeValue::Float(_)) | (RuntimeValue::Float(_), RuntimeValue::Integer(_)) => a.as_float()?.partial_cmp(&b.as_float()?),
                (RuntimeValue::String(a), RuntimeValue::String(b)) => a.partial_cmp(b),
                (RuntimeValue::Boolean(a), RuntimeValue::Boolean(b)) => a.partial_cmp(b),
                _ => return Err("Несовместимые типы Compare".into()),
            }.ok_or_else(|| "Compare получил NaN".to_string())?;
            let equal = a == b || ordering.is_eq();
            Ok(RuntimeValue::Boolean(match operation { ComparisonOperation::Equal => equal, ComparisonOperation::NotEqual => !equal, ComparisonOperation::Less => ordering.is_lt(), ComparisonOperation::LessOrEqual => !ordering.is_gt(), ComparisonOperation::Greater => ordering.is_gt(), ComparisonOperation::GreaterOrEqual => !ordering.is_lt() }))
        }
        IrOpcode::Logic(operation) => {
            let a = arg(0)?.as_bool()?;
            let value = match operation { LogicOperation::And => a && arg(1)?.as_bool()?, LogicOperation::Or => a || arg(1)?.as_bool()?, LogicOperation::Not => !a };
            Ok(RuntimeValue::Boolean(value))
        }
        IrOpcode::ToFloat => Ok(RuntimeValue::Float(arg(0)?.as_float()?)),
        IrOpcode::ToInteger => {
            let value = arg(0)?.as_float()?;
            if !value.is_finite() || value < i64::MIN as f64 || value > i64::MAX as f64 { return Err("To Integer: значение вне диапазона".into()); }
            Ok(RuntimeValue::Integer(value.trunc() as i64))
        }
        _ => Err(format!("Opcode {opcode:?} пока не реализован в Runtime VM")),
    }
}

fn default_value(variable: &IrVariable) -> Result<RuntimeValue, String> {
    if let Some(value) = &variable.default_value { return RuntimeValue::parse(variable.data_type, value); }
    match variable.data_type {
        IrType::Boolean => Ok(RuntimeValue::Boolean(false)),
        IrType::Integer => Ok(RuntimeValue::Integer(0)),
        IrType::Float => Ok(RuntimeValue::Float(0.0)),
        IrType::String => Ok(RuntimeValue::String(String::new())),
        _ => Err(format!("Нет runtime default для переменной {} ({:?})", variable.name, variable.data_type)),
    }
}

/// Исполняет один CFG-граф. Для каждого узла учитываются breakpoint и step debugger.
pub fn execute_graph(
    ir: &VisualIr,
    graph_id: &str,
    debugger: &mut BlueprintDebugSession,
    max_steps: usize,
) -> RuntimeExecutionResult {
    let Some(graph) = ir.graphs.iter().find(|graph| graph.id == graph_id) else {
        return failed_result(graph_id, "Visual IR graph не найден".into());
    };
    if max_steps == 0 { return failed_result(graph_id, "max_steps должен быть больше нуля".into()); }
    if debugger.status != DebugSessionStatus::Running { return failed_result(graph_id, "Debugger session должна быть Running".into()); }

    let mut variables = HashMap::new();
    for variable in &ir.globals {
        match default_value(variable) { Ok(value) => { variables.insert(variable.id.clone(), value); }, Err(error) => return failed_result(graph_id, error) }
    }
    let mut current = match graph.control_flow.entry_blocks.first() {
        Some(block) => block.clone(),
        None => return failed_result(graph_id, "В CFG отсутствует Entry Block".into()),
    };
    let mut executed_nodes = 0usize;
    let mut effects = Vec::new();
    // Остальные выходы Sequence выполняются после завершения текущей ветви.
    let mut sequence_continuations: Vec<IrBlockId> = Vec::new();
    let mut evaluator = ExpressionEvaluator::new(graph, &variables);

    while executed_nodes < max_steps {
        let Some(block) = graph.control_flow.blocks.iter().find(|block| block.id == current) else {
            return failed_result(graph_id, format!("CFG target {} не найден", current.node_id));
        };
        let Some(operation) = graph.operations.iter().find(|operation| operation.id == block.operation_id) else {
            return failed_result(graph_id, format!("IR operation {} не найдена", block.operation_id.node_id));
        };
        match debugger.record_operation(operation.id.clone(), false) {
            Ok(true) => return RuntimeExecutionResult { status: RuntimeStatus::Paused, graph_id: graph_id.into(), executed_nodes, values: evaluator.values, variables, effects, error: None },
            Ok(false) => {}
            Err(error) => return failed_result(graph_id, error.into()),
        }
        executed_nodes += 1;

        if matches!(&operation.opcode, IrOpcode::SetVariable) {
            let Some(variable_id) = operation.variable_id.as_ref() else { return failed_result(graph_id, format!("Set Variable {} не имеет variableId", operation.source_node_id)); };
            let Some(input) = operation.data_inputs.first() else { return failed_result(graph_id, format!("Set Variable {} не имеет Data Input", operation.source_node_id)); };
            let operand = match &input.source {
                crate::visual::compiler::ir::IrDataInputSource::Connection { source_node_id, source_pin_id } => IrExpressionOperand::Value(IrValueId { graph_id: graph_id.into(), node_id: source_node_id.clone(), pin_id: source_pin_id.clone() }),
                crate::visual::compiler::ir::IrDataInputSource::Literal { value } => IrExpressionOperand::Literal { data_type: input.data_type, value: value.clone() },
                crate::visual::compiler::ir::IrDataInputSource::Unbound => IrExpressionOperand::Unbound { data_type: input.data_type },
            };
            match evaluator.operand(&operand, 0) {
                Ok(value) => {
                    variables.insert(variable_id.clone(), value.clone());
                    evaluator.variables.insert(variable_id.clone(), value);
                }
                Err(error) => return failed_result(graph_id, error)
            }
        }

        if matches!(&operation.opcode, IrOpcode::Print) {
            if let Some(input) = operation.data_inputs.first() {
                let operand = match &input.source {
                    crate::visual::compiler::ir::IrDataInputSource::Connection { source_node_id, source_pin_id } => IrExpressionOperand::Value(IrValueId { graph_id: graph_id.into(), node_id: source_node_id.clone(), pin_id: source_pin_id.clone() }),
                    crate::visual::compiler::ir::IrDataInputSource::Literal { value } => IrExpressionOperand::Literal { data_type: input.data_type, value: value.clone() },
                    crate::visual::compiler::ir::IrDataInputSource::Unbound => IrExpressionOperand::Unbound { data_type: input.data_type },
                };
                match evaluator.operand(&operand, 0) { Ok(value) => effects.push(RuntimeEffect::Print(format!("{value:?}"))), Err(error) => return failed_result(graph_id, error) }
            }
        }

        if let Err(error) = debugger.record_operation(operation.id.clone(), true) { return failed_result(graph_id, error.into()); }
        if debugger.status == DebugSessionStatus::Paused {
            return RuntimeExecutionResult { status: RuntimeStatus::Paused, graph_id: graph_id.into(), executed_nodes, values: evaluator.values, variables, effects, error: None };
        }

        let next = match &block.terminator {
            IrTerminator::Jump { target } => Some(target.block_id.clone()),
            IrTerminator::Branch { condition, then_target, else_target } => {
                let condition = match evaluator.operand(condition, 0).and_then(|value| value.as_bool()) { Ok(value) => value, Err(error) => return failed_result(graph_id, error) };
                if condition { then_target.as_ref() } else { else_target.as_ref() }.map(|target| target.block_id.clone())
            }
            IrTerminator::Sequence { targets } => {
                // Выполняем Exec Outputs по порядку, сохраняя остальные ветви как продолжения.
                for target in targets.iter().skip(1).rev() {
                    sequence_continuations.push(target.block_id.clone());
                }
                targets.first().map(|target| target.block_id.clone())
            }
            IrTerminator::Dispatch { targets } => targets.first().map(|target| target.block_id.clone()),
            IrTerminator::Return | IrTerminator::Exit => return RuntimeExecutionResult { status: RuntimeStatus::Completed, graph_id: graph_id.into(), executed_nodes, values: evaluator.values, variables, effects, error: None },
            IrTerminator::ForEach { .. } | IrTerminator::ForEachWithBreak { .. } | IrTerminator::ForLoop { .. } | IrTerminator::LoopBreak | IrTerminator::LoopContinue => return failed_result(graph_id, "Циклы CFG требуют Loop Frame runtime и пока не исполняются".into()),
        };
        let next = next.or_else(|| sequence_continuations.pop());
        let Some(next) = next else { return RuntimeExecutionResult { status: RuntimeStatus::Completed, graph_id: graph_id.into(), executed_nodes, values: evaluator.values, variables, effects, error: None }; };
        current = next;
        // Новые значения Set Variable должны быть видны последующим выражениям.
        evaluator = ExpressionEvaluator::new(graph, &variables);
    }

    RuntimeExecutionResult { status: RuntimeStatus::StepLimitReached, graph_id: graph_id.into(), executed_nodes, values: evaluator.values, variables, effects, error: None }
}

fn failed_result(graph_id: &str, error: String) -> RuntimeExecutionResult {
    RuntimeExecutionResult { status: RuntimeStatus::Failed, graph_id: graph_id.into(), executed_nodes: 0, values: HashMap::new(), variables: HashMap::new(), effects: Vec::new(), error: Some(error) }
}

#[cfg(test)]
mod tests {
    use super::{evaluate_opcode, RuntimeValue};
    use crate::visual::compiler::ir::{ArithmeticOperation, IrOpcode};

    #[test]
    fn integer_addition_is_checked() {
        let result = evaluate_opcode(&IrOpcode::Arithmetic(ArithmeticOperation::Add), &[RuntimeValue::Integer(20), RuntimeValue::Integer(22)]);
        assert_eq!(result, Ok(RuntimeValue::Integer(42)));
    }

    #[test]
    fn integer_division_by_zero_is_rejected() {
        let result = evaluate_opcode(&IrOpcode::Arithmetic(ArithmeticOperation::Divide), &[RuntimeValue::Integer(10), RuntimeValue::Integer(0)]);
        assert!(result.is_err());
    }

    #[test]
    fn float_nan_is_rejected() {
        let result = evaluate_opcode(&IrOpcode::Arithmetic(ArithmeticOperation::Add), &[RuntimeValue::Float(f64::NAN), RuntimeValue::Float(1.0)]);
        assert!(result.is_err());
    }
}
