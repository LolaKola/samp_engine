use std::collections::{HashMap, HashSet};

use super::super::ir::{
    ArithmeticOperation, ComparisonOperation, IrDataInput, IrDataInputSource, IrExpressionKind,
    IrExpressionOperand, IrFunction, IrGraphKind, IrOpcode, IrOperation, IrPin, IrPinDirection,
    IrStruct, IrTerminator, IrType, IrValueId, IrVariable, LogicOperation, OperationId, VisualIr,
};

use super::{
    backend_diagnostic, format_pawn_literal, validate_pawn_identifier, PawnArrayLayout, PawnType,
    PAWN_STRING_CAPACITY,
};

use crate::diagnostics::Diagnostic;

/// Подготовительная инструкция для вычисления выражения.
///
/// Каждая инструкция связана с исходной Visual Operation.
/// Это позволяет PawnWriter создать точную Source Map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnExpressionStatement {
    pub code: String,
    pub operation_id: OperationId,
}

/// Результат генерации одного Pawn-выражения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnExpression {
    /// Pawn expression или имя временной переменной.
    pub value: String,

    /// Тип результата.
    pub data_type: IrType,

    /// Инструкции, которые должны выполниться перед использованием value.
    pub prelude: Vec<PawnExpressionStatement>,
}


#[derive(Debug, Clone, PartialEq, Eq)]
enum FormatSegment {
    Literal(String),
    Placeholder { key: String, specifier: String },
}

/// Разбирает форматную строку без выполнения форматирования на frontend.
fn parse_format_pattern(pattern: &str) -> Result<Vec<FormatSegment>, String> {
    let characters = pattern.chars().collect::<Vec<_>>();
    let mut segments = Vec::new();
    let mut literal = String::new();
    let mut index = 0usize;
    let mut next_positional_index = 0usize;

    while index < characters.len() {
        match characters[index] {
            '{' if characters.get(index + 1) == Some(&'{') => {
                literal.push('{');
                index += 2;
            }
            '{' => {
                if !literal.is_empty() {
                    segments.push(FormatSegment::Literal(std::mem::take(&mut literal)));
                }
                let closing = (index + 1..characters.len())
                    .find(|position| characters[*position] == '}')
                    .ok_or_else(|| "Не закрыта фигурная скобка плейсхолдера".to_string())?;
                let content = characters[index + 1..closing].iter().collect::<String>();

                if content.contains('{') {
                    return Err("Вложенные фигурные скобки в плейсхолдере запрещены".to_string());
                }

                let (raw_key, raw_specifier) = content
                    .split_once(':')
                    .map(|(key, specifier)| (key, specifier))
                    .unwrap_or((&content, ""));
                let raw_key = raw_key.trim();

                // Пустой {} получает следующий позиционный индекс.
                // Явные {0}, {1} сдвигают счётчик для последующих пустых скобок.
                let is_numeric = raw_key.chars().all(|character| character.is_ascii_digit());
                let key = if raw_key.is_empty() {
                    let key = next_positional_index.to_string();
                    next_positional_index += 1;
                    key
                } else if is_numeric {
                    let index = raw_key.parse::<usize>()
                        .map_err(|_| "Индекс аргумента Format String слишком велик".to_string())?;
                    next_positional_index = next_positional_index.max(index.saturating_add(1));
                    raw_key.to_string()
                } else {
                    let mut name_chars = raw_key.chars();
                    let valid_name = name_chars.next().is_some_and(|first| {
                        first.is_ascii_alphabetic() || first == '_'
                    }) && name_chars.all(|character| {
                        character.is_ascii_alphanumeric() || character == '_'
                    });
                    if !valid_name {
                        return Err(format!("Недопустимое имя аргумента Format String: {raw_key}"));
                    }
                    raw_key.to_string()
                };

                segments.push(FormatSegment::Placeholder {
                    key,
                    specifier: raw_specifier.trim().to_ascii_lowercase(),
                });
                index = closing + 1;
            }
            '}' if characters.get(index + 1) == Some(&'}') => {
                literal.push('}');
                index += 2;
            }
            '}' => {
                return Err("Одиночная закрывающая фигурная скобка в Format String".to_string());
            }
            character => {
                literal.push(character);
                index += 1;
            }
        }
    }

    if !literal.is_empty() {
        segments.push(FormatSegment::Literal(literal));
    }

    Ok(segments)
}

fn format_argument_pin_name(key: &str) -> String {
    if key.chars().all(|character| character.is_ascii_digit()) {
        format!("Arg{key}")
    } else {
        key.to_string()
    }
}

fn string_node_diagnostic(
    operation: &IrOperation,
    code: &str,
    message: impl Into<String>,
) -> Diagnostic {
    backend_diagnostic(code, message).with_graph_context(
        operation.id.graph_id.clone(),
        Some(operation.source_node_id.clone()),
    )
}

fn format_float_specifier(specifier: &str) -> Option<String> {
    match specifier {
        "" | "f" => Some("%f".to_string()),
        "n0" => Some("%.0f".to_string()),
        "n1" => Some("%.1f".to_string()),
        "n2" => Some("%.2f".to_string()),
        "n3" => Some("%.3f".to_string()),
        "n4" => Some("%.4f".to_string()),
        "n5" => Some("%.5f".to_string()),
        "n6" => Some("%.6f".to_string()),
        _ => None,
    }
}

/// Проверяет, можно ли безопасно представить тип и спецификатор через Pawn format().
fn format_placeholder_type_is_supported(data_type: IrType, specifier: &str) -> bool {
    match data_type {
        IrType::Integer => matches!(specifier, "" | "d" | "i" | "n0" | "x" | "hex" | "b" | "bin" | "c" | "hh:mm"),
        IrType::Float => format_float_specifier(specifier).is_some(),
        IrType::Boolean => matches!(specifier, "" | "bool"),
        IrType::String => matches!(specifier, "" | "s"),
        IrType::Vector2 | IrType::Vector3 | IrType::Rotator | IrType::Transform => {
            format_float_specifier(specifier).is_some()
        }
        IrType::Execution => false,
    }
}

/// Проверяет Format String на границе Rust Backend до генерации Pawn.
pub(super) fn validate_format_string_operation(
    operation: &IrOperation,
) -> Result<(), Diagnostic> {
    let fail = |message: String| {
        string_node_diagnostic(operation, "VISUAL_BACKEND_INVALID_FORMAT_STRING", message)
    };

    let format_pin = operation.pins.iter().find(|pin| {
        pin.direction == IrPinDirection::Input
            && pin.name.eq_ignore_ascii_case("Format")
            && pin.data_type == IrType::String
    }).ok_or_else(|| fail("Format String должен иметь String Input с именем Format".to_string()))?;

    let output_pins = operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Output)
        .collect::<Vec<_>>();

    if output_pins.len() != 1
        || output_pins[0].name != "Result"
        || output_pins[0].data_type != IrType::String
    {
        return Err(fail("Format String должен иметь единственный String Output Result".to_string()));
    }

    if operation.pins.iter().any(|pin| pin.data_type == IrType::Execution) {
        return Err(fail("Format String является чистой Data-нодой и не принимает Exec Pins".to_string()));
    }

    let format_input = operation.data_inputs.iter()
        .find(|input| input.target_pin_id == format_pin.id)
        .ok_or_else(|| fail("Для пина Format отсутствует Data Input".to_string()))?;

    let pattern = match &format_input.source {
        IrDataInputSource::Literal { value } => value,
        IrDataInputSource::Connection { .. } => {
            return Err(fail("Шаблон Format должен быть константным, чтобы Rust мог построить динамические пины".to_string()));
        }
        IrDataInputSource::Unbound => {
            return Err(fail("Шаблон Format не задан".to_string()));
        }
    };

    let segments = parse_format_pattern(pattern).map_err(fail)?;
    let argument_pins = operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Input && pin.id != format_pin.id)
        .collect::<Vec<_>>();
    let mut pins_by_name = HashMap::<String, &IrPin>::new();

    for pin in argument_pins {
        let normalized_name = pin.name.to_ascii_lowercase();
        if normalized_name == "result" || normalized_name == "format" {
            return Err(fail(format!("Имя аргумента {} зарезервировано", pin.name)));
        }
        if pins_by_name.insert(normalized_name, pin).is_some() {
            return Err(fail(format!("Повторяется аргумент {}", pin.name)));
        }
        if !matches!(
            pin.data_type,
            IrType::Integer
                | IrType::Float
                | IrType::Boolean
                | IrType::String
                | IrType::Vector2
                | IrType::Vector3
                | IrType::Rotator
                | IrType::Transform
        ) {
            return Err(fail(format!(
                "Тип {:?} пока не поддерживается Format String в Pawn",
                pin.data_type
            )));
        }
    }

    let mut required_names = std::collections::HashSet::<String>::new();
    for segment in segments {
        let FormatSegment::Placeholder { key, specifier } = segment else {
            continue;
        };

        let pin_name = format_argument_pin_name(&key);
        let normalized_name = pin_name.to_ascii_lowercase();
        let pin = pins_by_name.get(&normalized_name)
            .ok_or_else(|| fail(format!(
                "Для плейсхолдера {{{key}}} отсутствует входной пин {pin_name}"
            )))?;

        if !format_placeholder_type_is_supported(pin.data_type, &specifier) {
            return Err(fail(format!(
                "Спецификатор '{}' несовместим с типом {:?} аргумента {}",
                specifier, pin.data_type, pin_name
            )));
        }
        required_names.insert(normalized_name);
    }

    if required_names.len() != pins_by_name.len() {
        return Err(fail(
            "Список динамических входов не совпадает с плейсхолдерами Format String".to_string()
        ));
    }
    if required_names.len() > 16 {
        return Err(fail("Format String поддерживает не более 16 уникальных аргументов".to_string()));
    }

    Ok(())
}

/// Проверяет Append: только String Data Pins, минимум два входа и Result.
pub(super) fn validate_append_string_operation(
    operation: &IrOperation,
) -> Result<(), Diagnostic> {
    let fail = |message: String| {
        string_node_diagnostic(operation, "VISUAL_BACKEND_INVALID_APPEND", message)
    };

    let inputs = operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Input)
        .collect::<Vec<_>>();
    let outputs = operation.pins.iter()
        .filter(|pin| pin.direction == IrPinDirection::Output)
        .collect::<Vec<_>>();

    if inputs.len() < 2 || inputs.iter().any(|pin| pin.data_type != IrType::String) {
        return Err(fail("Append требует минимум два String Input".to_string()));
    }
    if outputs.len() != 1 || outputs[0].name != "Result" || outputs[0].data_type != IrType::String {
        return Err(fail("Append должен иметь единственный String Output Result".to_string()));
    }

    Ok(())
}

/// Генератор выражений одного Visual Graph.
///
/// Один экземпляр соответствует одному Event Graph
/// или одному Function Graph.
///
/// Emitter не записывает готовый файл самостоятельно.
/// Он возвращает выражение и подготовительные инструкции,
/// которые позднее записываются через PawnWriter.
pub struct PawnExpressionEmitter {
    graph_id: String,
    graph_kind: IrGraphKind,

    operations: HashMap<String, IrOperation>,
    expressions: HashMap<IrValueId, super::super::ir::IrExpression>,

    variables: HashMap<String, IrVariable>,
    structures: HashMap<String, IrStruct>,
    functions: HashMap<String, IrFunction>,

    emitted_operations: HashSet<String>,
    emitting_operations: HashSet<String>,

    resolved_values: HashMap<IrValueId, String>,
    resolving_values: HashSet<IrValueId>,

    /// Значения, которые реально читаются другими узлами/CFG.
    used_values: HashSet<IrValueId>,
    /// Значения, явно запрошенные текущим emitter.
    requested_values: HashSet<IrValueId>,

    reserved_names: HashSet<String>,
    next_temp: usize,
    /// Имена временных переменных активных For Each, зарезервированные общим allocator.
    array_loop_symbols: HashMap<String, (String, String)>,
    /// Индекс активного For Loop, доступный через его Index Data Output.
    for_loop_symbols: HashMap<String, String>,
}

