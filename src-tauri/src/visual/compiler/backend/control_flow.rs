use std::collections::{HashMap, HashSet};

use super::super::ir::{
    IrBlockId, IrDataInput, IrDataInputSource, IrExpressionOperand, IrFunction, IrGraph,
    IrGraphKind, IrOpcode, IrOperation, IrPinDirection, IrStruct, IrTerminator, IrType, IrVariable, VisualIr,
};

use super::super::source_map::SourceMap;

use super::expressions::{PawnExpressionEmitter, PawnExpressionStatement};

use super::writer::PawnWriter;

use super::backend_diagnostic;
use super::arrays::PawnArrayLayout;

use crate::diagnostics::Diagnostic;

#[derive(Debug, Clone)]
enum ActiveLoopKind {
    Array,
    /// Индексный цикл хранит границу, чтобы Continue мог безопасно увеличить Index.
    ForIndex { index_name: String, last_name: String },
}

#[derive(Debug, Clone)]
struct ActiveLoopContext {
    node_id: String,
    break_flag: String,
    kind: ActiveLoopKind,
}

/// Генератор Pawn-инструкций из Control Flow Graph.
///
/// Один экземпляр обслуживает один Event Graph
/// или один Function Graph.
///
/// Все строки, созданные из Visual Operations,
/// записываются с Source Map.
pub struct PawnControlFlowEmitter {
    graph: IrGraph,
    operations: HashMap<String, IrOperation>,
    variables: HashMap<String, IrVariable>,
    structures: HashMap<String, IrStruct>,
    function: Option<IrFunction>,
    source_map: SourceMap,
    expressions: PawnExpressionEmitter,
    /// Контексты активных циклов: индекс, Break propagation и распознавание CFG back-edge.
    loop_stack: Vec<ActiveLoopContext>,
}

impl PawnControlFlowEmitter {
    /// Создаёт Control Flow Emitter для конкретного графа.
    pub fn new(ir: &VisualIr, graph_id: &str, source_map: &SourceMap) -> Result<Self, Diagnostic> {
        let graph = ir
            .graphs
            .iter()
            .find(|graph| graph.id == graph_id)
            .cloned()
            .ok_or_else(|| {
                backend_diagnostic(
                    "VISUAL_BACKEND_GRAPH_NOT_FOUND",
                    format!("Pawn Control Flow Emitter: Graph {} не найден", graph_id),
                )
            })?;

        let function = match &graph.kind {
            IrGraphKind::Event => None,

            IrGraphKind::Function { function_id } => Some(
                ir.functions
                    .iter()
                    .find(|function| function.id == *function_id)
                    .cloned()
                    .ok_or_else(|| {
                        backend_diagnostic(
                            "VISUAL_BACKEND_FUNCTION_NOT_FOUND",
                            format!("Для Graph {} не найдена Function {}", graph_id, function_id),
                        )
                    })?,
            ),
        };

        let operations = graph
            .operations
            .iter()
            .cloned()
            .map(|operation| (operation.source_node_id.clone(), operation))
            .collect::<HashMap<_, _>>();

        let mut variables = ir
            .globals
            .iter()
            .cloned()
            .map(|variable| (variable.id.clone(), variable))
            .collect::<HashMap<_, _>>();

        if let Some(function) = &function {
            for variable in &function.local_variables {
                variables.insert(variable.id.clone(), variable.clone());
            }
        }

        let structures = ir.structs.iter().cloned().map(|structure| (structure.id.clone(), structure)).collect::<HashMap<_, _>>();
        let expressions = PawnExpressionEmitter::new(ir, graph_id)?;

        Ok(Self {
            graph,
            operations,
            variables,
            structures,
            function,
            source_map: source_map.clone(),
            expressions,
            loop_stack: Vec::new(),
        })
    }

    fn diagnostic(
        &self,
        code: &str,
        message: impl Into<String>,
        node_id: Option<&str>,
    ) -> Diagnostic {
        backend_diagnostic(code, message)
            .with_graph_context(self.graph.id.clone(), node_id.map(str::to_string))
    }

    fn operation_diagnostic(
        &self,
        operation: &IrOperation,
        code: &str,
        message: impl Into<String>,
    ) -> Diagnostic {
        self.diagnostic(code, message, Some(&operation.source_node_id))
    }