impl PawnExpressionEmitter {
    /// Создаёт Emitter для конкретного графа.
    ///
    /// Visual IR должен предварительно пройти validate_visual_ir
    /// и validate_backend_input.
    pub fn new(ir: &VisualIr, graph_id: &str) -> Result<Self, Diagnostic> {
        let graph = ir
            .graphs
            .iter()
            .find(|graph| graph.id == graph_id)
            .ok_or_else(|| {
                backend_diagnostic(
                    "VISUAL_BACKEND_GRAPH_NOT_FOUND",
                    format!("Pawn Expression Emitter: Graph {} не найден", graph_id),
                )
            })?;

        let graph_kind = graph.kind.clone();

        let mut operations = HashMap::new();

        for operation in &graph.operations {
            if operations
                .insert(operation.source_node_id.clone(), operation.clone())
                .is_some()
            {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_DUPLICATE_OPERATION",
                    format!("Повторяющаяся Operation {}", operation.source_node_id),
                )
                .with_graph_context(graph_id.to_string(), Some(operation.source_node_id.clone())));
            }
        }

        let mut expressions = HashMap::new();

        for expression in &graph.expressions.expressions {
            if expressions
                .insert(expression.id.clone(), expression.clone())
                .is_some()
            {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_DUPLICATE_EXPRESSION",
                    format!(
                        "Повторяющийся Expression {} / {}",
                        expression.id.node_id, expression.id.pin_id
                    ),
                )
                .with_graph_context(graph_id.to_string(), Some(expression.id.node_id.clone())));
            }
        }

        // Собираем реальные потребители Data Values заранее.
        // Это позволяет не создавать временные переменные для неиспользуемых
        // scalar ReturnValue/Success, не затрагивая обязательные ref/out outputs.
        let mut used_values = HashSet::new();

        for operation in &graph.operations {
            for input in &operation.data_inputs {
                if let IrDataInputSource::Connection {
                    source_node_id,
                    source_pin_id,
                } = &input.source
                {
                    used_values.insert(IrValueId {
                        graph_id: graph_id.to_string(),
                        node_id: source_node_id.clone(),
                        pin_id: source_pin_id.clone(),
                    });
                }
            }
        }

        for expression in &graph.expressions.expressions {
            if let IrExpressionKind::Operation { operands, .. } = &expression.kind {
                for operand in operands {
                    if let IrExpressionOperand::Value(value_id) = operand {
                        used_values.insert(value_id.clone());
                    }
                }
            }
        }

        for block in &graph.control_flow.blocks {
            if let IrTerminator::Branch {
                condition: IrExpressionOperand::Value(value_id),
                ..
            } = &block.terminator
            {
                used_values.insert(value_id.clone());
            }
        }

        let structures = ir.structs.iter().cloned().map(|structure| (structure.id.clone(), structure)).collect::<HashMap<_, _>>();

        let functions = ir
            .functions
            .iter()
            .cloned()
            .map(|function| (function.id.clone(), function))
            .collect::<HashMap<_, _>>();

        let mut variables = ir
            .globals
            .iter()
            .cloned()
            .map(|variable| (variable.id.clone(), variable))
            .collect::<HashMap<_, _>>();

        if let IrGraphKind::Function { function_id } = &graph_kind {
            let function = functions.get(function_id).ok_or_else(|| {
                backend_diagnostic(
                    "VISUAL_BACKEND_FUNCTION_NOT_FOUND",
                    format!(
                        "Function Graph {} ссылается на отсутствующую функцию {}",
                        graph_id, function_id
                    ),
                )
            })?;

            for variable in &function.local_variables {
                variables.insert(variable.id.clone(), variable.clone());
            }
        }

        // Резервируем пользовательские имена.
        // Временные переменные не должны перекрывать параметры,
        // функции или пользовательские переменные.
        let mut reserved_names = HashSet::new();

        for variable in &ir.globals {
            reserved_names.insert(variable.name.to_ascii_lowercase());
        }

        for function in &ir.functions {
            reserved_names.insert(function.name.to_ascii_lowercase());

            for pin in function.inputs.iter().chain(&function.outputs) {
                reserved_names.insert(pin.name.to_ascii_lowercase());
            }

            for variable in &function.local_variables {
                reserved_names.insert(variable.name.to_ascii_lowercase());
            }
        }

        for operation in &graph.operations {
            for pin in &operation.pins {
                if pin.data_type != IrType::Execution {
                    reserved_names.insert(pin.name.to_ascii_lowercase());
                }
            }
        }

        Ok(Self {
            graph_id: graph_id.to_string(),
            graph_kind,

            operations,
            expressions,

            variables,
            structures,
            functions,

            emitted_operations: HashSet::new(),
            emitting_operations: HashSet::new(),

            resolved_values: HashMap::new(),
            resolving_values: HashSet::new(),

            used_values,
            requested_values: HashSet::new(),

            reserved_names,
            next_temp: 0,
            array_loop_symbols: HashMap::new(),
            for_loop_symbols: HashMap::new(),
        })
    }

    pub(super) fn enter_array_for_each(&mut self, node_id: &str, index_name: &str, length_name: &str) {
        self.array_loop_symbols.insert(node_id.to_string(), (index_name.to_string(), length_name.to_string()));
    }

    pub(super) fn leave_array_for_each(&mut self, node_id: &str) {
        self.array_loop_symbols.remove(node_id);
    }

    /// Регистрирует Index Data Output текущего For Loop.
    pub(super) fn enter_for_loop(&mut self, node_id: &str, index_name: &str) {
        self.for_loop_symbols.insert(node_id.to_string(), index_name.to_string());
    }

    pub(super) fn leave_for_loop(&mut self, node_id: &str) {
        self.for_loop_symbols.remove(node_id);
    }

    fn diagnostic(
        &self,
        code: &str,
        message: impl Into<String>,
        node_id: Option<&str>,
    ) -> Diagnostic {
        backend_diagnostic(code, message)
            .with_graph_context(self.graph_id.clone(), node_id.map(str::to_string))
    }

    fn operation_diagnostic(
        &self,
        operation: &IrOperation,
        code: &str,
        message: impl Into<String>,
    ) -> Diagnostic {
        self.diagnostic(code, message, Some(&operation.source_node_id))
    }

    /// Проверяет, нужен ли scalar output вызывающей стороне.
    ///
    /// Reference outputs остаются обязательными аргументами Pawn ABI даже
    /// тогда, когда их значение дальше не используется.
    fn is_output_value_used(&self, operation: &IrOperation, pin: &IrPin) -> bool {
        let value_id = IrValueId {
            graph_id: self.graph_id.clone(),
            node_id: operation.source_node_id.clone(),
            pin_id: pin.id.clone(),
        };

        self.used_values.contains(&value_id) || self.requested_values.contains(&value_id)
    }

    /// Преобразует типизированный Data Input в Expression Operand.
    fn operand_from_input(&self, input: &IrDataInput) -> IrExpressionOperand {
        match &input.source {
            IrDataInputSource::Connection {
                source_node_id,
                source_pin_id,
            } => IrExpressionOperand::Value(IrValueId {
                graph_id: self.graph_id.clone(),
                node_id: source_node_id.clone(),
                pin_id: source_pin_id.clone(),
            }),

            IrDataInputSource::Literal { value } => IrExpressionOperand::Literal {
                data_type: input.data_type,
                value: value.clone(),
            },

            IrDataInputSource::Unbound => IrExpressionOperand::Unbound {
                data_type: input.data_type,
            },
        }
    }

    /// Разрешает произвольный Expression Operand.
    pub fn resolve(&mut self, operand: &IrExpressionOperand) -> Result<PawnExpression, Diagnostic> {
        match operand {
            IrExpressionOperand::Value(value_id) => self.resolve_value(value_id),

            IrExpressionOperand::Literal { data_type, value } => {
                let value = format_pawn_literal(*data_type, value).map_err(|diagnostic| {
                    diagnostic.with_graph_context(self.graph_id.clone(), None)
                })?;

                Ok(PawnExpression {
                    value,
                    data_type: *data_type,
                    prelude: Vec::new(),
                })
            }

            IrExpressionOperand::Unbound { data_type } => Err(self.diagnostic(
                "VISUAL_BACKEND_UNBOUND_OPERAND",
                format!(
                    "Невозможно сгенерировать неподключённый Operand типа {:?}",
                    data_type
                ),
                None,
            )),
        }
    }

    /// Разрешает Expression Value по стабильному Value ID.
    pub fn resolve_value(&mut self, value_id: &IrValueId) -> Result<PawnExpression, Diagnostic> {
        if value_id.graph_id != self.graph_id {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_CROSS_GRAPH_VALUE",
                format!(
                    "Expression Value {} принадлежит другому Graph",
                    value_id.node_id
                ),
                Some(&value_id.node_id),
            ));
        }

        self.requested_values.insert(value_id.clone());

        let expression = self.expressions.get(value_id).cloned().ok_or_else(|| {
            self.diagnostic(
                "VISUAL_BACKEND_EXPRESSION_NOT_FOUND",
                format!(
                    "Expression {} / {} не найден",
                    value_id.node_id, value_id.pin_id
                ),
                Some(&value_id.node_id),
            )
        })?;

        if let Some(value) = self.resolved_values.get(value_id) {
            return Ok(PawnExpression {
                value: value.clone(),
                data_type: expression.data_type,
                prelude: Vec::new(),
            });
        }

        if !self.resolving_values.insert(value_id.clone()) {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_EXPRESSION_CYCLE",
                format!(
                    "Обнаружена циклическая зависимость Expression {} / {}",
                    value_id.node_id, value_id.pin_id
                ),
                Some(&value_id.node_id),
            ));
        }

        let result = self.resolve_expression(&expression);

        self.resolving_values.remove(value_id);

        if let Ok(value) = &result {
            self.resolved_values
                .insert(value_id.clone(), value.value.clone());
        }

        result
    }

    fn resolve_expression(
        &mut self,
        expression: &super::super::ir::IrExpression,
    ) -> Result<PawnExpression, Diagnostic> {
        match &expression.kind {
            IrExpressionKind::EventParameter {
                event_kind: _,
                parameter_name,
            } => {
                if self.graph_kind != IrGraphKind::Event {
                    return Err(self.diagnostic(
                        "VISUAL_BACKEND_INVALID_EVENT_PARAMETER",
                        "EventParameter находится вне Event Graph",
                        Some(&expression.id.node_id),
                    ));
                }

                validate_pawn_identifier(parameter_name).map_err(|diagnostic| {
                    diagnostic.with_graph_context(
                        self.graph_id.clone(),
                        Some(expression.id.node_id.clone()),
                    )
                })?;

                Ok(PawnExpression {
                    value: parameter_name.clone(),
                    data_type: expression.data_type,
                    prelude: Vec::new(),
                })
            }

            IrExpressionKind::EntryParameter {
                function_id,
                parameter_name,
            } => {
                let IrGraphKind::Function {
                    function_id: current_function_id,
                } = &self.graph_kind
                else {
                    return Err(self.diagnostic(
                        "VISUAL_BACKEND_INVALID_ENTRY_PARAMETER",
                        "EntryParameter находится вне Function Graph",
                        Some(&expression.id.node_id),
                    ));
                };

                if function_id != current_function_id {
                    return Err(self.diagnostic(
                        "VISUAL_BACKEND_FOREIGN_ENTRY_PARAMETER",
                        format!("Параметр {} принадлежит другой функции", parameter_name),
                        Some(&expression.id.node_id),
                    ));
                }

                validate_pawn_identifier(parameter_name).map_err(|diagnostic| {
                    diagnostic.with_graph_context(
                        self.graph_id.clone(),
                        Some(expression.id.node_id.clone()),
                    )
                })?;

                Ok(PawnExpression {
                    value: parameter_name.clone(),
                    data_type: expression.data_type,
                    prelude: Vec::new(),
                })
            }

            IrExpressionKind::Constant { value, .. } => {
                let value = format_pawn_literal(expression.data_type, value).map_err(|diagnostic| {
                    diagnostic.with_graph_context(
                        self.graph_id.clone(),
                        Some(expression.id.node_id.clone()),
                    )
                })?;

                Ok(PawnExpression {
                    value,
                    data_type: expression.data_type,
                    prelude: Vec::new(),
                })
            }

            IrExpressionKind::VariableRead { variable_id } => {
                let variable_id = variable_id.as_ref().ok_or_else(|| {
                    self.diagnostic(
                        "VISUAL_BACKEND_MISSING_VARIABLE_ID",
                        "VariableRead не содержит Variable ID",
                        Some(&expression.id.node_id),
                    )
                })?;

                let variable = self.variables.get(variable_id).cloned().ok_or_else(|| {
                    self.diagnostic(
                        "VISUAL_BACKEND_VARIABLE_NOT_FOUND",
                        format!("Переменная {} не найдена в текущем контексте", variable_id),
                        Some(&expression.id.node_id),
                    )
                })?;

                validate_pawn_identifier(&variable.name).map_err(|diagnostic| {
                    diagnostic.with_graph_context(
                        self.graph_id.clone(),
                        Some(expression.id.node_id.clone()),
                    )
                })?;

                Ok(PawnExpression {
                    value: variable.name,
                    data_type: expression.data_type,
                    prelude: Vec::new(),
                })
            }

            IrExpressionKind::Operation { opcode, .. } => {
                let operation = self
                    .operations
                    .get(&expression.id.node_id)
                    .cloned()
                    .ok_or_else(|| {
                        self.diagnostic(
                            "VISUAL_BACKEND_OPERATION_NOT_FOUND",
                            format!("Operation {} не найдена", expression.id.node_id),
                            Some(&expression.id.node_id),
                        )
                    })?;

                self.resolve_operation(&operation, opcode, &expression.id, expression.data_type)
            }
        }
    }

    /// Разрешает чистые Blueprint Array expressions через общий bounded-array ABI.
    ///
    /// Все вычисления используют logical count, а не физическую Capacity.
    /// Contains создаёт prelude-инструкции, которые SourceMap привязывает к исходному узлу.
    fn resolve_array_expression(
        &mut self, operation: &IrOperation, opcode: &IrOpcode,
        value_id: &IrValueId, output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_ARRAY_VARIABLE_MISSING",
                "Array expression не содержит Variable ID",
            )
        })?;

        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_ARRAY_VARIABLE_NOT_FOUND",
                format!("Array Variable '{}' не найдена", variable_id),
            )
        })?;

        let capacity = variable.array_capacity.ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_ARRAY_VARIABLE_REQUIRED",
                format!("Переменная '{}' не является bounded Array", variable.name),
            )
        })?;

        let layout = PawnArrayLayout::new(variable.data_type, capacity).map_err(|diagnostic| {
            diagnostic.with_graph_context(
                self.graph_id.clone(),
                Some(operation.source_node_id.clone()),
            )
        })?;

        match opcode {
            IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak => {
                let Some((index_name, length_name)) = self.array_loop_symbols.get(&operation.source_node_id).cloned() else {
                    return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_FOREACH_VALUE_OUTSIDE_LOOP",
                        "Element, Index и Length доступны только внутри тела Array For Each"));
                };
                let output_pin = operation.pins.iter().find(|pin|
                    pin.id == value_id.pin_id && pin.direction == IrPinDirection::Output)
                    .ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_FOREACH_OUTPUT_PIN",
                        "Не найден output pin Array For Each"))?;
                match output_pin.name.as_str() {
                    "Index" | "Array Index" if output_type == IrType::Integer => Ok(PawnExpression { value: index_name, data_type: IrType::Integer, prelude: Vec::new() }),
                    "Length" if output_type == IrType::Integer => Ok(PawnExpression { value: length_name, data_type: IrType::Integer, prelude: Vec::new() }),
                    "Element" | "Array Element" if output_type == variable.data_type => {
                        let result = self.allocate_temp_name();
                        let component = self.allocate_temp_name();
                        let declaration = self.temporary_declaration(operation, &result, variable.data_type)?;
                        let read = layout.emit_get_value_with_component(&variable.name, &index_name, &result, &component)?;
                        Ok(PawnExpression { value: result, data_type: variable.data_type,
                            prelude: vec![self.statement(operation, declaration), self.statement(operation, read)] })
                    }
                    _ => Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_FOREACH_OUTPUT_TYPE",
                        "Array For Each output pin имеет неверное имя или тип")),
                }
            }
            IrOpcode::ArrayLength => {
                if output_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_LENGTH_OUTPUT_TYPE",
                        "Array Length должен возвращать Integer",
                    ));
                }

                Ok(PawnExpression {
                    value: layout.emit_length_expression(&variable.name)?,
                    data_type: IrType::Integer,
                    prelude: Vec::new(),
                })
            }
            IrOpcode::ArrayIsValidIndex => {
                if output_type != IrType::Boolean {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_INDEX_OUTPUT_TYPE",
                        "Array Is Valid Index должен возвращать Boolean",
                    ));
                }

                let index = self.resolve_named_input(operation, "Index")?;
                if index.data_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_INDEX_INPUT_TYPE",
                        "Array Is Valid Index ожидает Integer Index",
                    ));
                }
                let mut prelude = index.prelude;
                let value = layout.emit_is_valid_index(&variable.name, &index.value)?;

                Ok(PawnExpression {
                    value,
                    data_type: IrType::Boolean,
                    prelude: std::mem::take(&mut prelude),
                })
            }
            IrOpcode::ArrayGet => {
                if output_type != variable.data_type {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_GET_TYPE_MISMATCH",
                        "Тип Value должен совпадать с типом элемента массива",
                    ));
                }

                let index = self.resolve_named_input(operation, "Index")?;
                if index.data_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_GET_INDEX_TYPE",
                        "Array Get Index должен иметь тип Integer",
                    ));
                }
                let mut prelude = index.prelude;
                let result = self.allocate_temp_name();
                let declaration = self.temporary_declaration(
                    operation,
                    &result,
                    variable.data_type,
                )?;
                let read = layout.emit_get_value(
                    &variable.name,
                    &index.value,
                    &result,
                )?;

                prelude.push(self.statement(operation, declaration));
                prelude.push(self.statement(operation, read));

                Ok(PawnExpression {
                    value: result,
                    data_type: output_type,
                    prelude,
                })
            }
            IrOpcode::ArrayRandomIndex => {
                if output_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_RANDOM_INDEX_OUTPUT_TYPE",
                        "Array Random Index должен возвращать Integer",
                    ));
                }

                let result = self.allocate_temp_name();
                let declaration = self.temporary_declaration(
                    operation,
                    &result,
                    IrType::Integer,
                )?;
                let randomize = layout.emit_random_index(&variable.name, &result)?;

                Ok(PawnExpression {
                    value: result.clone(),
                    data_type: IrType::Integer,
                    prelude: vec![
                        self.statement(operation, declaration),
                        self.statement(operation, format!("{} = -1;", result)),
                        self.statement(operation, randomize),
                    ],
                })
            }
            IrOpcode::ArrayFindIndex => {
                if output_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_FIND_INDEX_OUTPUT_TYPE", "Array Find Index должен возвращать Integer")); }
                let item = self.resolve_named_input(operation, "Value")?;
                if item.data_type != variable.data_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_FIND_INDEX_VALUE_TYPE", "Тип Value должен совпадать с типом элемента массива")); }
                let mut prelude = item.prelude;
                let result = self.allocate_temp_name();
                let scan = self.allocate_temp_name();
                let code = layout.emit_find_index(&variable.name, &item.value, &result, &scan)?;
                prelude.push(self.statement(operation, code));
                Ok(PawnExpression { value: result, data_type: IrType::Integer, prelude })
            }
            IrOpcode::ArrayContains => {
                if output_type != IrType::Boolean {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_CONTAINS_OUTPUT_TYPE",
                        "Array Contains должен возвращать Boolean",
                    ));
                }

                let item = self.resolve_named_input(operation, "Value")?;
                if item.data_type != variable.data_type {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_CONTAINS_VALUE_TYPE",
                        "Тип Value должен совпадать с типом элемента массива",
                    ));
                }
                let mut prelude = item.prelude;
                let result = self.allocate_temp_name();
                let index = self.allocate_temp_name();
                let code = layout.emit_contains(
                    &variable.name,
                    &item.value,
                    &index,
                    &result,
                )?;

                prelude.push(PawnExpressionStatement {
                    code,
                    operation_id: operation.id.clone(),
                });

                Ok(PawnExpression {
                    value: result,
                    data_type: IrType::Boolean,
                    prelude,
                })
            }
            _ => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_ARRAY_EXPRESSION",
                "Передана неподдерживаемая чистая Array Operation",
            )),
        }
    }

    /// Читает поле Blueprint Struct; массивы требуют Integer Index с bounds check.
    fn resolve_struct_get(&mut self, operation: &IrOperation, output_type: IrType) -> Result<PawnExpression, Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_MISSING", "Struct Get не содержит Variable ID"))?;
        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_NOT_FOUND", format!("Structure Variable {} не найдена", variable_id)))?;
        let structure_id = variable.structure_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_TYPE_REQUIRED", "Переменная не является Structure Variable"))?;
        let structure = self.structures.get(structure_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_NOT_FOUND", format!("Структура {} не найдена", structure_id)))?;
        let field_id = operation.pin_values.get("__structFieldId").map(String::as_str).filter(|id| !id.trim().is_empty()).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_MISSING", "Struct Get не содержит Field ID"))?;
        let field = structure.fields.iter().find(|field| field.id == field_id).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_UNKNOWN_STRUCT_FIELD", format!("Поле {} не найдено", field_id)))?;
        if field.data_type != output_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_TYPE_MISMATCH", "Тип Struct Get не совпадает с типом поля")); }
        let index = if variable.array_capacity.is_some() {
            let expression = self.resolve_named_input(operation, "Index")?;
            if expression.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_ARRAY_INDEX_TYPE", "Struct Array Index должен иметь тип Integer")); }
            Some(expression)
        } else { None };
        let access = super::structs::emit_struct_member_access(&structure, &variable.name, field_id, index.as_ref().map(|item| item.value.as_str()))
            .map_err(|diagnostic| diagnostic.with_graph_context(self.graph_id.clone(), Some(operation.source_node_id.clone())))?;
        if let (Some(index), Some(capacity)) = (index.as_ref(), variable.array_capacity) {
            let result = self.allocate_temp_name();
            let declaration = self.temporary_declaration(operation, &result, output_type)?;
            let mut prelude = index.prelude.clone();
            prelude.push(self.statement(operation, declaration));
            let guard = format!("({} >= 0 && {} < {})", index.value, index.value, capacity);
            match output_type {
                IrType::String => prelude.push(self.statement(operation, format!("if ({guard}) format({result}, sizeof {result}, \"%s\", {access});"))),
                IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                    let count = match output_type { IrType::Vector2 => 2, IrType::Transform => 9, _ => 3 };
                    let component = self.allocate_temp_name();
                    prelude.push(self.statement(operation, format!("if ({guard}) for (new {component} = 0; {component} < {count}; {component}++) {result}[{component}] = {access}[{component}];")));
                }
                _ => prelude.push(self.statement(operation, format!("if ({guard}) {result} = {access};"))),
            }
            return Ok(PawnExpression { value: result, data_type: output_type, prelude });
        }
        Ok(PawnExpression { value: access, data_type: output_type, prelude: index.map(|item| item.prelude).unwrap_or_default() })
    }

    /// Разбирает Structure Variable на типизированные Data Outputs.
    fn resolve_struct_break(&mut self, operation: &IrOperation, value_id: &IrValueId, output_type: IrType) -> Result<PawnExpression, Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_MISSING", "Break Struct не содержит Variable ID"))?;
        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_NOT_FOUND", format!("Structure Variable {} не найдена", variable_id)))?;
        let structure_id = variable.structure_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_TYPE_REQUIRED", "Переменная не является Structure Variable"))?;
        let structure = self.structures.get(structure_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_NOT_FOUND", format!("Структура {} не найдена", structure_id)))?;
        let output_pin = operation.pins.iter().find(|pin| pin.id == value_id.pin_id && pin.direction == IrPinDirection::Output).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_BREAK_PIN_MISSING", "Break Struct output pin не найден"))?;
        let key = format!("__structFieldId:{}", output_pin.id);
        let field_id = operation.pin_values.get(&key).map(String::as_str).filter(|id| !id.trim().is_empty()).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_MISSING", format!("Break Struct output {} не связан с Field ID", output_pin.name)))?;
        let field = structure.fields.iter().find(|field| field.id == field_id).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_UNKNOWN_STRUCT_FIELD", format!("Поле {} не найдено", field_id)))?;
        if field.data_type != output_type || output_pin.data_type != output_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_TYPE_MISMATCH", format!("Тип выхода {} не совпадает с типом поля", output_pin.name))); }
        let index = if variable.array_capacity.is_some() {
            let expression = self.resolve_named_input(operation, "Index")?;
            if expression.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_ARRAY_INDEX_TYPE", "Break Struct Index должен иметь тип Integer")); }
            Some(expression)
        } else { None };
        let access = super::structs::emit_struct_member_access(&structure, &variable.name, field_id, index.as_ref().map(|item| item.value.as_str()))
            .map_err(|diagnostic| diagnostic.with_graph_context(self.graph_id.clone(), Some(operation.source_node_id.clone())))?;
        if let (Some(index), Some(capacity)) = (index.as_ref(), variable.array_capacity) {
            let result = self.allocate_temp_name();
            let declaration = self.temporary_declaration(operation, &result, output_type)?;
            let mut prelude = index.prelude.clone();
            prelude.push(self.statement(operation, declaration));
            let guard = format!("({} >= 0 && {} < {})", index.value, index.value, capacity);
            match output_type {
                IrType::String => prelude.push(self.statement(operation, format!("if ({guard}) format({result}, sizeof {result}, \"%s\", {access});"))),
                IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                    let count = match output_type { IrType::Vector2 => 2, IrType::Transform => 9, _ => 3 };
                    let component = self.allocate_temp_name();
                    prelude.push(self.statement(operation, format!("if ({guard}) for (new {component} = 0; {component} < {count}; {component}++) {result}[{component}] = {access}[{component}];")));
                }
                _ => prelude.push(self.statement(operation, format!("if ({guard}) {result} = {access};"))),
            }
            return Ok(PawnExpression { value: result, data_type: output_type, prelude });
        }
        Ok(PawnExpression { value: access, data_type: output_type, prelude: index.map(|item| item.prelude).unwrap_or_default() })
    }

    fn resolve_operation(
        &mut self,
        operation: &IrOperation,
        opcode: &IrOpcode,
        value_id: &IrValueId,
        output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        match opcode {
            IrOpcode::Custom { kind } if kind == "struct_get" => self.resolve_struct_get(operation, output_type),
            IrOpcode::Custom { kind } if kind == "struct_break" => self.resolve_struct_break(operation, value_id, output_type),

            IrOpcode::ArrayLength
            | IrOpcode::ArrayIsValidIndex
            | IrOpcode::ArrayContains
            | IrOpcode::ArrayGet
            | IrOpcode::ArrayRandomIndex
            | IrOpcode::ArrayFindIndex
            | IrOpcode::ArrayForEach
            | IrOpcode::ArrayForEachWithBreak => {
                self.resolve_array_expression(operation, opcode, value_id, output_type)
            }

            IrOpcode::ForLoop => {
                let index_name = self.for_loop_symbols.get(&operation.source_node_id).cloned()
                    .ok_or_else(|| self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_FOR_LOOP_INDEX_OUTSIDE_LOOP",
                        "For Loop Index доступен только внутри Loop Body",
                    ))?;
                let output_pin = operation.pins.iter().find(|pin|
                    pin.id == value_id.pin_id && pin.direction == IrPinDirection::Output
                ).ok_or_else(|| self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_FOR_LOOP_INDEX_PIN",
                    "For Loop Index Output Pin не найден",
                ))?;
                if output_pin.name != "Index" || output_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_FOR_LOOP_INDEX_TYPE",
                        "For Loop Index должен иметь тип Integer",
                    ));
                }
                Ok(PawnExpression { value: index_name, data_type: IrType::Integer, prelude: Vec::new() })
            }

            IrOpcode::Arithmetic(arithmetic) => {
                self.resolve_binary(operation, output_type, arithmetic.operator(), false)
            }

            IrOpcode::Compare(comparison) => {
                self.resolve_binary(operation, output_type, comparison.operator(), true)
            }

            IrOpcode::Logic(logic) => self.resolve_logic(operation, output_type, *logic),

            IrOpcode::ToFloat => {
                self.resolve_cast(operation, output_type, IrType::Integer, IrType::Float)
            }

            IrOpcode::ToInteger => {
                self.resolve_cast(operation, output_type, IrType::Float, IrType::Integer)
            }

            IrOpcode::Custom { kind } if kind == "format_string" => {
                self.resolve_format_string(operation, output_type)
            }

            IrOpcode::Custom { kind } if kind == "append_string" => {
                self.resolve_append_string(operation, output_type)
            }

            IrOpcode::MakeVector3 => {
                self.resolve_make_vector(operation, output_type, &["X", "Y", "Z"], IrType::Vector3)
            }

            IrOpcode::MakeVector2 => {
                self.resolve_make_vector(operation, output_type, &["X", "Y"], IrType::Vector2)
            }

            IrOpcode::BreakVector3 => self.resolve_break_vector(
                operation,
                value_id,
                output_type,
                IrType::Vector3,
                "Vector",
            ),

            IrOpcode::BreakVector2 => self.resolve_break_vector(
                operation,
                value_id,
                output_type,
                IrType::Vector2,
                "Vector2D",
            ),

            IrOpcode::MakeRotator => {
                self.resolve_make_vector(
                    operation,
                    output_type,
                    &["Pitch", "Yaw", "Roll"],
                    IrType::Rotator,
                )
            }

            IrOpcode::BreakRotator => self.resolve_break_vector(
                operation,
                value_id,
                output_type,
                IrType::Rotator,
                "Rotation",
            ),

            IrOpcode::MakeTransform => self.resolve_make_transform(operation, output_type),

            IrOpcode::BreakTransform => {
                self.resolve_break_transform(operation, value_id, output_type)
            }

            // Native, внутренние Blueprint-функции и внешние Pawn-функции
            // могут использоваться как источники Data Expression.
            IrOpcode::NativeCall { .. }
            | IrOpcode::FunctionCall { .. }
            | IrOpcode::ExternalFunctionCall { .. }
            | IrOpcode::GetPlayerName => {
                let prelude = self.emit_call_operation(&operation.id)?;

                let value = self.resolved_values.get(value_id).cloned().ok_or_else(|| {
                    self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_MISSING_CALL_OUTPUT",
                        format!(
                            "Вызов {} не создал значение выходного пина {}",
                            operation.title, value_id.pin_id
                        ),
                    )
                })?;

                Ok(PawnExpression {
                    value,
                    data_type: output_type,
                    prelude,
                })
            }

            _ => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_EXPRESSION",
                format!(
                    "Операция {:?} пока не может использоваться как Data Expression",
                    opcode
                ),
            )),
        }
    }

    /// Создаёт String через Pawn format() и динамические typed arguments.
    fn resolve_format_string(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != IrType::String {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_FORMAT_OUTPUT",
                "Format String должен возвращать String",
            ));
        }

        validate_format_string_operation(operation)?;

        let format_pin_id = operation.pins.iter().find(|pin| {
            pin.direction == IrPinDirection::Input && pin.name.eq_ignore_ascii_case("Format")
        }).map(|pin| pin.id.clone()).ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_MISSING_FORMAT_PIN",
                "Format String не содержит вход Format",
            )
        })?;

        let pattern = operation.data_inputs.iter()
            .find(|input| input.target_pin_id == format_pin_id)
            .and_then(|input| match &input.source {
                IrDataInputSource::Literal { value } => Some(value.clone()),
                _ => None
            })
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_NON_CONSTANT_FORMAT",
                    "Format String требует константный шаблон Format",
                )
            })?;

        let format_expression = self.resolve_named_input(operation, "Format")?;
        let mut prelude = format_expression.prelude;
        let segments = parse_format_pattern(&pattern).map_err(|message| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_FORMAT_STRING",
                message,
            )
        })?;

        let mut format_template = String::new();
        let mut format_arguments = Vec::<String>::new();
        let mut expression_cache = HashMap::<String, PawnExpression>::new();
        let mut boolean_cache = HashMap::<String, String>::new();

        for segment in segments {
            match segment {
                FormatSegment::Literal(text) => {
                    // Проценты пользовательского текста экранируются для Pawn format().
                    format_template.push_str(&text.replace('%', "%%"));
                }
                FormatSegment::Placeholder { key, specifier } => {
                    let pin_name = format_argument_pin_name(&key);
                    let cache_key = pin_name.to_ascii_lowercase();

                    if !expression_cache.contains_key(&cache_key) {
                        let expression = self.resolve_named_input(operation, &pin_name)?;
                        prelude.extend(expression.prelude.clone());
                        expression_cache.insert(cache_key.clone(), expression);
                    }

                    let expression = expression_cache.get(&cache_key).cloned().ok_or_else(|| {
                        self.operation_diagnostic(
                            operation,
                            "VISUAL_BACKEND_FORMAT_ARGUMENT_NOT_FOUND",
                            format!("Аргумент {} не удалось разрешить", pin_name),
                        )
                    })?;

                    match (expression.data_type, specifier.as_str()) {
                        (IrType::Integer, "hh:mm") => {
                            // Integer для hh:mm трактуется как секунды от начала суток.
                            format_template.push_str("%02d:%02d");
                            format_arguments.push(format!("(({} / 3600) % 24)", expression.value));
                            format_arguments.push(format!("(({} / 60) % 60)", expression.value));
                        }
                        (IrType::Integer, "x" | "hex") => {
                            format_template.push_str("%x");
                            format_arguments.push(expression.value);
                        }
                        (IrType::Integer, "b" | "bin") => {
                            format_template.push_str("%b");
                            format_arguments.push(expression.value);
                        }
                        (IrType::Integer, "c") => {
                            format_template.push_str("%c");
                            format_arguments.push(expression.value);
                        }
                        (IrType::Integer, "" | "d" | "i" | "n0") => {
                            format_template.push_str("%d");
                            format_arguments.push(expression.value);
                        }
                        (IrType::Float, specifier) => {
                            let pawn_specifier = format_float_specifier(specifier).ok_or_else(|| {
                                self.operation_diagnostic(
                                    operation,
                                    "VISUAL_BACKEND_UNSUPPORTED_FORMAT_SPECIFIER",
                                    format!("Float не поддерживает спецификатор '{}'", specifier),
                                )
                            })?;
                            format_template.push_str(&pawn_specifier);
                            format_arguments.push(expression.value);
                        }
                        (IrType::String, "" | "s") => {
                            format_template.push_str("%s");
                            format_arguments.push(expression.value);
                        }
                        (IrType::Boolean, "" | "bool") => {
                            let boolean_buffer = if let Some(buffer) = boolean_cache.get(&cache_key) {
                                buffer.clone()
                            } else {
                                let buffer = self.allocate_temp_name();
                                prelude.push(self.statement(operation, format!("new {}[6];", buffer)));
                                prelude.push(self.statement(
                                    operation,
                                    format!(
                                        "if ({}) format({}, sizeof({}), \"true\"); else format({}, sizeof({}), \"false\");",
                                        expression.value,
                                        buffer,
                                        buffer,
                                        buffer,
                                        buffer
                                    ),
                                ));
                                boolean_cache.insert(cache_key.clone(), buffer.clone());
                                buffer
                            };

                            format_template.push_str("%s");
                            format_arguments.push(boolean_buffer);
                        }
                        (IrType::Vector2 | IrType::Vector3 | IrType::Rotator | IrType::Transform, specifier) => {
                            // Составные значения в Pawn хранятся как Float-массивы.
                            // Раскрываем компоненты в обычные аргументы format(), сохраняя порядок ABI.
                            let component_count = match expression.data_type {
                                IrType::Vector2 => 2,
                                IrType::Vector3 | IrType::Rotator => 3,
                                IrType::Transform => 9,
                                _ => 0,
                            };
                            let pawn_specifier = format_float_specifier(specifier).ok_or_else(|| {
                                self.operation_diagnostic(
                                    operation,
                                    "VISUAL_BACKEND_UNSUPPORTED_FORMAT_SPECIFIER",
                                    format!("Составной тип не поддерживает спецификатор '{}'", specifier),
                                )
                            })?;
                            format_template.push('(');
                            for component in 0..component_count {
                                if component > 0 {
                                    format_template.push_str(", ");
                                }
                                format_template.push_str(&pawn_specifier);
                                format_arguments.push(format!("{}[{}]", expression.value, component));
                            }
                            format_template.push(')');
                        }
                        _ => {
                            return Err(self.operation_diagnostic(
                                operation,
                                "VISUAL_BACKEND_UNSUPPORTED_FORMAT_SPECIFIER",
                                format!(
                                    "Тип {:?} не поддерживает спецификатор '{}'",
                                    expression.data_type, specifier
                                ),
                            ));
                        }
                    }
                }
            }
        }

        let format_literal = format_pawn_literal(IrType::String, &format_template)
            .map_err(|diagnostic| {
                diagnostic.with_graph_context(
                    self.graph_id.clone(),
                    Some(operation.source_node_id.clone()),
                )
            })?;
        let result_name = self.allocate_temp_name();
        let declaration = self.temporary_declaration(operation, &result_name, IrType::String)?;
        prelude.push(self.statement(operation, declaration));

        let arguments = if format_arguments.is_empty() {
            String::new()
        } else {
            format!(", {}", format_arguments.join(", "))
        };

        prelude.push(self.statement(
            operation,
            format!(
                "format({}, sizeof({}), {}{});",
                result_name, result_name, format_literal, arguments
            ),
        ));

        Ok(PawnExpression {
            value: result_name,
            data_type: IrType::String,
            prelude,
        })
    }

    /// Объединяет два или более String через штатный Pawn format().
    fn resolve_append_string(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != IrType::String {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_APPEND_OUTPUT",
                "Append должен возвращать String",
            ));
        }

        validate_append_string_operation(operation)?;
        let (values, mut prelude) = self.resolve_all_inputs(operation)?;

        if values.len() < 2 || values.len() != operation.data_inputs.len() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_APPEND_INPUT_COUNT",
                "Append требует минимум два корректных входных значения",
            ));
        }

        let template = "%s".repeat(values.len());
        let template_literal = format_pawn_literal(IrType::String, &template)
            .map_err(|diagnostic| {
                diagnostic.with_graph_context(
                    self.graph_id.clone(),
                    Some(operation.source_node_id.clone()),
                )
            })?;
        let result_name = self.allocate_temp_name();
        let declaration = self.temporary_declaration(operation, &result_name, IrType::String)?;
        prelude.push(self.statement(operation, declaration));
        prelude.push(self.statement(
            operation,
            format!(
                "format({}, sizeof({}), {}, {});",
                result_name,
                result_name,
                template_literal,
                values.join(", ")
            ),
        ));

        Ok(PawnExpression {
            value: result_name,
            data_type: IrType::String,
            prelude,
        })
    }

    fn resolve_named_input(
        &mut self,
        operation: &IrOperation,
        pin_name: &str,
    ) -> Result<PawnExpression, Diagnostic> {
        let pin_id = operation
            .pins
            .iter()
            .find(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.name.eq_ignore_ascii_case(pin_name)
                    && pin.data_type != IrType::Execution
            })
            .map(|pin| pin.id.clone())
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_INPUT_PIN",
                    format!(
                        "Операция {} не содержит входной пин {}",
                        operation.source_node_id, pin_name
                    ),
                )
            })?;

        let input = operation
            .data_inputs
            .iter()
            .find(|input| input.target_pin_id == pin_id)
            .cloned()
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_DATA_INPUT",
                    format!("Для входного пина {} отсутствует Data Input", pin_name),
                )
            })?;

        let operand = self.operand_from_input(&input);

        self.resolve(&operand)
    }

    fn resolve_all_inputs(
        &mut self,
        operation: &IrOperation,
    ) -> Result<(Vec<String>, Vec<PawnExpressionStatement>), Diagnostic> {
        let inputs = operation.data_inputs.clone();

        let mut values = Vec::with_capacity(inputs.len());
        let mut prelude = Vec::new();

        for input in &inputs {
            let operand = self.operand_from_input(input);
            let expression = self.resolve(&operand)?;

            prelude.extend(expression.prelude);
            values.push(expression.value);
        }

        Ok((values, prelude))
    }

    /// Генерирует математическую или сравнительную операцию.
    ///
    /// Arithmetic:
    ///   A + B + C
    ///   A - B - C
    ///   A * B * C
    ///   A / B / C
    ///
    /// Comparison:
    ///   A < B < C
    ///   A == B == C
    ///
    /// NotEqual:
    ///   A != B && A != C && B != C
    ///
    /// Для NotEqual используется попарное сравнение,
    /// чтобы результат действительно означал уникальность значений.
    fn resolve_binary(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
        operator: &str,
        comparison: bool,
    ) -> Result<PawnExpression, Diagnostic> {
        let (values, prelude) = self.resolve_all_inputs(operation)?;

        if values.len() < 2 {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INSUFFICIENT_MATH_INPUTS",
                "Математическая операция должна иметь минимум два входа",
            ));
        }

        if operation.data_inputs.len() != values.len() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_MATH_INPUT_COUNT",
                "Количество значений не совпадает с количеством входов",
            ));
        }

        let first_type = operation.data_inputs[0].data_type;

        for input in &operation.data_inputs {
            if input.data_type != first_type {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_BINARY_TYPE_MISMATCH",
                    "Все входы математической операции должны иметь одинаковый тип",
                ));
            }
        }

        if comparison {
            if output_type != IrType::Boolean {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_COMPARISON_OUTPUT",
                    "Результат Compare должен иметь Boolean-тип",
                ));
            }

            let supported = matches!(first_type, IrType::Integer | IrType::Float)
                || (first_type == IrType::Boolean && matches!(operator, "==" | "!="));

            if !supported {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_UNSUPPORTED_COMPARISON_TYPE",
                    format!(
                        "Тип {:?} не поддерживается для этой операции сравнения",
                        first_type
                    ),
                ));
            }

            let mut comparisons = Vec::new();

            if operator == "!=" {
                // Каждый операнд сравниваем со всеми остальными.
                for left_index in 0..values.len() {
                    for right_index in (left_index + 1)..values.len() {
                        comparisons.push(format!(
                            "({} != {})",
                            values[left_index], values[right_index]
                        ));
                    }
                }
            } else {
                // Для равенства и порядка сравниваем соседние значения.
                for pair in values.windows(2) {
                    comparisons.push(format!("({} {} {})", pair[0], operator, pair[1]));
                }
            }

            if comparisons.is_empty() {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_EMPTY_COMPARISON",
                    "Не удалось сформировать сравнение",
                ));
            }

            return Ok(PawnExpression {
                value: format!("({})", comparisons.join(" && ")),
                data_type: output_type,
                prelude,
            });
        }

        if !matches!(first_type, IrType::Integer | IrType::Float) {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_ARITHMETIC_TYPE",
                format!("Тип {:?} не поддерживается для Arithmetic", first_type),
            ));
        }

        if output_type != first_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_ARITHMETIC_OUTPUT",
                "Тип результата Arithmetic не совпадает с типом входов",
            ));
        }

        let expression = values.join(&format!(" {} ", operator));

        Ok(PawnExpression {
            value: format!("({})", expression),
            data_type: output_type,
            prelude,
        })
    }

    /// Генерирует Boolean AND / OR / NOT.
    ///
    /// AND:
    ///   A && B && C
    ///
    /// OR:
    ///   A || B || C
    ///
    /// NOT:
    ///   !Value
    fn resolve_logic(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
        logic: LogicOperation,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != IrType::Boolean {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_LOGIC_OUTPUT",
                "Boolean Logic должен возвращать Boolean",
            ));
        }

        let (values, prelude) = self.resolve_all_inputs(operation)?;

        match logic {
            LogicOperation::Not => {
                if values.len() != 1 {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_INVALID_NOT_INPUTS",
                        "NOT должен иметь ровно один вход",
                    ));
                }

                if operation.data_inputs[0].data_type != IrType::Boolean {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_INVALID_NOT_TYPE",
                        "Вход NOT должен иметь Boolean-тип",
                    ));
                }

                Ok(PawnExpression {
                    value: format!("(!{})", values[0]),
                    data_type: IrType::Boolean,
                    prelude,
                })
            }

            LogicOperation::And | LogicOperation::Or => {
                if values.len() < 2 {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_INSUFFICIENT_LOGIC_INPUTS",
                        "AND / OR должны иметь минимум два входа",
                    ));
                }

                if operation
                    .data_inputs
                    .iter()
                    .any(|input| input.data_type != IrType::Boolean)
                {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_INVALID_LOGIC_INPUT_TYPE",
                        "Все входы AND / OR должны иметь Boolean-тип",
                    ));
                }

                let operator = match logic {
                    LogicOperation::And => " && ",
                    LogicOperation::Or => " || ",
                    LogicOperation::Not => {
                        return Err(self.operation_diagnostic(
                            operation,
                            "VISUAL_BACKEND_INVALID_LOGIC_OPERATION",
                            "NOT не поддерживает бинарный оператор AND / OR",
                        ));
                    }
                };

                Ok(PawnExpression {
                    value: format!("({})", values.join(operator)),
                    data_type: IrType::Boolean,
                    prelude,
                })
            }
        }
    }

    /// Генерирует числовое преобразование.
    ///
    /// Integer -> Float:
    ///   float(value)
    ///
    /// Float -> Integer:
    ///   floatround(value)
    fn resolve_cast(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
        expected_input_type: IrType,
        expected_output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != expected_output_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_CAST_OUTPUT",
                "Выходной тип конвертера не соответствует операции",
            ));
        }

        let input = self.resolve_named_input(operation, "Value")?;

        if input.data_type != expected_input_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_CAST_INPUT",
                "Входной тип конвертера не соответствует операции",
            ));
        }

        let expression = match (expected_input_type, expected_output_type) {
            (IrType::Integer, IrType::Float) => {
                format!("float({})", input.value)
            }

            (IrType::Float, IrType::Integer) => {
                format!("floatround({})", input.value)
            }

            _ => {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_UNSUPPORTED_CAST",
                    "Такое числовое преобразование не поддерживается",
                ));
            }
        };

        Ok(PawnExpression {
            value: expression,
            data_type: output_type,
            prelude: input.prelude,
        })
    }

    /// Генерирует MakeVector через временный Pawn array.
    ///
    /// Pawn array не является обычным scalar expression.
    /// Поэтому создаём временный массив и заполняем его компоненты.
    fn resolve_make_vector(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
        components: &[&str],
        expected_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != expected_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_VECTOR_OUTPUT",
                "Тип Vector Output не соответствует MakeVector Operation",
            ));
        }

        let mut values = Vec::with_capacity(components.len());
        let mut prelude = Vec::new();

        for component_name in components {
            let component = self.resolve_named_input(operation, component_name)?;

            if component.data_type != IrType::Float {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_VECTOR_COMPONENT",
                    format!("Компонент {} должен иметь Float-тип", component_name),
                ));
            }

            prelude.extend(component.prelude);
            values.push(component.value);
        }

        let temp_name = self.allocate_temp_name();

        let declaration = self.temporary_declaration(operation, &temp_name, output_type)?;

        prelude.push(self.statement(operation, declaration));

        for (index, value) in values.iter().enumerate() {
            prelude
                .push(self.statement(operation, format!("{}[{}] = {};", temp_name, index, value)));
        }

        Ok(PawnExpression {
            value: temp_name,
            data_type: output_type,
            prelude,
        })
    }

    /// Читает компонент Pawn-массива или агрегатного литерала.
    ///
    /// Значения в фигурных скобках читаются как literal, имя массива — через индекс.
    fn array_component_value(
        &self,
        operation: &IrOperation,
        value: &str,
        index: usize,
    ) -> Result<String, Diagnostic> {
        let value = value.trim();

        if let Some(inner) = value
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
        {
            let components = inner.split(',').map(str::trim).collect::<Vec<_>>();

            return components
                .get(index)
                .filter(|component| !component.is_empty())
                .map(|component| component.to_string())
                .ok_or_else(|| {
                    self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_INVALID_AGGREGATE_LITERAL",
                        format!("В агрегатном literal отсутствует компонент {}", index),
                    )
                });
        }

        if value.is_empty() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_AGGREGATE_VALUE",
                "Aggregate Expression вернул пустое значение",
            ));
        }

        Ok(format!("{}[{}]", value, index))
    }

    /// Собирает Transform как Pawn-массив из девяти Float-компонентов:
    /// Location[0..3], Rotation[3..6], Scale[6..9].
    fn resolve_make_transform(
        &mut self,
        operation: &IrOperation,
        output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        if output_type != IrType::Transform {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_TRANSFORM_OUTPUT",
                "Make Transform должен возвращать Transform",
            ));
        }

        let inputs = [
            ("Location", IrType::Vector3, 0usize),
            ("Rotation", IrType::Rotator, 3usize),
            ("Scale", IrType::Vector3, 6usize),
        ];

        let mut resolved = Vec::with_capacity(inputs.len());
        let mut prelude = Vec::new();

        for (name, expected_type, offset) in inputs {
            let expression = self.resolve_named_input(operation, name)?;

            if expression.data_type != expected_type {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_TRANSFORM_COMPONENT",
                    format!(
                        "Вход {} должен иметь тип {:?}, получен {:?}",
                        name, expected_type, expression.data_type
                    ),
                ));
            }

            prelude.extend(expression.prelude.clone());
            resolved.push((expression.value, offset));
        }

        let transform_name = self.allocate_temp_name();
        let declaration =
            self.temporary_declaration(operation, &transform_name, IrType::Transform)?;
        prelude.push(self.statement(operation, declaration));

        for (source, offset) in resolved {
            for component_index in 0..3 {
                let component =
                    self.array_component_value(operation, &source, component_index)?;
                prelude.push(self.statement(
                    operation,
                    format!(
                        "{}[{}] = {};",
                        transform_name,
                        offset + component_index,
                        component
                    ),
                ));
            }
        }

        Ok(PawnExpression {
            value: transform_name,
            data_type: IrType::Transform,
            prelude,
        })
    }

    /// Разбирает Transform обратно на три типизированных Pawn-массива.
    fn resolve_break_transform(
        &mut self,
        operation: &IrOperation,
        value_id: &IrValueId,
        output_type: IrType,
    ) -> Result<PawnExpression, Diagnostic> {
        let transform = self.resolve_named_input(operation, "Transform")?;

        if transform.data_type != IrType::Transform {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_TRANSFORM_INPUT",
                "Вход Transform должен иметь Transform-тип",
            ));
        }

        let output_pin = operation
            .pins
            .iter()
            .find(|pin| pin.id == value_id.pin_id && pin.direction == IrPinDirection::Output)
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_OUTPUT_PIN_NOT_FOUND",
                    "Не найден выходной пин Break Transform",
                )
            })?;

        let (expected_type, offset) = match output_pin.name.to_ascii_lowercase().as_str() {
            "location" => (IrType::Vector3, 0usize),
            "rotation" => (IrType::Rotator, 3usize),
            "scale" => (IrType::Vector3, 6usize),
            _ => {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_TRANSFORM_COMPONENT",
                    format!("Неизвестный компонент Transform: {}", output_pin.name),
                ));
            }
        };

        if output_type != expected_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_TRANSFORM_COMPONENT_TYPE",
                format!(
                    "Выход {} должен иметь тип {:?}",
                    output_pin.name, expected_type
                ),
            ));
        }

        let component_name = self.allocate_temp_name();
        let declaration = self.temporary_declaration(operation, &component_name, output_type)?;
        let mut prelude = transform.prelude;

        prelude.push(self.statement(operation, declaration));

        for component_index in 0..3 {
            let component = self.array_component_value(
                operation,
                &transform.value,
                offset + component_index,
            )?;

            prelude.push(self.statement(
                operation,
                format!(
                    "{}[{}] = {};",
                    component_name, component_index, component
                ),
            ));
        }

        Ok(PawnExpression {
            value: component_name,
            data_type: output_type,
            prelude,
        })
    }

    /// Генерирует BreakVector / BreakRotator через индексирование Pawn array.
    fn resolve_break_vector(
        &mut self,
        operation: &IrOperation,
        value_id: &IrValueId,
        output_type: IrType,
        expected_vector_type: IrType,
        input_name: &str,
    ) -> Result<PawnExpression, Diagnostic> {
        let vector = self.resolve_named_input(operation, input_name)?;

        if vector.data_type != expected_vector_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_VECTOR_INPUT",
                format!(
                    "Вход {} должен иметь тип {:?}",
                    input_name, expected_vector_type
                ),
            ));
        }

        if output_type != IrType::Float {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_VECTOR_COMPONENT_TYPE",
                "Компонент BreakVector должен иметь Float-тип",
            ));
        }

        let output_pin = operation
            .pins
            .iter()
            .find(|pin| pin.id == value_id.pin_id && pin.direction == IrPinDirection::Output)
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_OUTPUT_PIN_NOT_FOUND",
                    "Не найден выходной пин BreakVector",
                )
            })?;

        let index = match (
            expected_vector_type,
            output_pin.name.to_ascii_lowercase().as_str(),
        ) {
            (IrType::Vector3 | IrType::Vector2, "x") => 0,
            (IrType::Vector3 | IrType::Vector2, "y") => 1,
            (IrType::Vector3, "z") => 2,
            (IrType::Rotator, "pitch") => 0,
            (IrType::Rotator, "yaw") => 1,
            (IrType::Rotator, "roll") => 2,

            _ => {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_VECTOR_COMPONENT",
                    format!("Неизвестный компонент вектора {}", output_pin.name),
                ));
            }
        };

        Ok(PawnExpression {
            value: format!("{}[{}]", vector.value, index),
            data_type: output_type,
            prelude: vector.prelude,
        })
    }

    /// Создаёт уникальное имя временной переменной.
    pub(super) fn allocate_temp_name(&mut self) -> String {
        loop {
            let name = format!("_visual_tmp_{}", self.next_temp);

            self.next_temp += 1;

            if self.reserved_names.insert(name.to_ascii_lowercase()) {
                return name;
            }
        }
    }

    fn temporary_declaration(
        &self,
        operation: &IrOperation,
        name: &str,
        data_type: IrType,
    ) -> Result<String, Diagnostic> {
        let pawn_type = PawnType::from_ir(data_type).ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_TEMP_TYPE",
                "Нельзя создать временную переменную Execution-типа",
            )
        })?;

        Ok(match pawn_type {
            PawnType::Cell => format!("new {};", name),
            PawnType::Boolean => format!("new bool:{};", name),
            PawnType::Float => format!("new Float:{};", name),
            PawnType::String => {
                format!("new {}[{}];", name, PAWN_STRING_CAPACITY)
            }
            PawnType::Vector3 => {
                format!("new Float:{}[3];", name)
            }
            PawnType::Vector2 => {
                format!("new Float:{}[2];", name)
            }
            PawnType::Rotator => {
                format!("new Float:{}[3];", name)
            }
            PawnType::Transform => {
                format!("new Float:{}[9];", name)
            }
        })
    }

    fn statement(
        &self,
        operation: &IrOperation,
        code: impl Into<String>,
    ) -> PawnExpressionStatement {
        PawnExpressionStatement {
            code: code.into(),
            operation_id: operation.id.clone(),
        }
    }

    fn cache_output(&mut self, operation: &IrOperation, pin: &IrPin, value: &str) {
        self.resolved_values.insert(
            IrValueId {
                graph_id: self.graph_id.clone(),
                node_id: operation.source_node_id.clone(),
                pin_id: pin.id.clone(),
            },
            value.to_string(),
        );
    }

    /// Генерирует вызов, связанный с Execution Operation.
    ///
    /// Метод можно вызывать из будущего Control Flow Emitter,
    /// даже если у операции нет Data Outputs.
    ///
    /// Повторный вызов не дублирует уже сгенерированный Pawn Call.
    pub fn emit_call_operation(
        &mut self,
        operation_id: &OperationId,
    ) -> Result<Vec<PawnExpressionStatement>, Diagnostic> {
        if operation_id.graph_id != self.graph_id {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_CROSS_GRAPH_OPERATION",
                "Call Operation принадлежит другому Graph",
                Some(&operation_id.node_id),
            ));
        }

        let operation = self
            .operations
            .get(&operation_id.node_id)
            .cloned()
            .ok_or_else(|| {
                self.diagnostic(
                    "VISUAL_BACKEND_OPERATION_NOT_FOUND",
                    format!("Operation {} не найдена", operation_id.node_id),
                    Some(&operation_id.node_id),
                )
            })?;

        if operation.id != operation_id.clone() {
            return Err(self.operation_diagnostic(
                &operation,
                "VISUAL_BACKEND_INVALID_OPERATION_ID",
                "Operation ID не совпадает с исходным Graph",
            ));
        }

        if self.emitted_operations.contains(&operation.source_node_id) {
            return Ok(Vec::new());
        }

        if !self
            .emitting_operations
            .insert(operation.source_node_id.clone())
        {
            return Err(self.operation_diagnostic(
                &operation,
                "VISUAL_BACKEND_CALL_CYCLE",
                "Обнаружена циклическая зависимость между Pawn Calls",
            ));
        }

        let result = match &operation.opcode {
            // Встроенные Pawn native-функции.
            IrOpcode::NativeCall { symbol } => self.emit_native_call(&operation, symbol),

            // Функции, созданные внутри Blueprint-проекта.
            IrOpcode::FunctionCall {
                function_id,
                symbol,
            } => self.emit_function_call(&operation, function_id.as_deref(), symbol),

            // Обычные Pawn-функции, найденные в подключённых .inc.
            // Они не имеют Function ID внутри Blueprint-проекта.
            IrOpcode::ExternalFunctionCall { symbol } => {
                self.emit_external_function_call(&operation, symbol)
            }

            // Специальная встроенная функция получения имени игрока.
            IrOpcode::GetPlayerName => self.emit_get_player_name(&operation),

            _ => Err(self.operation_diagnostic(
                &operation,
                "VISUAL_BACKEND_NOT_A_CALL",
                "Операция не является NativeCall, FunctionCall или GetPlayerName",
            )),
        };

        self.emitting_operations.remove(&operation.source_node_id);

        if result.is_ok() {
            self.emitted_operations.insert(operation.source_node_id);
        }

        result
    }

    /// Генерирует Native Pawn Call.
    ///
    /// Все выходные Data Pins являются ref/out,
    /// кроме последнего Success/ReturnValue.
    fn emit_native_call(
        &mut self,
        operation: &IrOperation,
        symbol: &str,
    ) -> Result<Vec<PawnExpressionStatement>, Diagnostic> {
        validate_pawn_identifier(symbol).map_err(|diagnostic| {
            diagnostic.with_graph_context(
                self.graph_id.clone(),
                Some(operation.source_node_id.clone()),
            )
        })?;

        let output_pins = operation
            .pins
            .iter()
            .filter(|pin| {
                pin.direction == IrPinDirection::Output && pin.data_type != IrType::Execution
            })
            .cloned()
            .collect::<Vec<_>>();

        let result_indices = output_pins
            .iter()
            .enumerate()
            .filter(|(_, pin)| {
                pin.name.eq_ignore_ascii_case("ReturnValue")
                    || pin.name.eq_ignore_ascii_case("Success")
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();

        if result_indices.len() > 1 {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_MULTIPLE_NATIVE_RESULTS",
                "NativeCall содержит несколько ReturnValue/Success Pins",
            ));
        }

        let result_index = result_indices.first().copied();

        if result_index.is_some_and(|index| index + 1 != output_pins.len()) {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_NATIVE_RESULT_ORDER",
                "Success/ReturnValue должен быть последним Output Pin NativeCall",
            ));
        }

        let (input_values, mut prelude) = self.resolve_all_inputs(operation)?;

        let mut ref_out_arguments = Vec::new();

        for (index, pin) in output_pins.iter().enumerate() {
            if Some(index) == result_index {
                continue;
            }

            let temp_name = self.allocate_temp_name();

            let declaration = self.temporary_declaration(operation, &temp_name, pin.data_type)?;

            prelude.push(self.statement(operation, declaration));

            ref_out_arguments.push(temp_name.clone());

            self.cache_output(operation, pin, &temp_name);
        }

        let result_temp = if let Some(index) = result_index {
            let pin = &output_pins[index];

            let pawn_type = PawnType::from_ir(pin.data_type).ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_NATIVE_RESULT",
                    "NativeCall ReturnValue не может иметь Execution-тип",
                )
            })?;

            if pawn_type.is_array() {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_NATIVE_RESULT",
                    "Pawn Native ReturnValue не может быть массивом",
                ));
            }

            if self.is_output_value_used(operation, pin) {
                let temp_name = self.allocate_temp_name();

                let declaration =
                    self.temporary_declaration(operation, &temp_name, pin.data_type)?;

                prelude.push(self.statement(operation, declaration));
                self.cache_output(operation, pin, &temp_name);

                Some(temp_name)
            } else {
                // Возвращаемое значение не используется: вызов остаётся,
                // но лишняя local variable и присваивание не генерируются.
                None
            }
        } else {
            None
        };

        let mut arguments = input_values;
        arguments.extend(ref_out_arguments);

        let call = format!("{}({})", symbol, arguments.join(", "));

        if let Some(result_temp) = result_temp {
            prelude.push(self.statement(operation, format!("{} = {};", result_temp, call)));
        } else {
            prelude.push(self.statement(operation, format!("{};", call)));
        }

        Ok(prelude)
    }

    /// Генерирует вызов обычной внешней Pawn Function из .inc.
    ///
    /// ABI:
    /// - Input Pins — обычные аргументы;
    /// - Output Pins[0] — scalar ReturnValue;
    /// - Output Pins[1..] — ref/out параметры.
    ///
    /// Function ID проекта не используется.
    fn emit_external_function_call(
        &mut self,
        operation: &IrOperation,
        symbol: &str,
    ) -> Result<Vec<PawnExpressionStatement>, Diagnostic> {
        validate_pawn_identifier(symbol).map_err(|diagnostic| {
            diagnostic.with_graph_context(
                self.graph_id.clone(),
                Some(operation.source_node_id.clone()),
            )
        })?;

        let output_pins = operation
            .pins
            .iter()
            .filter(|pin| {
                pin.direction == IrPinDirection::Output && pin.data_type != IrType::Execution
            })
            .cloned()
            .collect::<Vec<_>>();

        let (input_values, mut prelude) = self.resolve_all_inputs(operation)?;

        // Выходы после первого являются ref/out аргументами.
        let mut ref_out_arguments = Vec::new();

        for pin in output_pins.iter().skip(1) {
            let temp_name = self.allocate_temp_name();

            let declaration = self.temporary_declaration(operation, &temp_name, pin.data_type)?;

            prelude.push(self.statement(operation, declaration));

            ref_out_arguments.push(temp_name.clone());

            self.cache_output(operation, pin, &temp_name);
        }

        // Первый Output Pin — обычный scalar ReturnValue.
        let result_temp = if let Some(return_pin) = output_pins.first() {
            let pawn_type = PawnType::from_ir(return_pin.data_type).ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_EXTERNAL_FUNCTION_RESULT",
                    "External Function ReturnValue не может иметь Execution-тип",
                )
            })?;

            if pawn_type.is_array() {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_EXTERNAL_FUNCTION_RESULT",
                    "Pawn Function не может возвращать массив",
                ));
            }

            if self.is_output_value_used(operation, return_pin) {
                let temp_name = self.allocate_temp_name();

                let declaration =
                    self.temporary_declaration(operation, &temp_name, return_pin.data_type)?;

                prelude.push(self.statement(operation, declaration));
                self.cache_output(operation, return_pin, &temp_name);

                Some(temp_name)
            } else {
                None
            }
        } else {
            None
        };

        let mut arguments = input_values;

        arguments.extend(ref_out_arguments);

        let call = format!("{}({})", symbol, arguments.join(", "));

        if let Some(result_temp) = result_temp {
            prelude.push(self.statement(operation, format!("{} = {};", result_temp, call)));
        } else {
            prelude.push(self.statement(operation, format!("{};", call)));
        }

        Ok(prelude)
    }

    /// Генерирует пользовательский Function Call.
    ///
    /// outputs[0] — scalar return.
    /// outputs[1..] — ref/out.
    fn emit_function_call(
        &mut self,
        operation: &IrOperation,
        function_id: Option<&str>,
        symbol: &str,
    ) -> Result<Vec<PawnExpressionStatement>, Diagnostic> {
        validate_pawn_identifier(symbol).map_err(|diagnostic| {
            diagnostic.with_graph_context(
                self.graph_id.clone(),
                Some(operation.source_node_id.clone()),
            )
        })?;

        let function_id = function_id
            .or(operation.function_id.as_deref())
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_FUNCTION_ID",
                    "FunctionCall не содержит Function ID",
                )
            })?;

        let function = self.functions.get(function_id).cloned().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FUNCTION_NOT_FOUND",
                format!("Функция {} не найдена", function_id),
            )
        })?;

        if function.name != symbol {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FUNCTION_SYMBOL_MISMATCH",
                "Имя FunctionCall не совпадает с Function Definition",
            ));
        }

        let output_pins = operation
            .pins
            .iter()
            .filter(|pin| {
                pin.direction == IrPinDirection::Output && pin.data_type != IrType::Execution
            })
            .cloned()
            .collect::<Vec<_>>();

        if output_pins.len() != function.outputs.len() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FUNCTION_OUTPUT_MISMATCH",
                "Количество Output Pins не совпадает с Function Signature",
            ));
        }

        let (input_values, mut prelude) = self.resolve_all_inputs(operation)?;

        if input_values.len() != function.inputs.len() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FUNCTION_INPUT_MISMATCH",
                "Количество входных аргументов не совпадает с Function Signature",
            ));
        }

        let mut ref_out_arguments = Vec::new();

        for pin in output_pins.iter().skip(1) {
            let temp_name = self.allocate_temp_name();

            let declaration = self.temporary_declaration(operation, &temp_name, pin.data_type)?;

            prelude.push(self.statement(operation, declaration));

            ref_out_arguments.push(temp_name.clone());

            self.cache_output(operation, pin, &temp_name);
        }

        let result_temp = if let Some(return_pin) = output_pins.first() {
            let pawn_type = PawnType::from_ir(return_pin.data_type).ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_FUNCTION_RESULT",
                    "Function Return не может иметь Execution-тип",
                )
            })?;

            if pawn_type.is_array() {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_FUNCTION_RESULT",
                    "Pawn Function Return не может быть массивом",
                ));
            }

            if self.is_output_value_used(operation, return_pin) {
                let temp_name = self.allocate_temp_name();

                let declaration =
                    self.temporary_declaration(operation, &temp_name, return_pin.data_type)?;

                prelude.push(self.statement(operation, declaration));
                self.cache_output(operation, return_pin, &temp_name);

                Some(temp_name)
            } else {
                None
            }
        } else {
            None
        };

        let mut arguments = input_values;
        arguments.extend(ref_out_arguments);

        let call = format!("{}({})", symbol, arguments.join(", "));

        if let Some(result_temp) = result_temp {
            prelude.push(self.statement(operation, format!("{} = {};", result_temp, call)));
        } else {
            prelude.push(self.statement(operation, format!("{};", call)));
        }

        Ok(prelude)
    }

    /// Специальная реализация GetPlayerName.
    fn emit_get_player_name(
        &mut self,
        operation: &IrOperation,
    ) -> Result<Vec<PawnExpressionStatement>, Diagnostic> {
        let player_id = self.resolve_named_input(operation, "playerid")?;

        let output_pins = operation
            .pins
            .iter()
            .filter(|pin| {
                pin.direction == IrPinDirection::Output && pin.data_type != IrType::Execution
            })
            .cloned()
            .collect::<Vec<_>>();

        if output_pins.len() != 1 || output_pins[0].data_type != IrType::String {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_GET_PLAYER_NAME",
                "GetPlayerName ожидает один String Output",
            ));
        }

        let temp_name = self.allocate_temp_name();

        let mut prelude = player_id.prelude;

        prelude.push(self.statement(operation, format!("new {}[MAX_PLAYER_NAME];", temp_name)));

        prelude.push(self.statement(
            operation,
            format!(
                "GetPlayerName({}, {}, sizeof {});",
                player_id.value, temp_name, temp_name
            ),
        ));

        self.cache_output(operation, &output_pins[0], &temp_name);

        Ok(prelude)
    }
}

impl ArithmeticOperation {
    fn operator(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
        }
    }
}

impl ComparisonOperation {
    fn operator(self) -> &'static str {
        match self {
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Less => "<",
            Self::LessOrEqual => "<=",
            Self::Greater => ">",
            Self::GreaterOrEqual => ">=",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{format_placeholder_type_is_supported, parse_format_pattern, FormatSegment, PawnExpressionEmitter};

    use crate::visual::compiler::backend::PawnSourceGenerator;

    use crate::visual::compiler::ir::{
        IrExpressionKind, IrExpressionOperand, IrOpcode, IrPinDirection, IrType, IrValueId,
    };

    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn resolves_function_entry_parameter() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "function:fn_calculate_score")
            .expect("Function Graph должен существовать");

        let value_id = graph
            .expressions
            .expressions
            .iter()
            .find(|expression| {
                matches!(
                    &expression.kind,
                    IrExpressionKind::EntryParameter {
                        parameter_name,
                        ..
                    } if parameter_name == "base"
                )
            })
            .expect("Entry Parameter base должен существовать")
            .id
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "function:fn_calculate_score")
            .expect("Expression Emitter должен создаться");

        let result = emitter
            .resolve(&IrExpressionOperand::Value(value_id))
            .expect("Entry Parameter должен разрешаться");

        assert_eq!(result.value, "base");
        assert!(result.prelude.is_empty());
    }

    #[test]
    fn resolves_global_variable_read() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let value_id = graph
            .expressions
            .expressions
            .iter()
            .find(|expression| {
                expression.id.node_id == "score_get"
                    && matches!(&expression.kind, IrExpressionKind::VariableRead { .. })
            })
            .expect("VariableRead score должен существовать")
            .id
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let result = emitter
            .resolve(&IrExpressionOperand::Value(value_id))
            .expect("Global Variable должен разрешаться");

        assert_eq!(result.value, "score");
        assert!(result.prelude.is_empty());
    }

    #[test]
    fn emits_native_call_and_caches_its_outputs() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let value_id = graph
            .expressions
            .expressions
            .iter()
            .find(|expression| {
                expression.id.node_id == "native_set_score"
                    && matches!(
                        &expression.kind,
                        IrExpressionKind::Operation {
                            opcode: IrOpcode::NativeCall { .. },
                            ..
                        }
                    )
            })
            .expect("NativeCall должен иметь Data Output")
            .id
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let result = emitter
            .resolve(&IrExpressionOperand::Value(value_id.clone()))
            .expect("NativeCall должен генерироваться");

        let generated_code = result
            .prelude
            .iter()
            .map(|statement| statement.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            generated_code.contains("SetPlayerScore(0, score);"),
            "NativeCall должен использовать аргументы из Expression IR: {generated_code}"
        );

        assert!(
            result.value.starts_with("_visual_tmp_"),
            "ReturnValue должен сохраняться во временную переменную"
        );

        assert!(
            result
                .prelude
                .iter()
                .all(|statement| { statement.operation_id.node_id == "native_set_score" }),
            "Каждая инструкция NativeCall должна иметь Source Operation ID"
        );

        let cached = emitter
            .resolve(&IrExpressionOperand::Value(value_id))
            .expect("Повторное разрешение должно использовать cache");

        assert_eq!(cached.value, result.value);
        assert!(
            cached.prelude.is_empty(),
            "NativeCall не должен генерироваться повторно"
        );
    }

    #[test]
    fn omits_unused_native_scalar_return_temporary() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let operation = graph
            .operations
            .iter()
            .find(|operation| operation.source_node_id == "native_set_score")
            .expect("SetPlayerScore должен существовать");

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let statements = emitter
            .emit_call_operation(&operation.id)
            .expect("NativeCall должен генерироваться");

        let generated_code = statements
            .iter()
            .map(|statement| statement.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(generated_code.contains("SetPlayerScore(0, score);"));
        assert!(
            !generated_code.contains("_visual_tmp_"),
            "Неиспользуемый ReturnValue не должен создавать local temporary: {generated_code}"
        );
        assert!(
            statements.iter().all(|statement| {
                statement.operation_id.node_id == "native_set_score"
            }),
            "Оставшийся вызов должен сохранить SourceMap ownership"
        );
    }

    #[test]
    fn emits_function_call_with_ref_out_arguments() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let value_id = graph
            .expressions
            .expressions
            .iter()
            .find(|expression| {
                expression.id.node_id == "user_call_calculate"
                    && matches!(
                        &expression.kind,
                        IrExpressionKind::Operation {
                            opcode: IrOpcode::FunctionCall { .. },
                            ..
                        }
                    )
            })
            .expect("FunctionCall должен иметь Data Output")
            .id
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let result = emitter
            .resolve(&IrExpressionOperand::Value(value_id))
            .expect("FunctionCall должен генерироваться");

        let generated_code = result
            .prelude
            .iter()
            .map(|statement| statement.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            generated_code.contains("CalculateScore(7, _visual_tmp_"),
            "FunctionCall должен передавать ref/out временную переменную: {generated_code}"
        );

        assert!(
            result.value.starts_with("_visual_tmp_"),
            "Scalar Return должен сохраняться во временную переменную"
        );

        assert!(
            result
                .prelude
                .iter()
                .all(|statement| { statement.operation_id.node_id == "user_call_calculate" }),
            "Инструкции FunctionCall должны иметь Source Operation ID"
        );
    }

    #[test]
    fn materializes_vector_expression_before_native_call() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
            .extend([
                serde_json::json!({
                    "id": "event_vector_init",
                    "kind": "event_init",
                    "title": "OnGameModeInit",
                    "x": 0,
                    "y": 0,
                    "pins": [
                        {
                            "id": "event_vector_then",
                            "name": "Then",
                            "type": "exec",
                            "direction": "output"
                        }
                    ],
                    "pinValues": {}
                }),
                serde_json::json!({
                    "id": "make_vector_parity",
                    "kind": "make_vector",
                    "title": "Make Vector",
                    "x": 200,
                    "y": 0,
                    "pins": [
                        {
                            "id": "vector_x",
                            "name": "X",
                            "type": "float",
                            "direction": "input"
                        },
                        {
                            "id": "vector_y",
                            "name": "Y",
                            "type": "float",
                            "direction": "input"
                        },
                        {
                            "id": "vector_z",
                            "name": "Z",
                            "type": "float",
                            "direction": "input"
                        },
                        {
                            "id": "vector_out",
                            "name": "Vector",
                            "type": "vector",
                            "direction": "output"
                        }
                    ],
                    "pinValues": {
                        "vector_x": "1",
                        "vector_y": "2",
                        "vector_z": "3"
                    }
                }),
                serde_json::json!({
                    "id": "native_vector_consumer",
                    "kind": "call",
                    "title": "ConsumeVector",
                    "subtitle": "native",
                    "x": 500,
                    "y": 0,
                    "pins": [
                        {
                            "id": "native_vector_in",
                            "name": "In",
                            "type": "exec",
                            "direction": "input"
                        },
                        {
                            "id": "native_vector_value",
                            "name": "value",
                            "type": "vector",
                            "direction": "input"
                        },
                        {
                            "id": "native_vector_then",
                            "name": "Then",
                            "type": "exec",
                            "direction": "output"
                        }
                    ],
                    "pinValues": {}
                }),
            ]);

        project["eventGraph"]["connections"]
            .as_array_mut()
            .expect("Event Graph должен содержать connections")
            .extend([
                serde_json::json!({
                    "id": "vector_event_to_native",
                    "fromNode": "event_vector_init",
                    "fromPin": "event_vector_then",
                    "toNode": "native_vector_consumer",
                    "toPin": "native_vector_in"
                }),
                serde_json::json!({
                    "id": "vector_data_to_native",
                    "fromNode": "make_vector_parity",
                    "fromPin": "vector_out",
                    "toNode": "native_vector_consumer",
                    "toPin": "native_vector_value"
                }),
            ]);

        let json = serde_json::to_string(&project)
            .expect("Тестовый Visual Project должен сериализоваться");

        let lowered =
            lower_visual_project_json(&json).expect("Vector Call Project должен lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let operation = graph
            .operations
            .iter()
            .find(|operation| operation.source_node_id == "native_vector_consumer")
            .expect("Native Vector Call должен существовать")
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let statements = emitter
            .emit_call_operation(&operation.id)
            .expect("Native Vector Call должен генерироваться");

        let generated = statements
            .iter()
            .map(|statement| statement.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            generated.contains("new Float:_visual_tmp_0[3];"),
            "MakeVector должен создавать Pawn array: {generated}"
        );

        assert!(
            generated.contains("_visual_tmp_0[0] = 1.0;"),
            "Первый компонент должен записываться во временный массив"
        );

        assert!(
            generated.contains("_visual_tmp_0[1] = 2.0;"),
            "Второй компонент должен записываться во временный массив"
        );

        assert!(
            generated.contains("_visual_tmp_0[2] = 3.0;"),
            "Третий компонент должен записываться во временный массив"
        );

        assert!(
            generated.contains("ConsumeVector(_visual_tmp_0);"),
            "Native Call должен принимать массив, а не анонимный Vector literal"
        );
    }

    #[test]
    fn emits_array_ref_out_for_user_function_call() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        project["functions"][0]["outputs"][1]["type"] =
            serde_json::Value::String("vector".to_string());

        for node in project["functions"][0]["nodes"]
            .as_array_mut()
            .expect("Function должен содержать nodes")
        {
            if node["kind"] != "return" {
                continue;
            }

            let bonus_pin = node["pins"]
                .as_array()
                .expect("Return должен содержать pins")
                .iter()
                .find(|pin| pin["name"] == "bonus")
                .expect("Return должен содержать bonus");

            let pin_id = bonus_pin["id"]
                .as_str()
                .expect("Bonus Pin должен иметь ID")
                .to_string();

            let values = if node["id"] == "function_return_true" {
                "1, 2, 3"
            } else {
                "4, 5, 6"
            };

            for pin in node["pins"]
                .as_array_mut()
                .expect("Return должен содержать pins")
            {
                if pin["name"] == "bonus" {
                    pin["type"] = serde_json::Value::String("vector".to_string());
                }
            }

            node["pinValues"][pin_id.as_str()] = serde_json::Value::String(values.to_string());
        }

        for node in project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
        {
            if node["functionId"] != "fn_calculate_score" {
                continue;
            }

            for pin in node["pins"]
                .as_array_mut()
                .expect("FunctionCall должен содержать pins")
            {
                if pin["name"] == "bonus" && pin["direction"] == "output" {
                    pin["type"] = serde_json::Value::String("vector".to_string());
                }
            }
        }

        let json = serde_json::to_string(&project)
            .expect("Тестовый Visual Project должен сериализоваться");

        let lowered = lower_visual_project_json(&json)
            .expect("Array FunctionCall Project должен lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");

        let operation = graph
            .operations
            .iter()
            .find(|operation| operation.source_node_id == "user_call_calculate")
            .expect("User Function Call должен существовать")
            .clone();

        let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
            .expect("Expression Emitter должен создаться");

        let statements = emitter
            .emit_call_operation(&operation.id)
            .expect("Array ref/out FunctionCall должен генерироваться");

        let generated = statements
            .iter()
            .map(|statement| statement.code.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            generated.contains("new Float:_visual_tmp_0[3];"),
            "Array ref/out должен создавать Pawn array buffer: {generated}"
        );

        assert!(
            generated.contains("CalculateScore(7, _visual_tmp_0);"),
            "User Function Call должен передавать массив как ref/out"
        );
    }

    #[test]
    fn format_string_parser_handles_named_indexed_escaped_and_specified_arguments() {
        let segments = parse_format_pattern(
            "Player {{name}}: {PlayerName}, score {0:N0}, time {1:hh:mm}"
        )
        .expect("Format String должен разбираться");

        // Проверяем {} и смешанный формат с явными позиционными индексами.
        let positional = parse_format_pattern("{}, {}, {2}, {}")
            .expect("Пустые позиционные плейсхолдеры должны разбираться");
        let positional_keys = positional
            .iter()
            .filter_map(|segment| match segment {
                FormatSegment::Placeholder { key, .. } => Some(key.as_str()),
                FormatSegment::Literal(_) => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(positional_keys, vec!["0", "1", "2", "3"]);

        assert!(segments.contains(&FormatSegment::Literal("Player {name}: ".to_string())));
        assert!(segments.contains(&FormatSegment::Placeholder {
            key: "PlayerName".to_string(),
            specifier: String::new()
        }));
        assert!(segments.contains(&FormatSegment::Placeholder {
            key: "0".to_string(),
            specifier: "n0".to_string()
        }));
        assert!(segments.contains(&FormatSegment::Placeholder {
            key: "1".to_string(),
            specifier: "hh:mm".to_string()
        }));
    }

    #[test]
    fn format_string_rejects_malformed_placeholders_and_unescaped_closing_braces() {
        assert!(parse_format_pattern("Health {PlayerName").is_err());
        assert!(parse_format_pattern("Health }").is_err());
        assert!(parse_format_pattern("Value {bad-key}").is_err());
    }

    #[test]
    fn format_string_supports_pawn_scalar_and_composite_types() {
        // Проверяем спецификаторы, которые реально транслируются в Pawn format().
        for specifier in ["", "d", "i", "n0", "x", "hex", "b", "bin", "c", "hh:mm"] {
            assert!(format_placeholder_type_is_supported(IrType::Integer, specifier));
        }
        for specifier in ["", "f", "n0", "n1", "n2", "n3", "n4", "n5", "n6"] {
            assert!(format_placeholder_type_is_supported(IrType::Float, specifier));
            assert!(format_placeholder_type_is_supported(IrType::Vector2, specifier));
            assert!(format_placeholder_type_is_supported(IrType::Vector3, specifier));
            assert!(format_placeholder_type_is_supported(IrType::Rotator, specifier));
            assert!(format_placeholder_type_is_supported(IrType::Transform, specifier));
        }
        assert!(format_placeholder_type_is_supported(IrType::Boolean, ""));
        assert!(format_placeholder_type_is_supported(IrType::Boolean, "bool"));
        assert!(format_placeholder_type_is_supported(IrType::String, ""));
        assert!(format_placeholder_type_is_supported(IrType::String, "s"));

        assert!(!format_placeholder_type_is_supported(IrType::Integer, "n2"));
        assert!(!format_placeholder_type_is_supported(IrType::Float, "hh:mm"));
        assert!(!format_placeholder_type_is_supported(IrType::String, "hex"));
        assert!(!format_placeholder_type_is_supported(IrType::Execution, ""));
    }


    #[test]
    fn pawn_codegen_emits_format_string_and_append_nodes() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
            .extend([
                serde_json::json!({
                    "id": "format_string_test",
                    "kind": "format_string",
                    "title": "Format String",
                    "x": 1800,
                    "y": 120,
                    "pins": [
                        {"id":"format_test_pattern","name":"Format","type":"string","direction":"input"},
                        {"id":"format_test_score","name":"Arg0","type":"wildcard","direction":"input","dynamic":true},
                        {"id":"format_test_result","name":"Result","type":"string","direction":"output"}
                    ],
                    "pinValues": {"format_test_pattern":"Score: {0:N0}"}
                }),
                serde_json::json!({
                    "id": "append_string_test",
                    "kind": "append_string",
                    "title": "Append",
                    "x": 1800,
                    "y": 280,
                    "pins": [
                        {"id":"append_test_a","name":"A","type":"string","direction":"input"},
                        {"id":"append_test_b","name":"B","type":"string","direction":"input"},
                        {"id":"append_test_result","name":"Result","type":"string","direction":"output"}
                    ],
                    "pinValues": {
                        "append_test_a":"Appended: ",
                        "append_test_b":"ready"
                    }
                })
            ]);

        project["eventGraph"]["connections"]
            .as_array_mut()
            .expect("Event Graph должен содержать connections")
            .extend([
                serde_json::json!({
                    "id":"score_to_format_test",
                    "fromNode":"score_get",
                    "fromPin":"get_score_value",
                    "toNode":"format_string_test",
                    "toPin":"format_test_score"
                }),
                serde_json::json!({
                    "id":"format_to_print_test",
                    "fromNode":"format_string_test",
                    "fromPin":"format_test_result",
                    "toNode":"print_1",
                    "toPin":"print_1_text"
                }),
                serde_json::json!({
                    "id":"append_to_print_test",
                    "fromNode":"append_string_test",
                    "fromPin":"append_test_result",
                    "toNode":"print_2",
                    "toPin":"print_2_text"
                })
            ]);

        let json = serde_json::to_string(&project)
            .expect("Тестовый Visual Project должен сериализоваться");
        let lowered = lower_visual_project_json(&json)
            .expect("Format String и Append должны проходить IR Lowering");
        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Rust Pawn Backend должен генерировать Format String и Append");

        assert!(generated.code.contains("Score: %d"));
        assert!(generated.code.contains("%s%s"));
    }


    #[test]
    fn pawn_emitter_builds_and_breaks_rotator_and_transform_arrays() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
            .extend([
                serde_json::json!({
                    "id": "geometry_location_test",
                    "kind": "make_vector",
                    "title": "Make Vector",
                    "x": 1900,
                    "y": 120,
                    "pins": [
                        {"id":"geometry_location_x","name":"X","type":"float","direction":"input"},
                        {"id":"geometry_location_y","name":"Y","type":"float","direction":"input"},
                        {"id":"geometry_location_z","name":"Z","type":"float","direction":"input"},
                        {"id":"geometry_location_out","name":"Vector","type":"vector","direction":"output"}
                    ],
                    "pinValues": {
                        "geometry_location_x":"10.0",
                        "geometry_location_y":"20.0",
                        "geometry_location_z":"30.0"
                    }
                }),
                serde_json::json!({
                    "id": "geometry_rotation_test",
                    "kind": "make_rotator",
                    "title": "Make Rotator",
                    "x": 1900,
                    "y": 300,
                    "pins": [
                        {"id":"geometry_rotation_pitch","name":"Pitch","type":"float","direction":"input"},
                        {"id":"geometry_rotation_yaw","name":"Yaw","type":"float","direction":"input"},
                        {"id":"geometry_rotation_roll","name":"Roll","type":"float","direction":"input"},
                        {"id":"geometry_rotation_out","name":"Rotation","type":"rotator","direction":"output"}
                    ],
                    "pinValues": {
                        "geometry_rotation_pitch":"1.0",
                        "geometry_rotation_yaw":"2.0",
                        "geometry_rotation_roll":"3.0"
                    }
                }),
                serde_json::json!({
                    "id": "geometry_scale_test",
                    "kind": "make_vector",
                    "title": "Make Vector",
                    "x": 1900,
                    "y": 480,
                    "pins": [
                        {"id":"geometry_scale_x","name":"X","type":"float","direction":"input"},
                        {"id":"geometry_scale_y","name":"Y","type":"float","direction":"input"},
                        {"id":"geometry_scale_z","name":"Z","type":"float","direction":"input"},
                        {"id":"geometry_scale_out","name":"Vector","type":"vector","direction":"output"}
                    ],
                    "pinValues": {
                        "geometry_scale_x":"1.0",
                        "geometry_scale_y":"1.0",
                        "geometry_scale_z":"1.0"
                    }
                }),
                serde_json::json!({
                    "id": "geometry_transform_test",
                    "kind": "make_transform",
                    "title": "Make Transform",
                    "x": 2180,
                    "y": 260,
                    "pins": [
                        {"id":"geometry_transform_location","name":"Location","type":"vector","direction":"input"},
                        {"id":"geometry_transform_rotation","name":"Rotation","type":"rotator","direction":"input"},
                        {"id":"geometry_transform_scale","name":"Scale","type":"vector","direction":"input"},
                        {"id":"geometry_transform_out","name":"Transform","type":"transform","direction":"output"}
                    ],
                    "pinValues": {}
                }),
                serde_json::json!({
                    "id": "geometry_break_transform_test",
                    "kind": "break_transform",
                    "title": "Break Transform",
                    "x": 2440,
                    "y": 260,
                    "pins": [
                        {"id":"geometry_break_transform_in","name":"Transform","type":"transform","direction":"input"},
                        {"id":"geometry_break_transform_location","name":"Location","type":"vector","direction":"output"},
                        {"id":"geometry_break_transform_rotation","name":"Rotation","type":"rotator","direction":"output"},
                        {"id":"geometry_break_transform_scale","name":"Scale","type":"vector","direction":"output"}
                    ],
                    "pinValues": {}
                }),
                serde_json::json!({
                    "id": "geometry_break_rotator_test",
                    "kind": "break_rotator",
                    "title": "Break Rotator",
                    "x": 2180,
                    "y": 500,
                    "pins": [
                        {"id":"geometry_break_rotator_in","name":"Rotation","type":"rotator","direction":"input"},
                        {"id":"geometry_break_rotator_pitch","name":"Pitch","type":"float","direction":"output"},
                        {"id":"geometry_break_rotator_yaw","name":"Yaw","type":"float","direction":"output"},
                        {"id":"geometry_break_rotator_roll","name":"Roll","type":"float","direction":"output"}
                    ],
                    "pinValues": {}
                })
            ]);

        project["eventGraph"]["connections"]
            .as_array_mut()
            .expect("Event Graph должен содержать connections")
            .extend([
                serde_json::json!({
                    "id":"geometry_location_to_transform",
                    "fromNode":"geometry_location_test",
                    "fromPin":"geometry_location_out",
                    "toNode":"geometry_transform_test",
                    "toPin":"geometry_transform_location"
                }),
                serde_json::json!({
                    "id":"geometry_rotation_to_transform",
                    "fromNode":"geometry_rotation_test",
                    "fromPin":"geometry_rotation_out",
                    "toNode":"geometry_transform_test",
                    "toPin":"geometry_transform_rotation"
                }),
                serde_json::json!({
                    "id":"geometry_scale_to_transform",
                    "fromNode":"geometry_scale_test",
                    "fromPin":"geometry_scale_out",
                    "toNode":"geometry_transform_test",
                    "toPin":"geometry_transform_scale"
                }),
                serde_json::json!({
                    "id":"geometry_transform_to_break",
                    "fromNode":"geometry_transform_test",
                    "fromPin":"geometry_transform_out",
                    "toNode":"geometry_break_transform_test",
                    "toPin":"geometry_break_transform_in"
                }),
                serde_json::json!({
                    "id":"geometry_rotation_to_break",
                    "fromNode":"geometry_rotation_test",
                    "fromPin":"geometry_rotation_out",
                    "toNode":"geometry_break_rotator_test",
                    "toPin":"geometry_break_rotator_in"
                })
            ]);

        let json = serde_json::to_string(&project)
            .expect("Geometry Visual Project должен сериализоваться");
        let lowered = lower_visual_project_json(&json)
            .expect("Rotator / Transform должны проходить IR Lowering");
        let graph = lowered.ir.graphs.iter()
            .find(|graph| graph.id == "eventGraph")
            .expect("Event Graph должен существовать");
        let break_transform = graph.operations.iter()
            .find(|operation| operation.source_node_id == "geometry_break_transform_test")
            .expect("Break Transform должен быть в IR")
            .clone();

        for (pin_name, expected_type) in [
            ("Location", IrType::Vector3),
            ("Rotation", IrType::Rotator),
            ("Scale", IrType::Vector3),
        ] {
            // Каждый выход тестируем независимым emitter, чтобы проверить полный prelude.
            let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
                .expect("Expression Emitter должен создаваться");
            let pin = break_transform.pins.iter()
                .find(|pin| pin.name == pin_name && pin.direction == IrPinDirection::Output)
                .expect("Break Transform должен содержать все три выхода");
            let expression = emitter.resolve_value(&IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "geometry_break_transform_test".to_string(),
                pin_id: pin.id.clone(),
            }).expect("Break Transform должен генерировать значение");

            assert_eq!(expression.data_type, expected_type);
            assert!(
                expression.prelude.iter().any(|statement| statement.code.contains("[8]")),
                "Make Transform должен заполнить девятый компонент: {:?}",
                expression.prelude
            );
        }

        let break_rotator = graph.operations.iter()
            .find(|operation| operation.source_node_id == "geometry_break_rotator_test")
            .expect("Break Rotator должен быть в IR")
            .clone();

        for (pin_name, expected_index) in [("Pitch", 0), ("Yaw", 1), ("Roll", 2)] {
            // Каждый выход тестируем независимым emitter, без зависимости от предыдущего цикла.
            let mut emitter = PawnExpressionEmitter::new(&lowered.ir, "eventGraph")
                .expect("Expression Emitter должен создаваться");

            let pin = break_rotator.pins.iter()
                .find(|pin| pin.name == pin_name && pin.direction == IrPinDirection::Output)
                .expect("Break Rotator должен содержать все три выхода");
            let expression = emitter.resolve_value(&IrValueId {
                graph_id: "eventGraph".to_string(),
                node_id: "geometry_break_rotator_test".to_string(),
                pin_id: pin.id.clone(),
            }).expect("Break Rotator должен генерировать значение");

            assert_eq!(expression.data_type, IrType::Float);
            assert!(expression.value.ends_with(&format!("[{expected_index}]")));
        }
    }

}