    /// Генерирует тело исполнения от конкретной Entry Operation.
    ///
    /// indent позволяет использовать Emitter внутри функции
    /// или Public Callback с нужным уровнем отступа.
    pub fn emit_entry(
        &mut self,
        entry_node_id: &str,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let entry_id = IrBlockId {
            graph_id: self.graph.id.clone(),
            node_id: entry_node_id.to_string(),
        };

        if !self.graph.control_flow.entry_blocks.contains(&entry_id) {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_ENTRY_NOT_FOUND",
                format!(
                    "Узел {} не является Entry Point графа {}",
                    entry_node_id, self.graph.id
                ),
                Some(entry_node_id),
            ));
        }

        let mut active_path = HashSet::new();

        self.emit_block(&entry_id, writer, indent, &mut active_path)
    }

    /// Преобразует Data Input в Expression Operand.
    fn operand_from_input(&self, input: &IrDataInput) -> IrExpressionOperand {
        match &input.source {
            IrDataInputSource::Connection {
                source_node_id,
                source_pin_id,
            } => IrExpressionOperand::Value(super::super::ir::IrValueId {
                graph_id: self.graph.id.clone(),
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

    /// Разрешает входной Pin по его ID.
    fn resolve_input_pin(
        &mut self,
        operation: &IrOperation,
        pin_id: &str,
    ) -> Result<super::expressions::PawnExpression, Diagnostic> {
        let input = operation
            .data_inputs
            .iter()
            .find(|input| input.target_pin_id == pin_id)
            .cloned()
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_DATA_INPUT",
                    format!("Для входного пина {} отсутствует Data Input", pin_id),
                )
            })?;

        let operand = self.operand_from_input(&input);

        self.expressions.resolve(&operand)
    }

    /// Разрешает входной Pin по имени.
    fn resolve_named_input(
        &mut self,
        operation: &IrOperation,
        pin_name: &str,
    ) -> Result<super::expressions::PawnExpression, Diagnostic> {
        let pin_id = operation
            .pins
            .iter()
            .find(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.data_type != IrType::Execution
                    && pin.name.eq_ignore_ascii_case(pin_name)
            })
            .map(|pin| pin.id.clone())
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_INPUT_PIN",
                    format!(
                        "Узел {} не содержит входной пин {}",
                        operation.source_node_id, pin_name
                    ),
                )
            })?;

        self.resolve_input_pin(operation, &pin_id)
    }

    /// Записывает одну строку с Source Map.
    fn write_operation_line(
        &self,
        writer: &mut PawnWriter,
        operation: &IrOperation,
        line: impl Into<String>,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let origin = self.source_map.get(&operation.id).ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_SOURCE_MAP_MISSING",
                "Для Pawn-инструкции отсутствует Source Map Entry",
            )
        })?;

        let line = line.into();

        writer.push_mapped_line(format!("{}{}", indent, line), &operation.id, origin);

        Ok(())
    }

    /// Записывает подготовительные инструкции Expression Emitter.
    fn write_expression_prelude(
        &self,
        writer: &mut PawnWriter,
        statements: &[PawnExpressionStatement],
        indent: &str,
    ) -> Result<(), Diagnostic> {
        for statement in statements {
            if statement.operation_id.graph_id != self.graph.id {
                return Err(self.diagnostic(
                    "VISUAL_BACKEND_CROSS_GRAPH_STATEMENT",
                    "Expression Statement принадлежит другому Graph",
                    Some(&statement.operation_id.node_id),
                ));
            }

            let operation = self
                .operations
                .get(&statement.operation_id.node_id)
                .ok_or_else(|| {
                    self.diagnostic(
                        "VISUAL_BACKEND_OPERATION_NOT_FOUND",
                        format!(
                            "Не найдена Operation {} для Expression Statement",
                            statement.operation_id.node_id
                        ),
                        Some(&statement.operation_id.node_id),
                    )
                })?
                .clone();

            if operation.id != statement.operation_id {
                return Err(self.operation_diagnostic(
                    &operation,
                    "VISUAL_BACKEND_INVALID_OPERATION_ID",
                    "Expression Statement содержит неправильный Operation ID",
                ));
            }

            self.write_operation_line(writer, &operation, &statement.code, indent)?;
        }

        Ok(())
    }

    fn write_expression_value(
        &self,
        writer: &mut PawnWriter,
        operation: &IrOperation,
        expression: &super::expressions::PawnExpression,
        indent: &str,
    ) -> Result<String, Diagnostic> {
        self.write_expression_prelude(writer, &expression.prelude, indent)?;

        if expression.data_type != IrType::Execution && expression.value.trim().is_empty() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_EMPTY_EXPRESSION",
                "Expression Emitter вернул пустое значение",
            ));
        }

        Ok(expression.value.clone())
    }

    /// Генерирует обычную Execution Operation.
    fn emit_operation(
        &mut self,
        operation: &IrOperation,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        match &operation.opcode {
            IrOpcode::Event { .. }
            | IrOpcode::Entry
            | IrOpcode::Branch
            | IrOpcode::Sequence
            | IrOpcode::ForLoop
            | IrOpcode::Return
            | IrOpcode::ArrayForEachWithBreak
            | IrOpcode::ArrayLength
            | IrOpcode::ArrayIsValidIndex
            | IrOpcode::ArrayContains
            | IrOpcode::ArrayGet
            | IrOpcode::ArrayRandomIndex
            | IrOpcode::ArrayFindIndex
            | IrOpcode::ArrayForEach
            | IrOpcode::LoopBreak
            | IrOpcode::LoopContinue => Ok(()),

            IrOpcode::Print => {
                let expression = self.resolve_named_input(operation, "Text")?;

                let value = self.write_expression_value(writer, operation, &expression, indent)?;

                self.write_operation_line(writer, operation, format!("print({});", value), indent)
            }

            IrOpcode::SendClientMessage => {
                let player_id = self.resolve_named_input(operation, "playerid")?;

                let player_id_value =
                    self.write_expression_value(writer, operation, &player_id, indent)?;

                let message = self.resolve_named_input(operation, "message")?;

                let message_value =
                    self.write_expression_value(writer, operation, &message, indent)?;

                self.write_operation_line(
                    writer,
                    operation,
                    format!(
                        "SendClientMessage({}, -1, {});",
                        player_id_value, message_value
                    ),
                    indent,
                )
            }

            IrOpcode::SetPlayerPosition => {
                let player_id = self.resolve_named_input(operation, "playerid")?;

                let player_id_value =
                    self.write_expression_value(writer, operation, &player_id, indent)?;

                let x = self.resolve_named_input(operation, "X")?;
                let x_value = self.write_expression_value(writer, operation, &x, indent)?;

                let y = self.resolve_named_input(operation, "Y")?;
                let y_value = self.write_expression_value(writer, operation, &y, indent)?;

                let z = self.resolve_named_input(operation, "Z")?;
                let z_value = self.write_expression_value(writer, operation, &z, indent)?;

                self.write_operation_line(
                    writer,
                    operation,
                    format!(
                        "SetPlayerPos({}, {}, {}, {});",
                        player_id_value, x_value, y_value, z_value
                    ),
                    indent,
                )
            }

            IrOpcode::SetVariable => self.emit_set_variable(operation, writer, indent),
            IrOpcode::Custom { kind } if kind == "struct_make" => self.emit_struct_make(operation, writer, indent),
            IrOpcode::Custom { kind } if kind == "struct_set" => self.emit_struct_set(operation, writer, indent),

            IrOpcode::ArrayAdd
            | IrOpcode::ArrayRemoveAt
            | IrOpcode::ArrayClear
            | IrOpcode::ArraySet
            | IrOpcode::ArrayAddUnique
            | IrOpcode::ArrayInsert
            | IrOpcode::ArraySwap
            | IrOpcode::ArrayReverse
            | IrOpcode::ArrayRemoveValue
            | IrOpcode::ArrayShuffle => self.emit_array_operation(operation, writer, indent),

            IrOpcode::NativeCall { .. }
            | IrOpcode::FunctionCall { .. }
            | IrOpcode::GetPlayerName => {
                let statements = self.expressions.emit_call_operation(&operation.id)?;

                self.write_expression_prelude(writer, &statements, indent)
            }

            IrOpcode::Delay => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_OPERATION",
                "Delay пока не поддерживается Pawn Control Flow Emitter",
            )),

            IrOpcode::Custom { kind } => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_OPERATION",
                format!("Узел типа {} пока не поддерживается в Execution Flow", kind),
            )),

            opcode => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_UNSUPPORTED_FLOW_OPERATION",
                format!("Операция {:?} не имеет Execution lowering", opcode),
            )),
        }
    }

    /// Создаёт уникальное имя временной переменной для Array-кода.
    fn allocate_array_temporary(
        &mut self,
        _operation: &IrOperation,
        _suffix: &str,
    ) -> String {
        self.expressions.allocate_temp_name()
    }

    /// Генерирует bounded Array mutation с сохранением SourceMap.
    fn emit_array_operation(
        &mut self,
        operation: &IrOperation,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_ARRAY_VARIABLE_MISSING",
                "Array Node не содержит Variable ID",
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

        let layout = PawnArrayLayout::new(variable.data_type, capacity)
            .map_err(|diagnostic| diagnostic.with_graph_context(
                self.graph.id.clone(),
                Some(operation.source_node_id.clone()),
            ))?;

        let generated = match &operation.opcode {
            IrOpcode::ArrayAdd => {
                let item = self.resolve_named_input(operation, "Item")?;
                if item.data_type != variable.data_type {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_ADD_VALUE_TYPE",
                        "Тип Item должен совпадать с типом элемента массива",
                    ));
                }
                let value = self.write_expression_value(writer, operation, &item, indent)?;
                match variable.data_type {
                    IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                        layout.emit_add_from_value(&variable.name, &value)?
                    }
                    _ => layout.emit_add_value(&variable.name, &value)?,
                }
            }
            IrOpcode::ArrayRemoveAt => {
                let index = self.resolve_named_input(operation, "Index")?;
                if index.data_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_REMOVE_INDEX_TYPE",
                        "Array Remove At Index должен иметь тип Integer",
                    ));
                }
                let value = self.write_expression_value(writer, operation, &index, indent)?;
                let temporary = self.allocate_array_temporary(operation, "shift");
                layout.emit_remove_at(&variable.name, &value, &temporary)?
            }
            IrOpcode::ArrayClear => layout.emit_clear(&variable.name)?,
            IrOpcode::ArraySet => {
                let index = self.resolve_named_input(operation, "Index")?;
                if index.data_type != IrType::Integer {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_SET_INDEX_TYPE",
                        "Array Set Index должен иметь тип Integer",
                    ));
                }
                let index_value = self.write_expression_value(writer, operation, &index, indent)?;
                let item = self.resolve_named_input(operation, "Value")?;
                if item.data_type != variable.data_type {
                    return Err(self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_ARRAY_SET_VALUE_TYPE",
                        "Тип Value должен совпадать с типом элемента массива",
                    ));
                }
                let item_value = self.write_expression_value(writer, operation, &item, indent)?;
                match variable.data_type {
                    IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                        layout.emit_set_from_value(&variable.name, &index_value, &item_value)?
                    }
                    _ => layout.emit_set_value(&variable.name, &index_value, &item_value)?,
                }
            }
            IrOpcode::ArrayAddUnique => {
                let item = self.resolve_named_input(operation, "Item")?;
                if item.data_type != variable.data_type {
                    return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_UNIQUE_VALUE_TYPE", "Тип Item должен совпадать с типом элемента массива"));
                }
                let item_value = self.write_expression_value(writer, operation, &item, indent)?;
                let index = self.allocate_array_temporary(operation, "unique_index");
                let found = self.allocate_array_temporary(operation, "unique_found");
                layout.emit_add_unique_value(&variable.name, &item_value, &index, &found)?
            }
            IrOpcode::ArrayInsert => {
                let index = self.resolve_named_input(operation, "Index")?;
                if index.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_INSERT_INDEX_TYPE", "Array Insert Index должен иметь тип Integer")); }
                let index_value = self.write_expression_value(writer, operation, &index, indent)?;
                let item = self.resolve_named_input(operation, "Item")?;
                if item.data_type != variable.data_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_INSERT_VALUE_TYPE", "Тип Item должен совпадать с типом элемента массива")); }
                let item_value = self.write_expression_value(writer, operation, &item, indent)?;
                let shift = self.allocate_array_temporary(operation, "insert_shift");
                layout.emit_insert_from_value(&variable.name, &index_value, &item_value, &shift)?
            }
            IrOpcode::ArraySwap => {
                let first = self.resolve_named_input(operation, "First Index")?;
                let second = self.resolve_named_input(operation, "Second Index")?;
                if first.data_type != IrType::Integer || second.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_SWAP_INDEX_TYPE", "Оба индекса Array Swap должны иметь тип Integer")); }
                let first_value = self.write_expression_value(writer, operation, &first, indent)?;
                let second_value = self.write_expression_value(writer, operation, &second, indent)?;
                let temporary = self.allocate_array_temporary(operation, "swap_storage");
                layout.emit_swap(&variable.name, &first_value, &second_value, &temporary)?
            }
            IrOpcode::ArrayReverse => {
                let left = self.allocate_array_temporary(operation, "reverse_left");
                let right = self.allocate_array_temporary(operation, "reverse_right");
                let temporary = self.allocate_array_temporary(operation, "reverse_storage");
                layout.emit_reverse(&variable.name, &left, &right, &temporary)?
            }
            IrOpcode::ArrayRemoveValue => {
                let item = self.resolve_named_input(operation, "Value")?;
                if item.data_type != variable.data_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_ARRAY_REMOVE_VALUE_TYPE", "Тип Value должен совпадать с типом элемента массива")); }
                let value = self.write_expression_value(writer, operation, &item, indent)?;
                let found_index = self.allocate_array_temporary(operation, "remove_found_index");
                let found = self.allocate_array_temporary(operation, "remove_found");
                let scan = self.allocate_array_temporary(operation, "remove_scan");
                layout.emit_remove_value(&variable.name, &value, &found_index, &found, &scan)?
            }
            IrOpcode::ArrayShuffle => {
                let index = self.allocate_array_temporary(operation, "shuffle_index");
                let other = self.allocate_array_temporary(operation, "shuffle_other");
                let temporary = self.allocate_array_temporary(operation, "shuffle_storage");
                layout.emit_shuffle(&variable.name, &index, &other, &temporary)?
            }
            _ => {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_INVALID_ARRAY_OPCODE",
                    "Передана неподдерживаемая Array Operation",
                ));
            }
        };

        // Каждая строка блока получает mapping исходного Array Node.
        for line in generated.lines() {
            self.write_operation_line(writer, operation, line.to_string(), indent)?;
        }

        Ok(())
    }

    /// Генерирует присваивание Visual Variable.
    fn emit_set_variable(
        &mut self,
        operation: &IrOperation,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_MISSING_VARIABLE_ID",
                "SetVariable не содержит Variable ID",
            )
        })?;

        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| {
            self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_VARIABLE_NOT_FOUND",
                format!("Переменная {} не найдена", variable_id),
            )
        })?;

        let input_pin = operation
            .pins
            .iter()
            .find(|pin| {
                pin.direction == IrPinDirection::Input && pin.data_type != IrType::Execution
            })
            .cloned()
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_MISSING_VARIABLE_INPUT",
                    "SetVariable не содержит входной Data Pin",
                )
            })?;

        if input_pin.data_type != variable.data_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_VARIABLE_TYPE_MISMATCH",
                "Тип входа SetVariable не совпадает с типом переменной",
            ));
        }

        let expression = self.resolve_input_pin(operation, &input_pin.id)?;

        let value = self.write_expression_value(writer, operation, &expression, indent)?;

        self.emit_assignment(
            operation,
            &variable.name,
            variable.data_type,
            &value,
            writer,
            indent,
        )
    }

    /// Записывает значение в поле Blueprint Struct через Exec-поток.
    fn emit_struct_set(&mut self, operation: &IrOperation, writer: &mut PawnWriter, indent: &str) -> Result<(), Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_MISSING", "Struct Set не содержит Variable ID"))?;
        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_NOT_FOUND", format!("Structure Variable {} не найдена", variable_id)))?;
        let structure_id = variable.structure_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_TYPE_REQUIRED", "Переменная не является Structure Variable"))?;
        let structure = self.structures.get(structure_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_NOT_FOUND", format!("Структура {} не найдена", structure_id)))?;
        let field_id = operation.pin_values.get("__structFieldId").map(String::as_str).filter(|id| !id.trim().is_empty()).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_MISSING", "Struct Set не содержит Field ID"))?;
        let field = structure.fields.iter().find(|field| field.id == field_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_UNKNOWN_STRUCT_FIELD", format!("Поле {} не найдено", field_id)))?;
        let input = operation.pins.iter().find(|pin| pin.direction == IrPinDirection::Input && pin.name == "Value" && pin.data_type != IrType::Execution).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_SET_VALUE_MISSING", "Struct Set не содержит Value Input"))?;
        if input.data_type != field.data_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_TYPE_MISMATCH", "Тип Value не совпадает с типом поля структуры")); }
        let index = if variable.array_capacity.is_some() {
            let expression = self.resolve_named_input(operation, "Index")?;
            if expression.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_ARRAY_INDEX_TYPE", "Struct Set Index должен иметь тип Integer")); }
            Some(expression)
        } else { None };
        let value_expression = self.resolve_input_pin(operation, &input.id)?;
        let value = self.write_expression_value(writer, operation, &value_expression, indent)?;
        let index_value = if let Some(expression) = index.as_ref() {
            Some(self.write_expression_value(writer, operation, expression, indent)?)
        } else { None };
        let destination = super::structs::emit_struct_member_access(&structure, &variable.name, field_id, index_value.as_deref()).map_err(|diagnostic| diagnostic.with_graph_context(self.graph.id.clone(), Some(operation.source_node_id.clone())))?;
        if let (Some(index), Some(capacity)) = (index_value, variable.array_capacity) {
            self.write_operation_line(writer, operation, format!("if ({index} >= 0 && {index} < {capacity}) {{"), indent)?;
            self.emit_assignment(operation, &destination, field.data_type, &value, writer, &format!("{indent}    "))?;
            self.write_operation_line(writer, operation, "}", indent)
        } else {
            self.emit_assignment(operation, &destination, field.data_type, &value, writer, indent)
        }
    }

    /// Записывает все поля Make Struct в выбранный Structure Variable.
    /// Pawn хранит структуры как enum-indexed массивы, поэтому Make Struct
    /// материализует значение в явно выбранном экземпляре через Exec-поток.
    fn emit_struct_make(&mut self, operation: &IrOperation, writer: &mut PawnWriter, indent: &str) -> Result<(), Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_MISSING", "Make Struct не содержит Variable ID"))?;
        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_VARIABLE_NOT_FOUND", format!("Structure Variable {} не найдена", variable_id)))?;
        let structure_id = variable.structure_id.as_deref().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_TYPE_REQUIRED", "Переменная не является Structure Variable"))?;
        let structure = self.structures.get(structure_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_NOT_FOUND", format!("Структура {} не найдена", structure_id)))?;
        let index = if variable.array_capacity.is_some() {
            let expression = self.resolve_named_input(operation, "Index")?;
            if expression.data_type != IrType::Integer { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_ARRAY_INDEX_TYPE", "Make Struct Index должен иметь тип Integer")); }
            Some(expression)
        } else { None };
        let index_value = if let Some(expression) = index.as_ref() {
            Some(self.write_expression_value(writer, operation, expression, indent)?)
        } else { None };
        if let (Some(index), Some(capacity)) = (index_value.as_ref(), variable.array_capacity) {
            self.write_operation_line(writer, operation, format!("if ({index} >= 0 && {index} < {capacity}) {{"), indent)?;
        }
        let field_indent = if index_value.is_some() { format!("{indent}    ") } else { indent.to_string() };
        for pin in operation.pins.iter().filter(|pin| pin.direction == IrPinDirection::Input && pin.data_type != IrType::Execution && pin.name != "Index") {
            let key = format!("__structFieldId:{}", pin.id);
            let field_id = operation.pin_values.get(&key).map(String::as_str).filter(|id| !id.trim().is_empty()).ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_MISSING", format!("Make Struct input {} не связан с Field ID", pin.name)))?;
            let field = structure.fields.iter().find(|field| field.id == field_id).cloned().ok_or_else(|| self.operation_diagnostic(operation, "VISUAL_BACKEND_UNKNOWN_STRUCT_FIELD", format!("Поле {} не найдено", field_id)))?;
            if pin.data_type != field.data_type { return Err(self.operation_diagnostic(operation, "VISUAL_BACKEND_STRUCT_FIELD_TYPE_MISMATCH", format!("Тип входа {} не совпадает с типом поля", pin.name))); }
            let expression = self.resolve_input_pin(operation, &pin.id)?;
            let value = self.write_expression_value(writer, operation, &expression, indent)?;
            let destination = super::structs::emit_struct_member_access(&structure, &variable.name, field_id, index_value.as_deref()).map_err(|diagnostic| diagnostic.with_graph_context(self.graph.id.clone(), Some(operation.source_node_id.clone())))?;
            self.emit_assignment(operation, &destination, field.data_type, &value, writer, &field_indent)?;
        }
        if index_value.is_some() {
            self.write_operation_line(writer, operation, "}", indent)?;
        }
        Ok(())
    }

    /// Копирует значение в Pawn variable или ref/out параметр.
    ///
    /// Pawn не поддерживает присваивание массивов через "=".
    /// String копируется через format(), Vector — по компонентам.
    fn emit_assignment(
        &self,
        operation: &IrOperation,
        destination: &str,
        data_type: IrType,
        value: &str,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        match data_type {
            IrType::String => self.write_operation_line(
                writer,
                operation,
                format!(
                    "format({}, sizeof {}, \"%s\", {});",
                    destination, destination, value
                ),
                indent,
            ),

            IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                let component_count = match data_type {
                    IrType::Vector2 => 2,
                    IrType::Transform => 9,
                    IrType::Vector3 | IrType::Rotator => 3,
                    _ => 0,
                };

                for index in 0..component_count {
                    let component = self.vector_component(operation, value, index)?;

                    self.write_operation_line(
                        writer,
                        operation,
                        format!("{}[{}] = {};", destination, index, component),
                        indent,
                    )?;
                }

                Ok(())
            }

            IrType::Execution => Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_ASSIGNMENT_TYPE",
                "Нельзя присвоить значение Execution-типа",
            )),

            _ => self.write_operation_line(
                writer,
                operation,
                format!("{} = {};", destination, value),
                indent,
            ),
        }
    }

    /// Получает компонент Pawn Vector.
    ///
    /// Поддерживает:
    /// - временный массив: _visual_tmp_0[0];
    /// - литерал: {1.0, 2.0, 3.0}.
    fn vector_component(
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
                        "VISUAL_BACKEND_INVALID_VECTOR_LITERAL",
                        format!("В Vector Literal отсутствует компонент {}", index),
                    )
                });
        }

        if value.is_empty() {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_VECTOR_VALUE",
                "Vector Expression вернул пустое значение",
            ));
        }

        Ok(format!("{}[{}]", value, index))
    }

    /// Генерирует Pawn Return.
    ///
    /// outputs[0] — scalar return.
    /// outputs[1..] — ref/out.
    fn emit_return(
        &mut self,
        operation: &IrOperation,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let Some(function) = self.function.clone() else {
            // Callback SA-MP возвращает значение.
            self.write_operation_line(writer, operation, "return 1;", indent)?;

            return Ok(());
        };

        if function.outputs.is_empty() {
            self.write_operation_line(writer, operation, "return;", indent)?;

            return Ok(());
        }

        // Сначала записываем ref/out параметры.
        for output in function.outputs.iter().skip(1) {
            let input_pin = operation
                .pins
                .iter()
                .find(|pin| {
                    pin.direction == IrPinDirection::Input
                        && pin.data_type != IrType::Execution
                        && pin.name.eq_ignore_ascii_case(&output.name)
                })
                .cloned()
                .ok_or_else(|| {
                    self.operation_diagnostic(
                        operation,
                        "VISUAL_BACKEND_RETURN_OUTPUT_NOT_FOUND",
                        format!("Return Node не содержит вход {}", output.name),
                    )
                })?;

            let expression = self.resolve_input_pin(operation, &input_pin.id)?;

            if expression.data_type != output.data_type {
                return Err(self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_RETURN_TYPE_MISMATCH",
                    format!("Return Output {} имеет несовместимый тип", output.name),
                ));
            }

            let value = self.write_expression_value(writer, operation, &expression, indent)?;

            self.emit_assignment(
                operation,
                &output.name,
                output.data_type,
                &value,
                writer,
                indent,
            )?;
        }

        // Затем вычисляем обычный scalar return.
        let return_pin = &function.outputs[0];

        let input_pin = operation
            .pins
            .iter()
            .find(|pin| {
                pin.direction == IrPinDirection::Input
                    && pin.data_type != IrType::Execution
                    && pin.name.eq_ignore_ascii_case(&return_pin.name)
            })
            .cloned()
            .ok_or_else(|| {
                self.operation_diagnostic(
                    operation,
                    "VISUAL_BACKEND_RETURN_VALUE_NOT_FOUND",
                    format!("Return Node не содержит вход {}", return_pin.name),
                )
            })?;

        let expression = self.resolve_input_pin(operation, &input_pin.id)?;

        if expression.data_type != return_pin.data_type {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_RETURN_TYPE_MISMATCH",
                "Return Value имеет несовместимый тип",
            ));
        }

        let value = self.write_expression_value(writer, operation, &expression, indent)?;

        self.write_operation_line(writer, operation, format!("return {};", value), indent)
    }

    /// Рекурсивный обход Basic Blocks.
    ///
    /// active_path хранит только текущую ветку рекурсии.
    /// После выхода из блока он удаляется, чтобы общий узел
    /// мог быть корректно сгенерирован в другой ветке.
    /// Выполняет CFG переход с учётом целевого Exec Input.
    ///
    /// Если переход направлен в Break Input активного Array For Each With Break,
    /// генерируется break; для Break внешнего цикла устанавливается флаг выхода,
    /// после чего завершается текущий вложенный цикл.
    fn emit_block_target(
        &mut self,
        origin_operation: &IrOperation,
        target: &super::super::ir::IrBlockTarget,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        let target_operation = self.operations.get(&target.block_id.node_id).cloned();
        let target_pin = target_operation.as_ref().and_then(|operation|
            operation.pins.iter().find(|pin| pin.id == target.target_pin_id).cloned()
        );

        if let Some(pin) = target_pin {
            if pin.name.eq_ignore_ascii_case("Break") {
                let Some(loop_operation) = target_operation.as_ref() else {
                    return Err(self.operation_diagnostic(
                        origin_operation,
                        "VISUAL_BACKEND_LOOP_BREAK_TARGET_MISSING",
                        "Break Input ссылается на отсутствующую loop operation",
                    ));
                };

                if !matches!(&loop_operation.opcode, IrOpcode::ArrayForEachWithBreak) {
                    return Err(self.operation_diagnostic(
                        origin_operation,
                        "VISUAL_BACKEND_INVALID_LOOP_BREAK_TARGET",
                        "Break Input доступен только у For Each Loop With Break",
                    ));
                }

                let target_loop_index = self.loop_stack.iter()
                    .position(|context| context.node_id == target.block_id.node_id)
                    .ok_or_else(|| self.operation_diagnostic(
                        origin_operation,
                        "VISUAL_BACKEND_ARRAY_FOREACH_BREAK_OUTSIDE_LOOP",
                        "Break Input For Each Loop With Break можно вызывать только из его активного Loop Body",
                    ))?;

                let target_context = self.loop_stack[target_loop_index].clone();
                if target_loop_index + 1 < self.loop_stack.len() {
                    // Вложенный цикл завершается немедленно; флаг поднимет Break до нужного внешнего цикла.
                    self.write_operation_line(
                        writer,
                        origin_operation,
                        format!("{} = 1;", target_context.break_flag),
                        indent,
                    )?;
                }

                return self.write_operation_line(writer, origin_operation, "break;", indent);
            }
        }

        if self.loop_stack.iter().any(|context| context.node_id == target.block_id.node_id) {
            // Обычное обратное ребро в In завершает тело текущей итерации.
            return Ok(());
        }

        self.emit_block(&target.block_id, writer, indent, active_path)
    }

    /// Проверяет флаги выхода всех активных циклов.
    ///
    /// Нужен для Break Input, который адресует внешний цикл из вложенного.
    fn emit_active_loop_break_guard(
        &self,
        operation: &IrOperation,
        writer: &mut PawnWriter,
        indent: &str,
    ) -> Result<(), Diagnostic> {
        let flags = self.loop_stack.iter()
            .map(|context| context.break_flag.as_str())
            .collect::<Vec<_>>();
        if flags.is_empty() {
            return Ok(());
        }
        self.write_operation_line(
            writer,
            operation,
            format!("if ({}) break;", flags.join(" || ")),
            indent,
        )
    }

    /// Выполняет Completed только если внешний цикл не запросил Break.
    fn emit_loop_completed(
        &mut self,
        operation: &IrOperation,
        target: Option<&super::super::ir::IrBlockTarget>,
        parent_break_flags: &[String],
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        let Some(target) = target else {
            return Ok(());
        };

        if parent_break_flags.is_empty() {
            return self.emit_block_target(operation, target, writer, indent, active_path);
        }

        let condition = parent_break_flags.join(" || ");
        self.write_operation_line(
            writer,
            operation,
            format!("if (!({condition}))"),
            indent,
        )?;
        self.write_operation_line(writer, operation, "{", indent)?;
        self.emit_block_target(
            operation,
            target,
            writer,
            &format!("{}    ", indent),
            active_path,
        )?;
        self.write_operation_line(writer, operation, "}", indent)
    }

    fn emit_block(
        &mut self,
        block_id: &IrBlockId,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        if block_id.graph_id != self.graph.id {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_CROSS_GRAPH_TARGET",
                "Control Flow Target принадлежит другому Graph",
                Some(&block_id.node_id),
            ));
        }

        // Обратное ребро ForEach завершает тело итерации, а не является ошибочным CFG-циклом.
        if self.loop_stack.iter().any(|context| context.node_id == block_id.node_id) {
            return Ok(());
        }

        if !active_path.insert(block_id.clone()) {
            return Err(self.diagnostic(
                "VISUAL_BACKEND_CONTROL_FLOW_CYCLE",
                format!(
                    "Обнаружен цикл Control Flow около узла {}",
                    block_id.node_id
                ),
                Some(&block_id.node_id),
            ));
        }

        let result = self.emit_block_inner(block_id, writer, indent, active_path);

        active_path.remove(block_id);

        result
    }

    fn emit_block_inner(
        &mut self,
        block_id: &IrBlockId,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        let block = self
            .graph
            .control_flow
            .blocks
            .iter()
            .find(|block| block.id == *block_id)
            .cloned()
            .ok_or_else(|| {
                self.diagnostic(
                    "VISUAL_BACKEND_BASIC_BLOCK_NOT_FOUND",
                    format!("Basic Block {} не найден", block_id.node_id),
                    Some(&block_id.node_id),
                )
            })?;

        let operation = self
            .operations
            .get(&block_id.node_id)
            .cloned()
            .ok_or_else(|| {
                self.diagnostic(
                    "VISUAL_BACKEND_OPERATION_NOT_FOUND",
                    format!("Operation {} не найдена", block_id.node_id),
                    Some(&block_id.node_id),
                )
            })?;

        if operation.id != block.operation_id {
            return Err(self.operation_diagnostic(
                &operation,
                "VISUAL_BACKEND_BLOCK_OPERATION_MISMATCH",
                "Basic Block связан с другой Operation",
            ));
        }

        self.emit_operation(&operation, writer, indent)?;

        match block.terminator {
            IrTerminator::Jump { target } => {
                self.emit_block_target(&operation, &target, writer, indent, active_path)
            }

            IrTerminator::Branch {
                condition,
                then_target,
                else_target,
            } => self.emit_branch(
                &operation,
                &condition,
                then_target.as_ref(),
                else_target.as_ref(),
                writer,
                indent,
                active_path,
            ),

            IrTerminator::Sequence { targets } => {
                for target in targets {
                    self.emit_block_target(&operation, &target, writer, indent, active_path)?;
                }

                Ok(())
            }

            IrTerminator::Return => self.emit_return(&operation, writer, indent),
            IrTerminator::ForLoop { body_target, completed_target } => self.emit_for_loop(
                &operation, body_target.as_ref(), completed_target.as_ref(), writer, indent, active_path
            ),
            IrTerminator::ForEach { body_target, completed_target } => self.emit_array_for_each(
                &operation, body_target.as_ref(), completed_target.as_ref(), false, writer, indent, active_path
            ),
            IrTerminator::ForEachWithBreak { body_target, completed_target } => self.emit_array_for_each(
                &operation, body_target.as_ref(), completed_target.as_ref(), true, writer, indent, active_path
            ),
            IrTerminator::LoopBreak => {
                if self.loop_stack.is_empty() {
                    return Err(self.operation_diagnostic(
                        &operation,
                        "VISUAL_BACKEND_LOOP_BREAK_OUTSIDE_LOOP",
                        "Break должен находиться внутри активного цикла",
                    ));
                }
                self.write_operation_line(writer, &operation, "break;", indent)
            }
            IrTerminator::LoopContinue => {
                let Some(context) = self.loop_stack.last().cloned() else {
                    return Err(self.operation_diagnostic(
                        &operation,
                        "VISUAL_BACKEND_LOOP_CONTINUE_OUTSIDE_LOOP",
                        "Continue должен находиться внутри активного цикла",
                    ));
                };
                match context.kind {
                    ActiveLoopKind::Array => {
                        self.write_operation_line(writer, &operation, "continue;", indent)
                    }
                    ActiveLoopKind::ForIndex { index_name, last_name } => {
                        self.write_operation_line(
                            writer,
                            &operation,
                            format!("if ({index_name} >= {last_name}) break;"),
                            indent,
                        )?;
                        self.write_operation_line(
                            writer,
                            &operation,
                            format!("{index_name}++;"),
                            indent,
                        )?;
                        self.write_operation_line(writer, &operation, "continue;", indent)
                    }
                }
            }
            IrTerminator::Exit => Ok(()),

            IrTerminator::Dispatch { .. } => Err(self.operation_diagnostic(
                &operation,
                "VISUAL_BACKEND_AMBIGUOUS_CONTROL_FLOW",
                "Dispatch Terminator пока не поддерживается",
            )),
        }
    }

    /// Генерирует UE-style For Loop с включительной границей Last Index.
    ///
    /// Цикл реализован через while, чтобы не увеличивать Pawn cell после INT_MAX.
    /// First Index и Last Index вычисляются один раз до входа в цикл.
    fn emit_for_loop(
        &mut self,
        operation: &IrOperation,
        body_target: Option<&super::super::ir::IrBlockTarget>,
        completed_target: Option<&super::super::ir::IrBlockTarget>,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        let expected_pins = [
            ("In", IrType::Execution, IrPinDirection::Input),
            ("First Index", IrType::Integer, IrPinDirection::Input),
            ("Last Index", IrType::Integer, IrPinDirection::Input),
            ("Loop Body", IrType::Execution, IrPinDirection::Output),
            ("Index", IrType::Integer, IrPinDirection::Output),
            ("Completed", IrType::Execution, IrPinDirection::Output),
        ];
        let valid_contract = operation.pins.len() == expected_pins.len()
            && operation.pins.iter().zip(expected_pins.iter()).all(|(pin, expected)| {
                pin.name == expected.0
                    && pin.data_type == expected.1
                    && pin.direction == expected.2
            });
        if !valid_contract {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FOR_LOOP_PIN_CONTRACT",
                "For Loop должен содержать ровно шесть pins в порядке: In, First Index, Last Index, Loop Body, Index, Completed",
            ));
        }

        let first = self.resolve_named_input(operation, "First Index")?;
        if first.data_type != IrType::Integer {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FOR_LOOP_FIRST_INDEX_TYPE",
                "First Index должен иметь тип Integer",
            ));
        }
        let first_value = self.write_expression_value(writer, operation, &first, indent)?;

        let last = self.resolve_named_input(operation, "Last Index")?;
        if last.data_type != IrType::Integer {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_FOR_LOOP_LAST_INDEX_TYPE",
                "Last Index должен иметь тип Integer",
            ));
        }
        let last_value = self.write_expression_value(writer, operation, &last, indent)?;

        let index_name = self.expressions.allocate_temp_name();
        let last_name = self.expressions.allocate_temp_name();
        let break_flag = self.expressions.allocate_temp_name();
        let parent_break_flags = self.loop_stack.iter()
            .map(|context| context.break_flag.clone())
            .collect::<Vec<_>>();

        self.write_operation_line(writer, operation, format!("new {index_name} = {first_value};"), indent)?;
        self.write_operation_line(writer, operation, format!("new {last_name} = {last_value};"), indent)?;
        self.write_operation_line(writer, operation, format!("new {break_flag} = 0;"), indent)?;
        self.write_operation_line(
            writer,
            operation,
            format!("while ({index_name} <= {last_name})"),
            indent,
        )?;
        self.write_operation_line(writer, operation, "{", indent)?;

        self.loop_stack.push(ActiveLoopContext {
            node_id: operation.source_node_id.clone(),
            break_flag,
            kind: ActiveLoopKind::ForIndex {
                index_name: index_name.clone(),
                last_name: last_name.clone(),
            },
        });
        self.expressions.enter_for_loop(&operation.source_node_id, &index_name);

        let body_result = if let Some(target) = body_target {
            self.emit_block_target(
                operation,
                target,
                writer,
                &format!("{}    ", indent),
                active_path,
            )
        } else {
            Ok(())
        };

        let guard_result = if body_result.is_ok() {
            self.emit_active_loop_break_guard(
                operation,
                writer,
                &format!("{}    ", indent),
            )
            .and_then(|_| self.write_operation_line(
                writer,
                operation,
                format!("if ({index_name} >= {last_name}) break;"),
                &format!("{}    ", indent),
            ))
            .and_then(|_| self.write_operation_line(
                writer,
                operation,
                format!("{index_name}++;"),
                &format!("{}    ", indent),
            ))
        } else {
            Ok(())
        };

        self.expressions.leave_for_loop(&operation.source_node_id);
        self.loop_stack.pop();
        body_result?;
        guard_result?;

        self.write_operation_line(writer, operation, "}", indent)?;
        self.emit_loop_completed(
            operation,
            completed_target,
            &parent_break_flags,
            writer,
            indent,
            active_path,
        )
    }

    /// Генерирует bounded Array For Each / For Each Loop With Break.
    ///
    /// Snapshot length защищает обход от добавления элементов во время итерации,
    /// live-count и capacity guards защищают от удаления и выхода за физический буфер.
    fn emit_array_for_each(
        &mut self,
        operation: &IrOperation,
        body_target: Option<&super::super::ir::IrBlockTarget>,
        completed_target: Option<&super::super::ir::IrBlockTarget>,
        breakable: bool,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        let variable_id = operation.variable_id.as_deref().ok_or_else(|| self.operation_diagnostic(
            operation,
            "VISUAL_BACKEND_ARRAY_VARIABLE_MISSING",
            "Array For Each не содержит Variable ID",
        ))?;
        let variable = self.variables.get(variable_id).cloned().ok_or_else(|| self.operation_diagnostic(
            operation,
            "VISUAL_BACKEND_ARRAY_VARIABLE_NOT_FOUND",
            format!("Array Variable '{}' не найдена", variable_id),
        ))?;
        let capacity = variable.array_capacity.ok_or_else(|| self.operation_diagnostic(
            operation,
            "VISUAL_BACKEND_ARRAY_VARIABLE_REQUIRED",
            format!("Переменная '{}' не является bounded Array", variable.name),
        ))?;

        let expected_pins = if breakable {
            vec![
                ("In", IrType::Execution, IrPinDirection::Input),
                ("Array", variable.data_type, IrPinDirection::Input),
                ("Break", IrType::Execution, IrPinDirection::Input),
                ("Loop Body", IrType::Execution, IrPinDirection::Output),
                ("Array Element", variable.data_type, IrPinDirection::Output),
                ("Array Index", IrType::Integer, IrPinDirection::Output),
                ("Completed", IrType::Execution, IrPinDirection::Output),
            ]
        } else {
            vec![
                ("In", IrType::Execution, IrPinDirection::Input),
                ("Array", variable.data_type, IrPinDirection::Input),
                ("Loop Body", IrType::Execution, IrPinDirection::Output),
                ("Element", variable.data_type, IrPinDirection::Output),
                ("Index", IrType::Integer, IrPinDirection::Output),
                ("Completed", IrType::Execution, IrPinDirection::Output),
            ]
        };
        let valid_contract = operation.pins.len() == expected_pins.len()
            && operation.pins.iter().zip(expected_pins.iter()).all(|(pin, expected)| {
                pin.name == expected.0
                    && pin.data_type == expected.1
                    && pin.direction == expected.2
            });
        if !valid_contract {
            let code = if breakable {
                "VISUAL_BACKEND_ARRAY_FOREACH_BREAK_PIN_CONTRACT"
            } else {
                "VISUAL_BACKEND_ARRAY_FOREACH_PIN_CONTRACT"
            };
            let expected = if breakable {
                "In, Array, Break, Loop Body, Array Element, Array Index, Completed"
            } else {
                "In, Array, Loop Body, Element, Index, Completed"
            };
            return Err(self.operation_diagnostic(
                operation,
                code,
                format!("For Each Loop должен содержать точный pin ABI: {expected}"),
            ));
        }

        let layout = PawnArrayLayout::new(variable.data_type, capacity).map_err(|diagnostic|
            diagnostic.with_graph_context(self.graph.id.clone(), Some(operation.source_node_id.clone()))
        )?;
        layout.emit_length_expression(&variable.name)?;

        let index_name = self.expressions.allocate_temp_name();
        let length_name = self.expressions.allocate_temp_name();
        let break_flag = self.expressions.allocate_temp_name();
        let parent_break_flags = self.loop_stack.iter()
            .map(|context| context.break_flag.clone())
            .collect::<Vec<_>>();

        self.write_operation_line(writer, operation, format!("new {index_name} = 0;"), indent)?;
        self.write_operation_line(writer, operation, format!("new {length_name} = {name}_count;", name=variable.name), indent)?;
        self.write_operation_line(writer, operation, format!("new {break_flag} = 0;"), indent)?;
        self.write_operation_line(
            writer,
            operation,
            format!(
                "for (; {index} < {length} && {index} < {name}_count && {index} < {capacity}; {index}++)",
                index=index_name,
                length=length_name,
                name=variable.name,
                capacity=capacity,
            ),
            indent,
        )?;
        self.write_operation_line(writer, operation, "{", indent)?;

        self.loop_stack.push(ActiveLoopContext {
            node_id: operation.source_node_id.clone(),
            break_flag,
            kind: ActiveLoopKind::Array,
        });
        self.expressions.enter_array_for_each(&operation.source_node_id, &index_name, &length_name);

        let body_result = if let Some(target) = body_target {
            self.emit_block_target(
                operation,
                target,
                writer,
                &format!("{}    ", indent),
                active_path,
            )
        } else {
            Ok(())
        };

        let guard_result = if body_result.is_ok() {
            self.emit_active_loop_break_guard(
                operation,
                writer,
                &format!("{}    ", indent),
            )
        } else {
            Ok(())
        };

        self.expressions.leave_array_for_each(&operation.source_node_id);
        self.loop_stack.pop();
        body_result?;
        guard_result?;

        self.write_operation_line(writer, operation, "}", indent)?;
        self.emit_loop_completed(
            operation,
            completed_target,
            &parent_break_flags,
            writer,
            indent,
            active_path,
        )
    }

    /// Генерирует условный переход.
    fn emit_branch(
        &mut self,
        operation: &IrOperation,
        condition: &IrExpressionOperand,
        then_target: Option<&super::super::ir::IrBlockTarget>,
        else_target: Option<&super::super::ir::IrBlockTarget>,
        writer: &mut PawnWriter,
        indent: &str,
        active_path: &mut HashSet<IrBlockId>,
    ) -> Result<(), Diagnostic> {
        if then_target.is_none() && else_target.is_none() {
            return Ok(());
        }

        let expression = self.expressions.resolve(condition)?;

        if expression.data_type != IrType::Boolean {
            return Err(self.operation_diagnostic(
                operation,
                "VISUAL_BACKEND_INVALID_BRANCH_CONDITION",
                "Branch Condition должен иметь Boolean-тип",
            ));
        }

        let condition_value =
            self.write_expression_value(writer, operation, &expression, indent)?;

        self.write_operation_line(
            writer,
            operation,
            format!("if ({})", condition_value),
            indent,
        )?;

        self.write_operation_line(writer, operation, "{", indent)?;

        if let Some(target) = then_target {
            self.emit_block_target(
                operation,
                target,
                writer,
                &format!("{}    ", indent),
                active_path,
            )?;
        }

        self.write_operation_line(writer, operation, "}", indent)?;

        if let Some(target) = else_target {
            self.write_operation_line(writer, operation, "else", indent)?;

            self.write_operation_line(writer, operation, "{", indent)?;

            self.emit_block_target(
                operation,
                target,
                writer,
                &format!("{}    ", indent),
                active_path,
            )?;

            self.write_operation_line(writer, operation, "}", indent)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::PawnControlFlowEmitter;

    use crate::visual::compiler::backend::PawnWriter;

    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    const ARRAY_FOR_EACH_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-array-for-each.json");

    #[test]
    fn emits_array_for_each_with_snapshot_length_element_mapping_break_and_continue() {
        let lowered = lower_visual_project_json(ARRAY_FOR_EACH_FIXTURE)
            .expect("Array For Each fixture должен успешно lower-иться");
        let mut emitter = PawnControlFlowEmitter::new(&lowered.ir, "eventGraph", &lowered.source_map)
            .expect("For Each emitter должен создаться");
        let mut writer = PawnWriter::new();
        emitter.emit_entry("event_init", &mut writer, "    ")
            .expect("For Each должен сгенерировать Pawn-код");
        let generated = writer.finish();

        assert!(generated.code.contains("new _visual_tmp_"));
        assert!(generated.code.contains("= items_count;"));
        assert!(generated.code.contains("items_count"));
        assert!(generated.code.contains("break;"));
        assert!(generated.code.contains("continue;"));
        assert!(generated.code.contains("Array iteration completed"));
        assert!(generated.code.contains("format("), "String Element должен копироваться с ограниченной ёмкостью");
        assert!(generated.source_map.iter().any(|mapping| mapping.source_node_id == "array_each"));
        assert!(generated.source_map.iter().any(|mapping| mapping.source_node_id == "break_node"));
        assert!(generated.source_map.iter().any(|mapping| mapping.source_node_id == "continue_node"));
    }



    const FOR_LOOP_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-for-loop.json");

    const ARRAY_FOR_EACH_BREAK_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-array-for-each-break.json");

    #[test]
    fn emits_inclusive_for_loop_with_safe_continue_and_index_source_map() {
        let lowered = lower_visual_project_json(FOR_LOOP_FIXTURE)
            .expect("For Loop fixture должен пройти lowering и IR validation");
        let mut emitter = PawnControlFlowEmitter::new(&lowered.ir, "eventGraph", &lowered.source_map)
            .expect("For Loop emitter должен создаться");
        let mut writer = PawnWriter::new();
        emitter.emit_entry("event_init", &mut writer, "    ")
            .expect("For Loop должен сгенерировать Pawn");
        let generated = writer.finish();

        assert!(generated.code.contains("while ("), "For Loop должен использовать включительную границу");
        assert!(generated.code.contains(" >= "), "Перед инкрементом должна проверяться последняя граница");
        assert!(generated.code.contains("continue;"));
        assert!(generated.code.contains("For Loop completed"));
        assert!(generated.source_map.iter().any(|entry| entry.source_node_id == "for_loop"));
    }

    #[test]
    fn emits_array_for_each_with_dedicated_break_input() {
        let lowered = lower_visual_project_json(ARRAY_FOR_EACH_BREAK_FIXTURE)
            .expect("For Each Loop With Break fixture должен пройти lowering");
        let mut emitter = PawnControlFlowEmitter::new(&lowered.ir, "eventGraph", &lowered.source_map)
            .expect("For Each Loop With Break emitter должен создаться");
        let mut writer = PawnWriter::new();
        emitter.emit_entry("event_init", &mut writer, "    ")
            .expect("For Each Loop With Break должен сгенерировать Pawn");
        let generated = writer.finish();

        assert!(generated.code.contains("break;"));
        assert!(generated.code.contains("Array iteration completed"));
        assert!(generated.source_map.iter().any(|entry| entry.source_node_id == "array_each"));
        assert!(generated.source_map.iter().any(|entry| entry.source_node_id == "loop_branch"));
    }

    #[test]
    fn rejects_array_for_each_nodes_with_legacy_or_invalid_pin_contracts() {
        let mut project: serde_json::Value =
            serde_json::from_str(ARRAY_FOR_EACH_FIXTURE).expect("Fixture должен быть корректным JSON");
        let array_node = project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
            .iter_mut()
            .find(|node| node["id"] == "array_each")
            .expect("For Each Loop должен присутствовать");

        array_node["pins"]
            .as_array_mut()
            .expect("For Each Loop должен содержать pins")
            .push(serde_json::json!({
                "id": "legacy_length_output",
                "name": "Length",
                "type": "integer",
                "direction": "output"
            }));

        let json = serde_json::to_string(&project)
            .expect("Некорректный For Each Project должен сериализоваться");
        let lowered = lower_visual_project_json(&json)
            .expect("Pin ABI проверяется Control Flow Backend, а не JSON Lowering");
        let mut emitter = PawnControlFlowEmitter::new(
            &lowered.ir,
            "eventGraph",
            &lowered.source_map,
        )
        .expect("For Each emitter должен создаться");
        let mut writer = PawnWriter::new();

        let error = emitter
            .emit_entry("event_init", &mut writer, "    ")
            .expect_err("Старый семи-пиновый контракт должен быть отклонён");
        assert!(
            format!("{error:?}").contains("VISUAL_BACKEND_ARRAY_FOREACH_PIN_CONTRACT"),
            "Backend должен возвращать отдельный диагностический код: {error:?}"
        );
    }

    #[test]
    fn emits_sequence_in_execution_pin_order() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let mut emitter =
            PawnControlFlowEmitter::new(&lowered.ir, "eventGraph", &lowered.source_map)
                .expect("Control Flow Emitter должен создаться");

        let mut writer = PawnWriter::new();

        emitter
            .emit_entry("event_init", &mut writer, "    ")
            .expect("Event Flow должен генерироваться");

        let generated = writer.finish();

        let first = generated
            .code
            .find("print(\"Sequence output 0\");")
            .expect("Первый Sequence Output должен существовать");

        let second = generated
            .code
            .find("print(\"Sequence output 1\");")
            .expect("Второй Sequence Output должен существовать");

        let third = generated
            .code
            .find("print(\"Sequence output 2\");")
            .expect("Третий Sequence Output должен существовать");

        let fourth = generated
            .code
            .find("print(\"Sequence output 3\");")
            .expect("Четвёртый Sequence Output должен существовать");

        assert!(
            first < second && second < third && third < fourth,
            "Sequence должен сохранять порядок Exec Outputs"
        );

        assert!(
            generated.source_map.len() >= 4,
            "Сгенерированные Print Instructions должны иметь Source Map"
        );

        assert!(
            generated
                .source_map
                .iter()
                .any(|mapping| { mapping.source_node_id == "print_0" }),
            "Source Map должен ссылаться на исходный Print Node"
        );
    }

    #[test]
    fn emits_branch_with_ref_outputs_and_scalar_returns() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен успешно lower-иться");

        let mut emitter = PawnControlFlowEmitter::new(
            &lowered.ir,
            "function:fn_calculate_score",
            &lowered.source_map,
        )
        .expect("Control Flow Emitter должен создаться");

        let mut writer = PawnWriter::new();

        emitter
            .emit_entry("function_entry", &mut writer, "    ")
            .expect("Function Flow должен генерироваться");

        let generated = writer.finish();

        assert!(
            generated.code.contains("if (true)"),
            "Branch должен генерировать if"
        );

        assert!(
            generated.code.contains("bonus = 1;"),
            "True Return должен записывать ref/out параметр"
        );

        assert!(
            generated.code.contains("return 10;"),
            "True Return должен возвращать scalar value"
        );

        assert!(
            generated.code.contains("else"),
            "Branch должен генерировать else"
        );

        assert!(
            generated.code.contains("bonus = 2;"),
            "False Return должен записывать ref/out параметр"
        );

        assert!(
            generated.code.contains("return 20;"),
            "False Return должен возвращать scalar value"
        );

        assert!(
            generated
                .source_map
                .iter()
                .any(|mapping| { mapping.source_node_id == "function_branch" }),
            "Условия и блоки Branch должны иметь Source Map"
        );

        assert!(
            generated
                .source_map
                .iter()
                .any(|mapping| { mapping.source_node_id == "function_return_true" }),
            "Return должен иметь Source Map"
        );
    }

    #[test]
    fn copies_vector_ref_out_values_on_function_return() {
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

            node["pinValues"][pin_id] = serde_json::Value::String(values.to_string());
        }

        // --------------------------------------------------------------------
        // СИНХРОНИЗАЦИЯ FUNCTION CALL ABI
        // --------------------------------------------------------------------
        //
        // Return Nodes и Function Outputs уже переведены на Vector.
        // Function Call в Event Graph обязан иметь такой же Output ABI.
        //
        // Иначе lowering корректно отклонит несовпадающие типы ещё
        // до запуска Control Flow Emitter.
        //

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

        let lowered =
            lower_visual_project_json(&json).expect("Vector Return Project должен lower-иться");

        let mut emitter = PawnControlFlowEmitter::new(
            &lowered.ir,
            "function:fn_calculate_score",
            &lowered.source_map,
        )
        .expect("Control Flow Emitter должен создаться");

        let mut writer = PawnWriter::new();

        emitter
            .emit_entry("function_entry", &mut writer, "    ")
            .expect("Function Control Flow должен генерироваться");

        let generated = writer.finish().code;

        for expected in [
            "bonus[0] = 1.0;",
            "bonus[1] = 2.0;",
            "bonus[2] = 3.0;",
            "bonus[0] = 4.0;",
            "bonus[1] = 5.0;",
            "bonus[2] = 6.0;",
        ] {
            assert!(
                generated.contains(expected),
                "Не найдено Vector ref/out assignment: {expected}\n{generated}"
            );
        }
    }
}
