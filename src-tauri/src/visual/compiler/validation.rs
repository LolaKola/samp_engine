use std::collections::{HashMap, HashSet};

use super::ir::{
    IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource, IrEdgeKind, IrExpression,
    IrExpressionKind, IrExpressionOperand, IrFunction, IrGraph, IrGraphKind, IrOpcode, IrOperation,
    IrPin, IrPinDirection, IrTerminator, IrType, IrValueId, IrVariable, IrVariableScope,
    OperationId, VisualIr,
};

use super::source_map::SourceMap;

fn fail<T>(graph: &IrGraph, message: impl Into<String>) -> Result<T, String> {
    Err(format!("IR Validation [{}]: {}", graph.id, message.into()))
}

/// Проверяет, что Structure/Array metadata не теряется и не подменяется в Typed IR.
fn validate_ir_pin_container_pair(source: &IrPin, target: &IrPin) -> Result<(), String> {
    if source.container_kind != target.container_kind {
        return Err("Data Edge соединяет разные containerKind".to_string());
    }
    if source.structure_id != target.structure_id {
        return Err("Data Edge соединяет разные Blueprint Struct identity".to_string());
    }
    Ok(())
}

fn operand_from_input(graph_id: &str, input: &IrDataInput) -> IrExpressionOperand {
    match &input.source {
        IrDataInputSource::Connection {
            source_node_id,
            source_pin_id,
        } => IrExpressionOperand::Value(IrValueId {
            graph_id: graph_id.to_string(),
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

fn find_pin<'a>(operation: &'a IrOperation, pin_id: &str) -> Option<&'a IrPin> {
    operation.pins.iter().find(|pin| pin.id == pin_id)
}

fn validate_block_target(
    graph: &IrGraph,
    source_operation: &IrOperation,
    target: &IrBlockTarget,
    block_ids: &HashSet<IrBlockId>,
    expected_pin_name: Option<&str>,
) -> Result<usize, String> {
    if target.block_id.graph_id != graph.id {
        return fail(
            graph,
            format!(
                "Переход из узла {} ссылается на другой Graph ID",
                source_operation.source_node_id
            ),
        );
    }

    if !block_ids.contains(&target.block_id) {
        return fail(
            graph,
            format!(
                "Переход из узла {} ведёт в отсутствующий Basic Block {}",
                source_operation.source_node_id, target.block_id.node_id
            ),
        );
    }

    let Some(pin_index) = source_operation
        .pins
        .iter()
        .position(|pin| pin.id == target.source_pin_id)
    else {
        return fail(
            graph,
            format!(
                "Переход из узла {} ссылается на отсутствующий пин {}",
                source_operation.source_node_id, target.source_pin_id
            ),
        );
    };

    let pin = &source_operation.pins[pin_index];

    if pin.direction != IrPinDirection::Output || pin.data_type != IrType::Execution {
        return fail(
            graph,
            format!(
                "Переход из узла {} использует не Exec Output Pin {}",
                source_operation.source_node_id, pin.id
            ),
        );
    }

    if let Some(expected_name) = expected_pin_name {
        if !pin.name.eq_ignore_ascii_case(expected_name) {
            return fail(
                graph,
                format!(
                    "Переход {} узла {} должен исходить из пина {}",
                    pin.id, source_operation.source_node_id, expected_name
                ),
            );
        }
    }

    // CFG Target обязан соответствовать реальному Execution Edge.
    //
    // Одного существования Basic Block недостаточно:
    // проверяем точную пару исходного Exec Pin и целевого узла.
    let mut matching_edges = graph.edges.iter().filter(|edge| {
        edge.kind == IrEdgeKind::Execution
            && edge.from_node == source_operation.source_node_id
            && edge.from_pin == target.source_pin_id
            && edge.to_node == target.block_id.node_id
            && edge.to_pin == target.target_pin_id
    });

    if matching_edges.next().is_none() {
        return fail(
            graph,
            format!(
                "CFG Target {} узла {} не соответствует Execution Edge",
                target.block_id.node_id, source_operation.source_node_id
            ),
        );
    }

    // Целевой pin входит в ключ сопоставления: один узел может иметь несколько Exec Inputs.
    // Неоднозначные дублирующиеся рёбра по-прежнему запрещены.
    if matching_edges.next().is_some() {
        return fail(
            graph,
            format!(
                "CFG Target {} узла {} соответствует нескольким Execution Edges",
                target.block_id.node_id, source_operation.source_node_id
            ),
        );
    }

    Ok(pin_index)
}

fn validate_operand_type(
    graph: &IrGraph,
    operand: &IrExpressionOperand,
    value_types: &HashMap<IrValueId, IrType>,
    context: &str,
) -> Result<IrType, String> {
    let data_type = match operand {
        IrExpressionOperand::Value(value_id) => {
            if value_id.graph_id != graph.id {
                return fail(
                    graph,
                    format!("{context}: Value ID принадлежит другому графу"),
                );
            }

            let Some(data_type) = value_types.get(value_id) else {
                return fail(
                    graph,
                    format!(
                        "{context}: не найдено значение {} / {}",
                        value_id.node_id, value_id.pin_id
                    ),
                );
            };

            *data_type
        }

        IrExpressionOperand::Literal { data_type, .. }
        | IrExpressionOperand::Unbound { data_type } => *data_type,
    };

    Ok(data_type)
}

/// Проверяет, что Branch использует именно значение входного Condition Pin.
///
/// Проверки:
/// - существует ровно один входной пин Condition;
/// - его тип Boolean;
/// - для него создан IrDataInput;
/// - Terminator Condition совпадает с реальным источником значения;
/// - Value Operand ссылается на существующее выражение.
fn validate_branch_condition(
    graph: &IrGraph,
    operation: &IrOperation,
    condition: &IrExpressionOperand,
    value_types: &HashMap<IrValueId, IrType>,
) -> Result<(), String> {
    let mut condition_pins = operation.pins.iter().filter(|pin| {
        pin.direction == IrPinDirection::Input && pin.name.eq_ignore_ascii_case("condition")
    });

    let Some(condition_pin) = condition_pins.next() else {
        return fail(
            graph,
            format!(
                "Branch {} не содержит входной Condition Pin",
                operation.source_node_id
            ),
        );
    };

    if condition_pins.next().is_some() {
        return fail(
            graph,
            format!(
                "Branch {} содержит несколько Condition Pins",
                operation.source_node_id
            ),
        );
    }

    if condition_pin.data_type != IrType::Boolean {
        return fail(
            graph,
            format!(
                "Condition Pin узла {} должен иметь Boolean-тип",
                operation.source_node_id
            ),
        );
    }

    let Some(condition_input) = operation
        .data_inputs
        .iter()
        .find(|input| input.target_pin_id == condition_pin.id)
    else {
        return fail(
            graph,
            format!(
                "Branch {} не содержит Data Input для Condition",
                operation.source_node_id
            ),
        );
    };

    let expected_condition = operand_from_input(&graph.id, condition_input);

    if condition != &expected_condition {
        return fail(
            graph,
            format!(
                "Branch {} использует значение Condition, не соответствующее Data Input",
                operation.source_node_id
            ),
        );
    }

    let condition_type = validate_operand_type(
        graph,
        condition,
        value_types,
        &format!("Branch Condition {}", operation.source_node_id),
    )?;

    if condition_type != IrType::Boolean {
        return fail(
            graph,
            format!(
                "Branch Condition узла {} должна быть Boolean",
                operation.source_node_id
            ),
        );
    }

    Ok(())
}

/// Проверяет внутреннюю согласованность одного пониженного IR-графа.
///
/// Проверка не пытается определить семантику неизвестных узлов.
/// Её задача — гарантировать, что все ссылки, типы и переходы
/// внутри IR существуют и согласованы.
pub fn validate_ir_graph(graph: &IrGraph) -> Result<(), String> {
    let mut operations_by_node = HashMap::<String, &IrOperation>::new();
    let mut operation_ids = HashSet::new();

    // ---------------------------------------------------------------------
    // OPERATIONS AND PINS
    // ---------------------------------------------------------------------

    for operation in &graph.operations {
        if operation.id.graph_id != graph.id {
            return fail(
                graph,
                format!(
                    "Operation {} принадлежит другому Graph ID",
                    operation.source_node_id
                ),
            );
        }

        if operation.id.node_id != operation.source_node_id {
            return fail(
                graph,
                format!(
                    "Operation ID не соответствует исходному узлу {}",
                    operation.source_node_id
                ),
            );
        }

        if !operation_ids.insert(operation.id.clone()) {
            return fail(
                graph,
                format!(
                    "Повторяющийся Operation ID у узла {}",
                    operation.source_node_id
                ),
            );
        }

        if operations_by_node
            .insert(operation.source_node_id.clone(), operation)
            .is_some()
        {
            return fail(
                graph,
                format!("Повторяющийся Source Node ID {}", operation.source_node_id),
            );
        }

        let mut pin_ids = HashSet::new();

        for pin in &operation.pins {
            if !pin_ids.insert(pin.id.as_str()) {
                return fail(
                    graph,
                    format!(
                        "Повторяющийся Pin ID {} в узле {}",
                        pin.id, operation.source_node_id
                    ),
                );
            }
        }
    }

    // ---------------------------------------------------------------------
    // EDGES
    // ---------------------------------------------------------------------

    let mut edge_ids = HashSet::new();

    for edge in &graph.edges {
        if !edge_ids.insert(edge.id.as_str()) {
            return fail(graph, format!("Повторяющийся Edge ID {}", edge.id));
        }

        let Some(source_operation) = operations_by_node.get(&edge.from_node) else {
            return fail(
                graph,
                format!(
                    "Edge {} ссылается на отсутствующий исходный узел {}",
                    edge.id, edge.from_node
                ),
            );
        };

        let Some(target_operation) = operations_by_node.get(&edge.to_node) else {
            return fail(
                graph,
                format!(
                    "Edge {} ссылается на отсутствующий целевой узел {}",
                    edge.id, edge.to_node
                ),
            );
        };

        let Some(source_pin) = find_pin(source_operation, &edge.from_pin) else {
            return fail(
                graph,
                format!(
                    "Edge {} ссылается на отсутствующий исходный пин {}",
                    edge.id, edge.from_pin
                ),
            );
        };

        let Some(target_pin) = find_pin(target_operation, &edge.to_pin) else {
            return fail(
                graph,
                format!(
                    "Edge {} ссылается на отсутствующий целевой пин {}",
                    edge.id, edge.to_pin
                ),
            );
        };

        if source_pin.direction != IrPinDirection::Output {
            return fail(
                graph,
                format!("Edge {} начинается не с Output Pin", edge.id),
            );
        }

        if target_pin.direction != IrPinDirection::Input {
            return fail(
                graph,
                format!("Edge {} заканчивается не на Input Pin", edge.id),
            );
        }

        if source_pin.data_type != target_pin.data_type {
            return fail(
                graph,
                format!("Edge {} соединяет несовместимые типы", edge.id),
            );
        }

        // Data Edge обязан сохранять точный ABI контейнера и тип Blueprint Struct.
        if edge.kind == IrEdgeKind::Data {
            if let Err(message) = validate_ir_pin_container_pair(source_pin, target_pin) {
                return fail(graph, format!("Edge {}: {message}", edge.id));
            }
        }

        let expected_kind = if source_pin.data_type == IrType::Execution {
            IrEdgeKind::Execution
        } else {
            IrEdgeKind::Data
        };

        if edge.kind != expected_kind {
            return fail(
                graph,
                format!("Edge {} имеет неправильный тип связи", edge.id),
            );
        }
    }

    // ---------------------------------------------------------------------
    // EXPRESSION DEFINITIONS
    // ---------------------------------------------------------------------

    let mut value_types = HashMap::<IrValueId, IrType>::new();
    let mut expressions_by_id = HashMap::<IrValueId, &IrExpression>::new();

    for expression in &graph.expressions.expressions {
        if expression.id.graph_id != graph.id {
            return fail(
                graph,
                format!(
                    "Expression {} принадлежит другому Graph ID",
                    expression.id.node_id
                ),
            );
        }

        let Some(operation) = operations_by_node.get(&expression.id.node_id) else {
            return fail(
                graph,
                format!(
                    "Expression ссылается на отсутствующий узел {}",
                    expression.id.node_id
                ),
            );
        };

        let Some(pin) = find_pin(operation, &expression.id.pin_id) else {
            return fail(
                graph,
                format!(
                    "Expression ссылается на отсутствующий пин {} узла {}",
                    expression.id.pin_id, expression.id.node_id
                ),
            );
        };

        if pin.direction != IrPinDirection::Output || pin.data_type == IrType::Execution {
            return fail(
                graph,
                format!(
                    "Expression {} должен ссылаться на выходной Data Pin",
                    expression.id.pin_id
                ),
            );
        }

        if pin.data_type != expression.data_type {
            return fail(
                graph,
                format!(
                    "Expression {} имеет тип, отличный от типа исходного пина",
                    expression.id.pin_id
                ),
            );
        }

        if value_types
            .insert(expression.id.clone(), expression.data_type)
            .is_some()
        {
            return fail(
                graph,
                format!(
                    "Повторяющийся Expression ID {} / {}",
                    expression.id.node_id, expression.id.pin_id
                ),
            );
        }

        expressions_by_id.insert(expression.id.clone(), expression);
    }

    // Каждый выходной Data Pin обязан иметь ровно одно определение.
    for operation in &graph.operations {
        for pin in &operation.pins {
            if pin.direction != IrPinDirection::Output || pin.data_type == IrType::Execution {
                continue;
            }

            let value_id = IrValueId {
                graph_id: graph.id.clone(),
                node_id: operation.source_node_id.clone(),
                pin_id: pin.id.clone(),
            };

            if !value_types.contains_key(&value_id) {
                return fail(
                    graph,
                    format!(
                        "Нет Expression для выходного Data Pin {} узла {}",
                        pin.id, operation.source_node_id
                    ),
                );
            }
        }
    }

    // ---------------------------------------------------------------------
    // EXPRESSION SEMANTICS
    // ---------------------------------------------------------------------

    for expression in &graph.expressions.expressions {
        let operation = operations_by_node
            .get(&expression.id.node_id)
            .expect("Expression operation was validated above");

        match (&expression.kind, &operation.opcode) {
            (
                IrExpressionKind::EventParameter {
                    event_kind,
                    parameter_name,
                },
                IrOpcode::Event { kind },
            ) => {
                let Some(pin) = find_pin(operation, &expression.id.pin_id) else {
                    return fail(graph, "Event Expression потерял исходный пин");
                };

                if event_kind != kind || parameter_name != &pin.name {
                    return fail(
                        graph,
                        format!(
                            "Event Parameter {} не соответствует исходному Event Node",
                            pin.name
                        ),
                    );
                }
            }

            (
                IrExpressionKind::EntryParameter {
                    function_id,
                    parameter_name,
                },
                IrOpcode::Entry,
            ) => {
                let IrGraphKind::Function {
                    function_id: graph_function_id,
                } = &graph.kind
                else {
                    return fail(
                        graph,
                        format!(
                            "Entry Parameter {} находится вне Function Graph",
                            parameter_name
                        ),
                    );
                };

                let Some(pin) = find_pin(operation, &expression.id.pin_id) else {
                    return fail(
                        graph,
                        format!("Entry Parameter {} потерял исходный Pin", parameter_name),
                    );
                };

                if function_id != graph_function_id {
                    return fail(
                        graph,
                        format!(
                            "Entry Parameter {} принадлежит другой функции",
                            parameter_name
                        ),
                    );
                }

                if parameter_name != &pin.name {
                    return fail(
                        graph,
                        format!(
                            "Entry Parameter {} не соответствует исходному пину {}",
                            parameter_name, pin.name
                        ),
                    );
                }
            }

            (IrExpressionKind::VariableRead { variable_id }, IrOpcode::GetVariable) => {
                if variable_id != &operation.variable_id {
                    return fail(
                        graph,
                        format!(
                            "VariableRead {} содержит неправильный Variable ID",
                            expression.id.node_id
                        ),
                    );
                }
            }

            (
                IrExpressionKind::Constant { opcode, operands, .. },
                actual_opcode,
            ) => {
                if opcode != actual_opcode {
                    return fail(
                        graph,
                        format!(
                            "Constant provenance opcode не совпадает с Operation {}",
                            operation.source_node_id
                        ),
                    );
                }

                if operands.len() != operation.data_inputs.len() {
                    return fail(
                        graph,
                        format!(
                            "Количество Constant provenance operands не совпадает с Data Inputs узла {}",
                            operation.source_node_id
                        ),
                    );
                }

                for (operand, input) in operands.iter().zip(&operation.data_inputs) {
                    if operand != &operand_from_input(&graph.id, input) {
                        return fail(
                            graph,
                            format!(
                                "Constant provenance не соответствует входам узла {}",
                                operation.source_node_id
                            ),
                        );
                    }

                    let actual_type = validate_operand_type(
                        graph,
                        operand,
                        &value_types,
                        &format!("Constant provenance {}", expression.id.pin_id),
                    )?;

                    if actual_type != input.data_type {
                        return fail(
                            graph,
                            format!(
                                "Несовместимый тип Constant provenance у узла {}",
                                operation.source_node_id
                            ),
                        );
                    }
                }

                if expression.data_type == IrType::Execution {
                    return fail(graph, "Константное Expression не может иметь Execution-тип");
                }
            }

            (IrExpressionKind::Operation { opcode, operands }, actual_opcode) => {
                if opcode != actual_opcode {
                    return fail(
                        graph,
                        format!(
                            "Expression Opcode не совпадает с Operation {}",
                            operation.source_node_id
                        ),
                    );
                }

                if operands.len() != operation.data_inputs.len() {
                    return fail(
                        graph,
                        format!(
                            "Количество Expression Operands не совпадает с Data Inputs узла {}",
                            operation.source_node_id
                        ),
                    );
                }

                for (operand, input) in operands.iter().zip(&operation.data_inputs) {
                    if operand != &operand_from_input(&graph.id, input) {
                        return fail(
                            graph,
                            format!(
                                "Expression Operands не соответствуют входам узла {}",
                                operation.source_node_id
                            ),
                        );
                    }

                    let actual_type = validate_operand_type(
                        graph,
                        operand,
                        &value_types,
                        &format!("Expression {}", expression.id.pin_id),
                    )?;

                    if actual_type != input.data_type {
                        return fail(
                            graph,
                            format!(
                                "Несовместимый тип Expression Operand у узла {}",
                                operation.source_node_id
                            ),
                        );
                    }
                }
            }

            _ => {
                return fail(
                    graph,
                    format!(
                        "Expression Kind не соответствует Operation {}",
                        operation.source_node_id
                    ),
                );
            }
        }
    }

    // ---------------------------------------------------------------------
    // OPERATION DATA INPUTS
    // ---------------------------------------------------------------------

    for operation in &graph.operations {
        let mut input_pin_ids = HashSet::new();

        for input in &operation.data_inputs {
            if !input_pin_ids.insert(input.target_pin_id.as_str()) {
                return fail(
                    graph,
                    format!(
                        "Повторяющийся Data Input {} узла {}",
                        input.target_pin_id, operation.source_node_id
                    ),
                );
            }

            let Some(target_pin) = find_pin(operation, &input.target_pin_id) else {
                return fail(
                    graph,
                    format!(
                        "Data Input ссылается на отсутствующий пин {} узла {}",
                        input.target_pin_id, operation.source_node_id
                    ),
                );
            };

            if target_pin.direction != IrPinDirection::Input
                || target_pin.data_type == IrType::Execution
                || target_pin.data_type != input.data_type
            {
                return fail(
                    graph,
                    format!(
                        "Data Input {} не соответствует входному пину узла {}",
                        input.target_pin_id, operation.source_node_id
                    ),
                );
            }

            if let IrDataInputSource::Connection {
                source_node_id,
                source_pin_id,
            } = &input.source
            {
                let value_id = IrValueId {
                    graph_id: graph.id.clone(),
                    node_id: source_node_id.clone(),
                    pin_id: source_pin_id.clone(),
                };

                let Some(source_type) = value_types.get(&value_id) else {
                    return fail(
                        graph,
                        format!(
                            "Data Input {} ссылается на отсутствующее значение {} / {}",
                            input.target_pin_id, source_node_id, source_pin_id
                        ),
                    );
                };

                if *source_type != input.data_type {
                    return fail(
                        graph,
                        format!(
                            "Data Input {} получает несовместимый тип",
                            input.target_pin_id
                        ),
                    );
                }

                let has_edge = graph.edges.iter().any(|edge| {
                    edge.kind == IrEdgeKind::Data
                        && edge.from_node == *source_node_id
                        && edge.from_pin == *source_pin_id
                        && edge.to_node == operation.source_node_id
                        && edge.to_pin == input.target_pin_id
                });

                if !has_edge {
                    return fail(
                        graph,
                        format!(
                            "Data Input {} не имеет соответствующего Data Edge",
                            input.target_pin_id
                        ),
                    );
                }
            }
        }

        for pin in &operation.pins {
            if pin.direction == IrPinDirection::Input
                && pin.data_type != IrType::Execution
                && !input_pin_ids.contains(pin.id.as_str())
            {
                return fail(
                    graph,
                    format!(
                        "Не представлен Data Input для пина {} узла {}",
                        pin.id, operation.source_node_id
                    ),
                );
            }
        }
    }

    // ---------------------------------------------------------------------
    // CONTROL FLOW BLOCK DEFINITIONS
    // ---------------------------------------------------------------------

    let mut block_ids = HashSet::<IrBlockId>::new();
    let mut blocks_by_node = HashMap::<String, &super::ir::IrBasicBlock>::new();

    for block in &graph.control_flow.blocks {
        if block.id.graph_id != graph.id {
            return fail(
                graph,
                format!(
                    "Basic Block {} принадлежит другому Graph ID",
                    block.id.node_id
                ),
            );
        }

        if !block_ids.insert(block.id.clone()) {
            return fail(
                graph,
                format!("Повторяющийся Basic Block {}", block.id.node_id),
            );
        }

        if blocks_by_node
            .insert(block.id.node_id.clone(), block)
            .is_some()
        {
            return fail(
                graph,
                format!("Дублируется Basic Block узла {}", block.id.node_id),
            );
        }

        let Some(operation) = operations_by_node.get(&block.id.node_id) else {
            return fail(
                graph,
                format!(
                    "Basic Block ссылается на отсутствующую Operation {}",
                    block.id.node_id
                ),
            );
        };

        if operation.id != block.operation_id {
            return fail(
                graph,
                format!(
                    "Basic Block {} связан с неправильной Operation ID",
                    block.id.node_id
                ),
            );
        }
    }

    if blocks_by_node.len() != operations_by_node.len() {
        return fail(
            graph,
            "Количество Basic Blocks не совпадает с количеством Operations",
        );
    }

    // ---------------------------------------------------------------------
    // CONTROL FLOW ENTRY POINTS
    // ---------------------------------------------------------------------

    let mut actual_entries = HashSet::new();

    for entry in &graph.control_flow.entry_blocks {
        if !actual_entries.insert(entry.clone()) {
            return fail(
                graph,
                format!("Повторяющийся Entry Block {}", entry.node_id),
            );
        }

        if !block_ids.contains(entry) {
            return fail(
                graph,
                format!("Entry Block {} отсутствует в CFG", entry.node_id),
            );
        }
    }

    let expected_entries = graph
        .operations
        .iter()
        .filter_map(|operation| {
            let is_entry = matches!(
                (&operation.opcode, &graph.kind),
                (IrOpcode::Event { .. }, IrGraphKind::Event)
                    | (IrOpcode::Entry, IrGraphKind::Function { .. })
            );

            is_entry.then(|| IrBlockId {
                graph_id: graph.id.clone(),
                node_id: operation.source_node_id.clone(),
            })
        })
        .collect::<HashSet<_>>();

    if actual_entries != expected_entries {
        return fail(
            graph,
            "Entry Blocks не соответствуют Event/Function Entry Operations",
        );
    }

    // ---------------------------------------------------------------------
    // CONTROL FLOW TERMINATORS
    // ---------------------------------------------------------------------

    for block in &graph.control_flow.blocks {
        let operation = operations_by_node
            .get(&block.id.node_id)
            .expect("Basic Block operation was validated above");

        let outgoing = graph
            .edges
            .iter()
            .filter(|edge| {
                edge.kind == IrEdgeKind::Execution && edge.from_node == operation.source_node_id
            })
            .collect::<Vec<_>>();

        match (&operation.opcode, &block.terminator) {
            (IrOpcode::Return, IrTerminator::Return) => {
                if !outgoing.is_empty() {
                    return fail(
                        graph,
                        format!(
                            "Return Node {} не должен иметь Exec Outputs",
                            operation.source_node_id
                        ),
                    );
                }
            }

            (
                IrOpcode::Branch,
                IrTerminator::Branch {
                    condition,
                    then_target,
                    else_target,
                },
            ) => {
                validate_branch_condition(graph, operation, condition, &value_types)?;

                let mut target_pin_ids = HashSet::new();
                let mut target_count = 0usize;

                if let Some(target) = then_target {
                    validate_block_target(graph, operation, target, &block_ids, Some("true"))?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Branch повторно использует Exec Output");
                    }

                    target_count += 1;
                }

                if let Some(target) = else_target {
                    validate_block_target(graph, operation, target, &block_ids, Some("false"))?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Branch повторно использует Exec Output");
                    }

                    target_count += 1;
                }

                if target_count != outgoing.len() {
                    return fail(
                        graph,
                        format!(
                            "Branch {} потерял или дублировал Exec Edge",
                            operation.source_node_id
                        ),
                    );
                }
            }

            (IrOpcode::ArrayForEach, IrTerminator::ForEach { body_target, completed_target })
            | (IrOpcode::ArrayForEachWithBreak, IrTerminator::ForEachWithBreak { body_target, completed_target })
            | (IrOpcode::ForLoop, IrTerminator::ForLoop { body_target, completed_target }) => {
                let mut target_pin_ids = HashSet::new();
                let mut target_count = 0usize;
                for (target, expected_name) in [(body_target.as_ref(), "Loop Body"), (completed_target.as_ref(), "Completed")] {
                    if let Some(target) = target {
                        validate_block_target(graph, operation, target, &block_ids, Some(expected_name))?;
                        if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                            return fail(graph, "Loop повторно использует Exec Output");
                        }
                        target_count += 1;
                    }
                }
                if target_count != outgoing.len() {
                    return fail(graph, format!("Loop {} потерял или дублировал Exec Edge", operation.source_node_id));
                }
            }
            (IrOpcode::LoopBreak, IrTerminator::LoopBreak) | (IrOpcode::LoopContinue, IrTerminator::LoopContinue) => {
                if !outgoing.is_empty() { return fail(graph, format!("Loop Control {} не должен иметь Exec Outputs", operation.source_node_id)); }
            }
            (IrOpcode::Sequence, IrTerminator::Sequence { targets }) => {
                if targets.len() != outgoing.len() {
                    return fail(
                        graph,
                        format!(
                            "Sequence {} потерял или дублировал Exec Edge",
                            operation.source_node_id
                        ),
                    );
                }

                let mut previous_pin_index = None;
                let mut target_pin_ids = HashSet::new();

                for target in targets {
                    let pin_index =
                        validate_block_target(graph, operation, target, &block_ids, None)?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Sequence повторно использует Exec Output");
                    }

                    if let Some(previous) = previous_pin_index {
                        if pin_index <= previous {
                            return fail(
                                graph,
                                format!(
                                    "Sequence {} нарушил порядок Exec Outputs",
                                    operation.source_node_id
                                ),
                            );
                        }
                    }

                    previous_pin_index = Some(pin_index);
                }
            }

            (_, IrTerminator::Jump { target }) => {
                if matches!(
                    operation.opcode,
                    IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
                        | IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak | IrOpcode::ForLoop
                        | IrOpcode::LoopBreak | IrOpcode::LoopContinue
                ) {
                    return fail(
                        graph,
                        format!(
                            "Узел {} имеет неправильный Jump Terminator",
                            operation.source_node_id
                        ),
                    );
                }

                validate_block_target(graph, operation, target, &block_ids, None)?;

                if outgoing.len() != 1 {
                    return fail(
                        graph,
                        format!(
                            "Jump узла {} должен соответствовать одному Exec Edge",
                            operation.source_node_id
                        ),
                    );
                }
            }

            (_, IrTerminator::Dispatch { targets }) => {
                if matches!(
                    operation.opcode,
                    IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
                        | IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak | IrOpcode::ForLoop
                        | IrOpcode::LoopBreak | IrOpcode::LoopContinue
                ) {
                    return fail(
                        graph,
                        format!(
                            "Узел {} имеет неправильный Dispatch Terminator",
                            operation.source_node_id
                        ),
                    );
                }

                if targets.len() < 2 || targets.len() != outgoing.len() {
                    return fail(
                        graph,
                        format!(
                            "Dispatch узла {} должен сохранять все несколько Exec Outputs",
                            operation.source_node_id
                        ),
                    );
                }

                let mut target_pin_ids = HashSet::new();

                for target in targets {
                    validate_block_target(graph, operation, target, &block_ids, None)?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Dispatch повторно использует Exec Output");
                    }
                }
            }

            (_, IrTerminator::Exit) => {
                if matches!(
                    operation.opcode,
                    IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
                        | IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak | IrOpcode::ForLoop
                        | IrOpcode::LoopBreak | IrOpcode::LoopContinue
                ) {
                    return fail(
                        graph,
                        format!(
                            "Узел {} имеет неправильный Exit Terminator",
                            operation.source_node_id
                        ),
                    );
                }

                if !outgoing.is_empty() {
                    return fail(
                        graph,
                        format!(
                            "Exit узла {} содержит неподключённые CFG переходы",
                            operation.source_node_id
                        ),
                    );
                }
            }

            _ => {
                return fail(
                    graph,
                    format!(
                        "Terminator узла {} не соответствует его Opcode",
                        operation.source_node_id
                    ),
                );
            }
        }
    }

    // Граф прошёл проверку всех внутренних ссылок и типов.
    let _ = expressions_by_id;

    Ok(())
}

// ============================================================================
// COMPLETE VISUAL IR VALIDATION
// ============================================================================

fn fail_project<T>(message: impl Into<String>) -> Result<T, String> {
    Err(format!("Visual IR Validation: {}", message.into()))
}

/// Проверяет сигнатуру функции.
///
/// Параметры и результаты:
/// - не могут быть Exec;
/// - должны иметь правильное направление;
/// - не должны иметь повторяющиеся ID;
/// - не должны иметь повторяющиеся имена.
fn validate_ir_signature_pins(
    pins: &[IrPin],
    expected_direction: IrPinDirection,
    context: &str,
) -> Result<(), String> {
    let mut ids = HashSet::new();
    let mut names = HashSet::new();

    for pin in pins {
        if pin.id.trim().is_empty() {
            return fail_project(format!("{context}: обнаружен пустой Pin ID"));
        }

        if !ids.insert(pin.id.as_str()) {
            return fail_project(format!("{context}: повторяющийся Pin ID {}", pin.id));
        }

        if pin.name.trim().is_empty() {
            return fail_project(format!("{context}: обнаружено пустое имя параметра"));
        }

        if !names.insert(pin.name.to_ascii_lowercase()) {
            return fail_project(format!(
                "{context}: повторяющееся имя параметра {}",
                pin.name
            ));
        }

        if pin.direction != expected_direction {
            return fail_project(format!(
                "{context}: неправильное направление пина {}",
                pin.name
            ));
        }

        if pin.data_type == IrType::Execution {
            return fail_project(format!(
                "{context}: Exec не может быть параметром Pawn-функции"
            ));
        }
    }

    Ok(())
}

/// Проверяет ABI внешней Pawn Function из Include.
///
/// In -> Input Data Pins -> Then -> ReturnValue / ref-out.
fn validate_ir_external_function_call_layout(operation: &IrOperation) -> Result<(), String> {
    let pins = &operation.pins;

    let Some(first) = pins.first() else {
        return Err(format!(
            "External Function {} не содержит In",
            operation.title
        ));
    };

    if first.name != "In"
        || first.data_type != IrType::Execution
        || first.direction != IrPinDirection::Input
    {
        return Err(format!(
            "External Function {} имеет неправильный Exec In",
            operation.title
        ));
    }

    let mut then_index = None;

    for (index, pin) in pins.iter().enumerate().skip(1) {
        if pin.data_type == IrType::Execution && pin.direction == IrPinDirection::Output {
            if then_index.replace(index).is_some() {
                return Err(format!(
                    "External Function {} содержит несколько Then",
                    operation.title
                ));
            }
        }
    }

    let then_index = then_index
        .ok_or_else(|| format!("External Function {} не содержит Then", operation.title))?;

    if pins[then_index].name != "Then" {
        return Err(format!(
            "External Function {} имеет неправильное имя Exec Output",
            operation.title
        ));
    }

    let mut names = HashSet::<String>::new();

    let mut output_pins = Vec::new();

    for (index, pin) in pins.iter().enumerate().skip(1) {
        if index == then_index {
            continue;
        }

        if pin.data_type == IrType::Execution {
            return Err(format!(
                "External Function {} содержит дополнительный Exec Pin",
                operation.title
            ));
        }

        let expected_direction = if index < then_index {
            IrPinDirection::Input
        } else {
            IrPinDirection::Output
        };

        if pin.direction != expected_direction {
            return Err(format!(
                "External Function {} содержит неправильное направление Pin {}",
                operation.title, pin.name
            ));
        }

        if !names.insert(pin.name.to_ascii_lowercase()) {
            return Err(format!(
                "External Function {} содержит повторяющийся Pin {}",
                operation.title, pin.name
            ));
        }

        if pin.direction == IrPinDirection::Output {
            output_pins.push(pin);
        }
    }

    if let Some(return_pin) = output_pins.first() {
        if return_pin.name != "ReturnValue" {
            return Err(format!(
                "External Function {} должна начинать Output Pins с ReturnValue",
                operation.title
            ));
        }

        if matches!(
            return_pin.data_type,
            IrType::String
                | IrType::Vector3
                | IrType::Vector2
                | IrType::Rotator
                | IrType::Transform
        ) {
            return Err(format!(
                "External Function {} имеет недопустимый массивный ReturnValue",
                operation.title
            ));
        }
    }

    Ok(())
}

/// Проверяет полный порядок и типы пинов операции.
///
/// Pin ID намеренно не сравнивается с ID пина определения функции:
/// у каждого Function Call собственные ID.
fn validate_ir_operation_pin_contract(
    operation: &IrOperation,
    expected: &[(String, IrType, IrPinDirection)],
) -> Result<(), String> {
    if operation.pins.len() != expected.len() {
        return Err(format!(
            "Visual IR Validation: узел {} содержит {} пинов вместо {}",
            operation.source_node_id,
            operation.pins.len(),
            expected.len()
        ));
    }

    for (index, (actual, (name, data_type, direction))) in
        operation.pins.iter().zip(expected.iter()).enumerate()
    {
        if !actual.name.eq_ignore_ascii_case(name)
            || actual.data_type != *data_type
            || actual.direction != *direction
        {
            return Err(format!(
                "Visual IR Validation: неправильный пин {} узла {} (позиция {})",
                actual.name, operation.source_node_id, index
            ));
        }
    }

    Ok(())
}

/// Добавляет параметры определения функции в контракт пинов узла.
fn append_ir_signature_contract(
    expected: &mut Vec<(String, IrType, IrPinDirection)>,
    pins: &[IrPin],
    direction: IrPinDirection,
) {
    for pin in pins {
        expected.push((pin.name.clone(), pin.data_type, direction));
    }
}

/// Проверяет структуру Event Operation.
fn validate_ir_event_layout(operation: &IrOperation) -> Result<(), String> {
    let Some(exec_pin) = operation.pins.first() else {
        return Err(format!(
            "Visual IR Validation: Event {} не содержит Exec Output",
            operation.source_node_id
        ));
    };

    if !exec_pin.name.eq_ignore_ascii_case("Then")
        || exec_pin.data_type != IrType::Execution
        || exec_pin.direction != IrPinDirection::Output
    {
        return Err(format!(
            "Visual IR Validation: Event {} имеет неправильный Exec Output",
            operation.source_node_id
        ));
    }

    for pin in operation.pins.iter().skip(1) {
        if pin.direction != IrPinDirection::Output || pin.data_type == IrType::Execution {
            return Err(format!(
                "Visual IR Validation: неправильный параметр Event {}",
                operation.source_node_id
            ));
        }
    }

    Ok(())
}

/// Проверяет полную целостность VisualIr.
///
/// Включает:
/// - связи между функциями и Function Graph;
/// - уникальность функций и переменных;
/// - владение локальными переменными;
/// - доступ к глобальным и локальным переменным;
/// - Function Call и его сигнатуру;
/// - Entry и Return;
/// - Source Map.
///
/// Также самостоятельно запускает проверку каждого графа,
/// поэтому функцию можно использовать как публичную границу
/// доверия перед запуском Backend.
pub fn validate_visual_ir(ir: &VisualIr, source_map: &SourceMap) -> Result<(), String> {
    if ir.source_version != 1 {
        return fail_project(format!(
            "неподдерживаемая версия Visual IR {}",
            ir.source_version
        ));
    }

    if ir.project_name.trim().is_empty() {
        return fail_project("имя проекта не может быть пустым");
    }

    // ---------------------------------------------------------------------
    // INDIVIDUAL GRAPH VALIDATION
    // ---------------------------------------------------------------------

    for graph in &ir.graphs {
        validate_ir_graph(graph)?;
    }

    // ---------------------------------------------------------------------
    // BLUEPRINT STRUCT DEFINITIONS
    // ---------------------------------------------------------------------

    let mut struct_ids = HashSet::<String>::new();
    let mut global_symbol_names = HashSet::<String>::new();

    for structure in &ir.structs {
        if structure.id.trim().is_empty() || structure.name.trim().is_empty() {
            return fail_project("Blueprint Struct содержит пустой ID или имя");
        }

        // Пустой enum не даёт полезного Pawn ABI и ломает адресацию полей.
        if structure.fields.is_empty() {
            return fail_project(format!(
                "Blueprint Struct {} должен содержать хотя бы одно поле",
                structure.name
            ));
        }

        if !struct_ids.insert(structure.id.clone()) {
            return fail_project(format!(
                "повторяющийся Blueprint Struct ID {}",
                structure.id
            ));
        }

        if !global_symbol_names.insert(structure.name.to_ascii_lowercase()) {
            return fail_project(format!(
                "имя Blueprint Struct {} конфликтует с другим глобальным символом",
                structure.name
            ));
        }

        let mut field_ids = HashSet::<&str>::new();
        let mut field_names = HashSet::<String>::new();

        for field in &structure.fields {
            if field.id.trim().is_empty() || field.name.trim().is_empty() {
                return fail_project(format!(
                    "Blueprint Struct {} содержит поле без ID или имени",
                    structure.name
                ));
            }

            if !field_ids.insert(field.id.as_str()) {
                return fail_project(format!(
                    "Blueprint Struct {} содержит повторяющийся Field ID {}",
                    structure.name, field.id
                ));
            }

            if !field_names.insert(field.name.to_ascii_lowercase()) {
                return fail_project(format!(
                    "Blueprint Struct {} содержит повторяющееся поле {}",
                    structure.name, field.name
                ));
            }

            if field.data_type == IrType::Execution {
                return fail_project(format!(
                    "Поле {} Blueprint Struct {} не может иметь тип Execution",
                    field.name, structure.name
                ));
            }
        }
    }

    // ---------------------------------------------------------------------
    // STRUCTURE HANDLE IDENTITY IN TYPED IR
    // ---------------------------------------------------------------------

    // Повторная проверка нужна, поскольку IR может поступить не только из JSON Lowering.
    for graph in &ir.graphs {
        for operation in &graph.operations {
            for pin in &operation.pins {
                match (pin.container_kind, pin.structure_id.as_deref()) {
                    (Some(crate::visual::model::PinContainerKind::Structure), Some(structure_id)) => {
                        if !struct_ids.contains(structure_id) {
                            return fail_project(format!(
                                "Structure Handle {} узла {} ссылается на неизвестную Blueprint Struct {}",
                                pin.name, operation.source_node_id, structure_id
                            ));
                        }
                    }
                    (Some(crate::visual::model::PinContainerKind::Structure), None) => {
                        return fail_project(format!(
                            "Structure Handle {} узла {} не содержит structureId",
                            pin.name, operation.source_node_id
                        ));
                    }
                    (Some(crate::visual::model::PinContainerKind::Array), Some(_)) => {
                        return fail_project(format!(
                            "Array Pin {} узла {} не должен содержать structureId",
                            pin.name, operation.source_node_id
                        ));
                    }
                    (None, Some(_)) => {
                        return fail_project(format!(
                            "Scalar Pin {} узла {} не должен содержать structureId",
                            pin.name, operation.source_node_id
                        ));
                    }
                    _ => {}
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // GLOBAL VARIABLES
    // ---------------------------------------------------------------------

    let mut variables_by_id = HashMap::<String, (&IrVariable, Option<String>)>::new();

    for variable in &ir.globals {
        if variable.id.trim().is_empty() || variable.name.trim().is_empty() {
            return fail_project("глобальная переменная содержит пустой ID или имя");
        }

        if variable.scope != IrVariableScope::Global || variable.owner_function_id.is_some() {
            return fail_project(format!(
                "глобальная переменная {} имеет неправильное владение",
                variable.name
            ));
        }

        if variable.data_type == IrType::Execution {
            return fail_project(format!(
                "переменная {} не может иметь тип Execution",
                variable.name
            ));
        }

        if let Some(structure_id) = variable.structure_id.as_deref() {
            if !struct_ids.contains(structure_id) {
                return fail_project(format!(
                    "переменная {} ссылается на неизвестную Blueprint Struct {}",
                    variable.name, structure_id
                ));
            }
            if variable.array_capacity.is_some_and(|capacity| capacity == 0 || capacity > 4096)
                || !variable.array_default_values.is_empty()
                || variable.default_value.is_some()
            {
                return fail_project(format!(
                    "Structure Variable {} содержит недопустимую Capacity или конфликтующие defaults",
                    variable.name
                ));
            }
        }

        if !global_symbol_names.insert(variable.name.to_ascii_lowercase()) {
            return fail_project(format!(
                "повторяющееся имя глобального символа {}",
                variable.name
            ));
        }

        if variables_by_id
            .insert(variable.id.clone(), (variable, None))
            .is_some()
        {
            return fail_project(format!("повторяющийся Variable ID {}", variable.id));
        }
    }

    // ---------------------------------------------------------------------
    // FUNCTION DEFINITIONS
    // ---------------------------------------------------------------------

    let mut functions_by_id = HashMap::<String, &IrFunction>::new();

    for function in &ir.functions {
        if function.id.trim().is_empty() || function.name.trim().is_empty() {
            return fail_project("Function содержит пустой ID или имя");
        }

        if !global_symbol_names.insert(function.name.to_ascii_lowercase()) {
            return fail_project(format!(
                "имя функции {} конфликтует с другим глобальным символом",
                function.name
            ));
        }

        if functions_by_id
            .insert(function.id.clone(), function)
            .is_some()
        {
            return fail_project(format!("повторяющийся Function ID {}", function.id));
        }

        validate_ir_signature_pins(
            &function.inputs,
            IrPinDirection::Input,
            &format!("Function {} Inputs", function.name),
        )?;

        validate_ir_signature_pins(
            &function.outputs,
            IrPinDirection::Output,
            &format!("Function {} Outputs", function.name),
        )?;

        if function.pure && function.outputs.is_empty() {
            return fail_project(format!(
                "Pure Function {} не содержит Output Pins",
                function.name
            ));
        }

        // -----------------------------------------------------------------
        // LOCAL VARIABLES
        // -----------------------------------------------------------------

        let mut local_names = HashSet::<String>::new();

        for pin in &function.inputs {
            local_names.insert(pin.name.to_ascii_lowercase());
        }

        // outputs[0] — возвращаемое значение.
        // Остальные outputs — ref/out параметры.
        for pin in function.outputs.iter().skip(1) {
            if !local_names.insert(pin.name.to_ascii_lowercase()) {
                return fail_project(format!(
                    "Function {} содержит конфликт параметров {}",
                    function.name, pin.name
                ));
            }
        }

        for variable in &function.local_variables {
            if variable.id.trim().is_empty() || variable.name.trim().is_empty() {
                return fail_project(format!(
                    "Function {} содержит локальную переменную без ID или имени",
                    function.name
                ));
            }

            if variable.scope != IrVariableScope::Local {
                return fail_project(format!(
                    "Variable {} внутри Function {} должна быть Local",
                    variable.name, function.name
                ));
            }

            if variable.data_type == IrType::Execution {
                return fail_project(format!(
                    "локальная переменная {} не может иметь тип Execution",
                    variable.name
                ));
            }

            if let Some(structure_id) = variable.structure_id.as_deref() {
                if !struct_ids.contains(structure_id) {
                    return fail_project(format!(
                        "локальная переменная {} ссылается на неизвестную Blueprint Struct {}",
                        variable.name, structure_id
                    ));
                }
                if variable.array_capacity.is_some_and(|capacity| capacity == 0 || capacity > 4096)
                    || !variable.array_default_values.is_empty()
                    || variable.default_value.is_some()
                {
                    return fail_project(format!(
                        "Structure Variable {} содержит недопустимую Capacity или конфликтующие defaults",
                        variable.name
                    ));
                }
            }

            if variable
                .owner_function_id
                .as_deref()
                .is_some_and(|owner| owner != function.id)
            {
                return fail_project(format!(
                    "локальная переменная {} принадлежит другой функции",
                    variable.name
                ));
            }

            if !local_names.insert(variable.name.to_ascii_lowercase()) {
                return fail_project(format!(
                    "Function {} содержит конфликт локального символа {}",
                    function.name, variable.name
                ));
            }

            if variables_by_id
                .insert(variable.id.clone(), (variable, Some(function.id.clone())))
                .is_some()
            {
                return fail_project(format!("повторяющийся Variable ID {}", variable.id));
            }
        }
    }

    // ---------------------------------------------------------------------
    // GRAPH IDENTITY AND FUNCTION OWNERSHIP
    // ---------------------------------------------------------------------

    if ir.graphs.len() != ir.functions.len() + 1 {
        return fail_project(format!(
            "ожидалось {} графов, получено {}",
            ir.functions.len() + 1,
            ir.graphs.len()
        ));
    }

    let mut graph_ids = HashSet::new();
    let mut event_graph_count = 0usize;

    let mut function_graphs = HashMap::<String, &IrGraph>::new();

    for graph in &ir.graphs {
        if !graph_ids.insert(graph.id.as_str()) {
            return fail_project(format!("повторяющийся Graph ID {}", graph.id));
        }

        match &graph.kind {
            IrGraphKind::Event => {
                if graph.id != "eventGraph" {
                    return fail_project(format!("Event Graph имеет неправильный ID {}", graph.id));
                }

                event_graph_count += 1;
            }

            IrGraphKind::Function { function_id } => {
                let Some(function) = functions_by_id.get(function_id) else {
                    return fail_project(format!(
                        "Function Graph ссылается на отсутствующую функцию {}",
                        function_id
                    ));
                };

                let expected_graph_id = format!("function:{}", function.id);

                if graph.id != expected_graph_id {
                    return fail_project(format!(
                        "Function Graph {} имеет неправильный ID; ожидался {}",
                        graph.id, expected_graph_id
                    ));
                }

                if function_graphs.insert(function_id.clone(), graph).is_some() {
                    return fail_project(format!(
                        "для функции {} существует несколько графов",
                        function_id
                    ));
                }
            }
        }
    }

    if event_graph_count != 1 {
        return fail_project(format!(
            "должен существовать ровно один Event Graph, найдено {}",
            event_graph_count
        ));
    }

    if function_graphs.len() != ir.functions.len() {
        return fail_project("не все функции имеют соответствующий Function Graph");
    }

    // ---------------------------------------------------------------------
    // CROSS-GRAPH OPERATION REFERENCES
    // ---------------------------------------------------------------------

    for graph in &ir.graphs {
        let current_function_id = match &graph.kind {
            IrGraphKind::Event => None,

            IrGraphKind::Function { function_id } => Some(function_id.as_str()),
        };

        let current_function =
            current_function_id.and_then(|function_id| functions_by_id.get(function_id).copied());

        for operation in &graph.operations {
            // ---------------------------------------------------------
            // PURE FUNCTION SEMANTIC VALIDATION
            // ---------------------------------------------------------

            if current_function.is_some_and(|function| function.pure) {
                match &operation.opcode {
                    // Управляющий поток не нарушает Pure-контракт:
                    // Branch выбирает чистую ветвь, Sequence задаёт её порядок.
                    // Проверки side effects выполняются отдельно ниже и в межграфовом анализе.
                    IrOpcode::Entry | IrOpcode::Return | IrOpcode::Branch | IrOpcode::Sequence => {}

                    // Pure разрешает вызовы только других Pure.
                    IrOpcode::FunctionCall { function_id, .. } => {
                        let target_id = function_id
                            .as_deref()
                            .or(operation.function_id.as_deref())
                            .ok_or_else(|| {
                                format!(
                                    "Pure Function {} содержит Function Call без ID",
                                    current_function
                                        .map(|function| function.name.as_str())
                                        .unwrap_or("<unknown>")
                                )
                            })?;

                        let target = functions_by_id.get(target_id).copied().ok_or_else(|| {
                            format!("Pure Function вызывает неизвестную функцию {}", target_id)
                        })?;

                        if !target.pure {
                            return fail_project(format!(
                                "Pure Function {} не может вызвать Impure Function {}",
                                current_function
                                    .map(|function| function.name.as_str())
                                    .unwrap_or("<unknown>"),
                                target.name
                            ));
                        }
                    }

                    // Native Call пока не имеет Pure-контракта.
                    IrOpcode::NativeCall { .. } => {
                        return fail_project(format!(
                            "Pure Function {} не может содержать Native Call {}",
                            current_function
                                .map(|function| function.name.as_str())
                                .unwrap_or("<unknown>"),
                            operation.title
                        ));
                    }

                    // Остальные операции не должны содержать Exec Pins.
                    _ => {
                        let has_execution_pin = operation
                            .pins
                            .iter()
                            .any(|pin| pin.data_type == IrType::Execution);

                        if has_execution_pin {
                            return fail_project(format!(
                                "Pure Function {} содержит исполнительную операцию {}",
                                current_function
                                    .map(|function| function.name.as_str())
                                    .unwrap_or("<unknown>"),
                                operation.title
                            ));
                        }
                    }
                }
            }

            let is_function_call = matches!(&operation.opcode, IrOpcode::FunctionCall { .. });

            // Array operations также несут Variable ID: он связывает узел
            // с bounded storage, типом элемента и областью видимости массива.
            let is_struct_operation = matches!(&operation.opcode, IrOpcode::Custom { kind } if kind == "struct_get" || kind == "struct_set" || kind == "struct_make" || kind == "struct_break");
            let is_variable_operation = is_struct_operation || matches!(
                &operation.opcode,
                IrOpcode::GetVariable
                    | IrOpcode::SetVariable
                    | IrOpcode::ArrayAdd
                    | IrOpcode::ArrayRemoveAt
                    | IrOpcode::ArrayClear
                    | IrOpcode::ArrayLength
                    | IrOpcode::ArrayIsValidIndex
                    | IrOpcode::ArrayContains
                    | IrOpcode::ArrayGet
                    | IrOpcode::ArraySet
                    | IrOpcode::ArrayAddUnique
                    | IrOpcode::ArrayRandomIndex
                    | IrOpcode::ArrayInsert
                    | IrOpcode::ArraySwap
                    | IrOpcode::ArrayReverse
                    | IrOpcode::ArrayFindIndex
                    | IrOpcode::ArrayRemoveValue
                    | IrOpcode::ArrayShuffle
                    | IrOpcode::ArrayForEach
                    | IrOpcode::ArrayForEachWithBreak
                    | IrOpcode::ForLoop
            );

            if !is_function_call && operation.function_id.is_some() {
                return fail_project(format!(
                    "узел {} содержит лишний Function ID",
                    operation.source_node_id
                ));
            }

            if !is_variable_operation && operation.variable_id.is_some() {
                return fail_project(format!(
                    "узел {} содержит лишний Variable ID",
                    operation.source_node_id
                ));
            }

            match &operation.opcode {
                // ---------------------------------------------------------
                // EVENT
                // ---------------------------------------------------------
                IrOpcode::Event { kind } => {
                    if current_function_id.is_some() {
                        return fail_project(format!(
                            "Event {} находится внутри Function Graph",
                            operation.source_node_id
                        ));
                    }

                    if !kind.starts_with("event_") {
                        return fail_project(format!("неправильный Event Kind {}", kind));
                    }

                    validate_ir_event_layout(operation)?;
                }

                // ---------------------------------------------------------
                // ENTRY
                // ---------------------------------------------------------
                IrOpcode::Entry => {
                    let Some(function_id) = current_function_id else {
                        return fail_project(format!(
                            "Entry {} не может находиться в Event Graph",
                            operation.source_node_id
                        ));
                    };

                    let function = functions_by_id
                        .get(function_id)
                        .copied()
                        .expect("Function Graph ownership was validated");

                    let mut expected = vec![(
                        "Then".to_string(),
                        IrType::Execution,
                        IrPinDirection::Output,
                    )];

                    append_ir_signature_contract(
                        &mut expected,
                        &function.inputs,
                        IrPinDirection::Output,
                    );

                    validate_ir_operation_pin_contract(operation, &expected)?;
                }

                // ---------------------------------------------------------
                // RETURN
                // ---------------------------------------------------------
                IrOpcode::Return => {
                    let mut expected =
                        vec![("In".to_string(), IrType::Execution, IrPinDirection::Input)];

                    if let Some(function_id) = current_function_id {
                        let function = functions_by_id
                            .get(function_id)
                            .copied()
                            .expect("Function Graph ownership was validated");

                        append_ir_signature_contract(
                            &mut expected,
                            &function.outputs,
                            IrPinDirection::Input,
                        );
                    }

                    validate_ir_operation_pin_contract(operation, &expected)?;
                }

                // ---------------------------------------------------------
                // VARIABLES
                // ---------------------------------------------------------
                IrOpcode::GetVariable | IrOpcode::SetVariable => {
                    let Some(variable_id) = operation.variable_id.as_ref() else {
                        return fail_project(format!(
                            "узел {} не содержит Variable ID",
                            operation.source_node_id
                        ));
                    };

                    let Some((variable, owner_function_id)) = variables_by_id.get(variable_id)
                    else {
                        return fail_project(format!(
                            "узел {} ссылается на неизвестную переменную {}",
                            operation.source_node_id, variable_id
                        ));
                    };

                    if owner_function_id
                        .as_deref()
                        .is_some_and(|owner| Some(owner) != current_function_id)
                    {
                        return fail_project(format!(
                            "узел {} обращается к локальной переменной другой функции",
                            operation.source_node_id
                        ));
                    }

                    if matches!(&operation.opcode, IrOpcode::GetVariable) {
                        let expected = vec![(
                            variable.name.clone(),
                            variable.data_type,
                            IrPinDirection::Output,
                        )];

                        validate_ir_operation_pin_contract(operation, &expected)?;
                    } else {
                        let expected = vec![
                            ("In".to_string(), IrType::Execution, IrPinDirection::Input),
                            (
                                variable.name.clone(),
                                variable.data_type,
                                IrPinDirection::Input,
                            ),
                            (
                                "Then".to_string(),
                                IrType::Execution,
                                IrPinDirection::Output,
                            ),
                        ];

                        validate_ir_operation_pin_contract(operation, &expected)?;
                    }
                }

                IrOpcode::Custom { kind } if kind == "struct_get" || kind == "struct_set" || kind == "struct_make" || kind == "struct_break" => {
                    let variable_id = operation.variable_id.as_deref().ok_or_else(|| format!("Struct operation {} не содержит Variable ID", operation.source_node_id))?;
                    let (variable, owner_function_id) = variables_by_id.get(variable_id).ok_or_else(|| format!("Struct operation {} ссылается на неизвестную переменную {}", operation.source_node_id, variable_id))?;
                    if owner_function_id.as_deref().is_some_and(|owner| Some(owner) != current_function_id) { return fail_project(format!("Struct operation {} обращается к локальной переменной другой функции", operation.source_node_id)); }
                    let structure_id = variable.structure_id.as_deref().ok_or_else(|| format!("Переменная {} не является Structure Variable", variable.name))?;
                    let structure = ir.structs.iter().find(|structure| structure.id == structure_id).ok_or_else(|| format!("Не найдена структура {}", structure_id))?;

                    // Struct Array использует один и тот же индексный ABI во всех четырёх операциях.
                    // Scalar Structure не должен принимать Index, а массив обязан его содержать.
                    let index_pins = operation.pins.iter().filter(|pin| pin.name == "Index").collect::<Vec<_>>();
                    match variable.array_capacity {
                        Some(capacity) if (1..=4096).contains(&capacity) => {
                            if index_pins.len() != 1
                                || index_pins[0].direction != IrPinDirection::Input
                                || index_pins[0].data_type != IrType::Integer
                            {
                                return fail_project(format!(
                                    "Struct Array operation {} должен содержать ровно один Integer Input Index",
                                    operation.source_node_id
                                ));
                            }
                        }
                        Some(_) => return fail_project(format!("Struct Array {} имеет недопустимую Capacity", variable.name)),
                        None if !index_pins.is_empty() => {
                            return fail_project(format!(
                                "Scalar Struct operation {} не должен содержать Index",
                                operation.source_node_id
                            ));
                        }
                        None => {}
                    }

                    let pins_without_index = operation.pins.iter()
                        .filter(|pin| pin.name != "Index")
                        .collect::<Vec<_>>();
                    let mut seen_fields = HashSet::new();

                    if kind == "struct_get" || kind == "struct_set" {
                        let field_id = operation.pin_values.get("__structFieldId")
                            .filter(|id| !id.trim().is_empty())
                            .ok_or_else(|| format!("Struct operation {} не содержит Field ID", operation.source_node_id))?;
                        let field = structure.fields.iter().find(|field| &field.id == field_id)
                            .ok_or_else(|| format!("Struct operation {} ссылается на неизвестное поле {}", operation.source_node_id, field_id))?;

                        if kind == "struct_get" {
                            if pins_without_index.len() != 1
                                || pins_without_index[0].name != field.name
                                || pins_without_index[0].data_type != field.data_type
                                || pins_without_index[0].direction != IrPinDirection::Output
                            {
                                return fail_project(format!(
                                    "Struct Get {} должен иметь единственный Output pin поля {}",
                                    operation.source_node_id, field.name
                                ));
                            }
                        } else {
                            let expected = [
                                ("In", IrType::Execution, IrPinDirection::Input),
                                ("Value", field.data_type, IrPinDirection::Input),
                                ("Then", IrType::Execution, IrPinDirection::Output),
                            ];
                            if pins_without_index.len() != expected.len()
                                || !pins_without_index.iter().zip(expected.iter()).all(|(pin, expected)| {
                                    pin.name == expected.0
                                        && pin.data_type == expected.1
                                        && pin.direction == expected.2
                                })
                            {
                                return fail_project(format!(
                                    "Struct Set {} содержит неверный контракт Exec/Value pins",
                                    operation.source_node_id
                                ));
                            }
                        }
                    } else {
                        let expected_direction = if kind == "struct_break" {
                            IrPinDirection::Output
                        } else {
                            IrPinDirection::Input
                        };

                        for pin in pins_without_index.iter().filter(|pin| pin.data_type != IrType::Execution) {
                            let key = format!("__structFieldId:{}", pin.id);
                            let field_id = operation.pin_values.get(&key)
                                .filter(|id| !id.trim().is_empty())
                                .ok_or_else(|| format!(
                                    "Struct operation {}: pin {} не содержит Field ID",
                                    operation.source_node_id, pin.name
                                ))?;
                            let field = structure.fields.iter().find(|field| &field.id == field_id)
                                .ok_or_else(|| format!(
                                    "Struct operation {} ссылается на неизвестное поле {}",
                                    operation.source_node_id, field_id
                                ))?;

                            if pin.direction != expected_direction
                                || pin.name != field.name
                                || pin.data_type != field.data_type
                            {
                                return fail_project(format!(
                                    "Struct operation {}: pin {} не соответствует полю {}",
                                    operation.source_node_id, pin.name, field.name
                                ));
                            }
                            if !seen_fields.insert(field.id.clone()) {
                                return fail_project(format!(
                                    "Struct operation {} повторяет поле {}",
                                    operation.source_node_id, field.name
                                ));
                            }
                        }

                        if seen_fields.len() != structure.fields.len() {
                            return fail_project(format!(
                                "Struct operation {} содержит не все поля структуры {}",
                                operation.source_node_id, structure.name
                            ));
                        }

                        if kind == "struct_make" {
                            let mut expected = vec![
                                ("In".to_string(), IrType::Execution, IrPinDirection::Input),
                            ];
                            expected.extend(structure.fields.iter().map(|field| {
                                (field.name.clone(), field.data_type, IrPinDirection::Input)
                            }));
                            expected.push((
                                "Then".to_string(),
                                IrType::Execution,
                                IrPinDirection::Output,
                            ));

                            if pins_without_index.len() != expected.len()
                                || !pins_without_index.iter().zip(expected.iter()).all(|(pin, expected)| {
                                    pin.name == expected.0
                                        && pin.data_type == expected.1
                                        && pin.direction == expected.2
                                })
                            {
                                return fail_project(format!(
                                    "Make Struct {} содержит неверный контракт pins",
                                    operation.source_node_id
                                ));
                            }
                        } else if pins_without_index.iter().any(|pin| pin.data_type == IrType::Execution) {
                            return fail_project(format!(
                                "Break Struct {} не должен содержать Exec Pins",
                                operation.source_node_id
                            ));
                        }
                    }
                }


                // ---------------------------------------------------------
                // USER FUNCTION CALL
                // ---------------------------------------------------------
                IrOpcode::FunctionCall {
                    function_id,
                    symbol,
                } => {
                    let Some(function_id) = function_id.as_deref() else {
                        return fail_project(format!(
                            "Function Call {} не содержит Function ID",
                            operation.source_node_id
                        ));
                    };

                    if operation.function_id.as_deref() != Some(function_id) {
                        return fail_project(format!(
                            "Function Call {} содержит несогласованные Function ID",
                            operation.source_node_id
                        ));
                    }

                    let Some(function) = functions_by_id.get(function_id).copied() else {
                        return fail_project(format!(
                            "Function Call {} ссылается на неизвестную функцию {}",
                            operation.source_node_id, function_id
                        ));
                    };

                    if symbol != &function.name {
                        return fail_project(format!(
                            "Function Call {} содержит устаревшее имя функции: {}",
                            operation.source_node_id, symbol
                        ));
                    }

                    // Pure-вызов является Data Expression и не имеет Exec ABI.
                    // Impure-вызов остаётся Exec-узлом с In/Then вокруг сигнатуры.
                    let mut expected = Vec::with_capacity(
                        function.inputs.len()
                            + function.outputs.len()
                            + if function.pure { 0 } else { 2 },
                    );

                    if !function.pure {
                        expected.push((
                            "In".to_string(),
                            IrType::Execution,
                            IrPinDirection::Input,
                        ));
                    }

                    append_ir_signature_contract(
                        &mut expected,
                        &function.inputs,
                        IrPinDirection::Input,
                    );

                    if !function.pure {
                        expected.push((
                            "Then".to_string(),
                            IrType::Execution,
                            IrPinDirection::Output,
                        ));
                    }

                    append_ir_signature_contract(
                        &mut expected,
                        &function.outputs,
                        IrPinDirection::Output,
                    );

                    validate_ir_operation_pin_contract(operation, &expected)?;
                }

                IrOpcode::ExternalFunctionCall { symbol } => {
                    if symbol != &operation.title {
                        return fail_project(format!(
                            "External Function Call {} содержит несогласованное имя",
                            operation.source_node_id
                        ));
                    }

                    if operation.function_id.is_some() {
                        return fail_project(format!(
                            "External Function Call {} не должен иметь Function ID проекта",
                            operation.source_node_id
                        ));
                    }

                    validate_ir_external_function_call_layout(operation)?;
                }

                _ => {}
            }
        }
    }

    // ---------------------------------------------------------------------
    // SOURCE MAP INTEGRITY
    // ---------------------------------------------------------------------

    let mut operations_by_id = HashMap::<OperationId, (&IrGraph, &IrOperation)>::new();
    let source_origins = ir.graphs.iter()
        .flat_map(|graph| graph.operations.iter().map(move |operation| {
            (graph.id.clone(), operation.source_node_id.clone())
        }))
        .collect::<HashSet<_>>();

    for graph in &ir.graphs {
        for operation in &graph.operations {
            if operations_by_id.insert(operation.id.clone(), (graph, operation)).is_some() {
                return fail_project(format!(
                    "повторяющийся Operation ID {}",
                    operation.id.node_id
                ));
            }
            let Some(origin) = source_map.get(&operation.id) else {
                return fail_project(format!(
                    "для Operation {} отсутствует Source Map",
                    operation.source_node_id
                ));
            };
            let local = origin.graph_id == graph.id && origin.node_id == operation.source_node_id;
            let cloned = origin.graph_id != graph.id
                && (source_origins.contains(&(origin.graph_id.clone(), origin.node_id.clone()))
                    || source_map.contains_origin(&origin.graph_id, &origin.node_id));
            if !local && !cloned {
                return fail_project(format!(
                    "Source Map не соответствует Operation {} и не ссылается на реальный исходный узел",
                    operation.source_node_id
                ));
            }
        }
    }

    if source_map.len() != operations_by_id.len() {
        return fail_project(format!(
            "количество Source Map Entries ({}) не совпадает с количеством Operations ({})",
            source_map.len(),
            operations_by_id.len()
        ));
    }
    for (operation_id, origin) in source_map.iter() {
        let Some((graph, operation)) = operations_by_id.get(operation_id) else {
            return fail_project(format!(
                "Source Map содержит неизвестную Operation {}",
                operation_id.node_id
            ));
        };
        let local = origin.graph_id == graph.id && origin.node_id == operation.source_node_id;
        let cloned = origin.graph_id != graph.id
            && (source_origins.contains(&(origin.graph_id.clone(), origin.node_id.clone()))
                || source_map.contains_origin(&origin.graph_id, &origin.node_id));
        if !local && !cloned {
            return fail_project(format!(
                "Source Map содержит неизвестный Source Origin для {}",
                operation_id.node_id
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{validate_ir_graph, validate_visual_ir};

    use crate::visual::compiler::ir::{
        IrExpressionKind, IrExpressionOperand, IrOpcode, IrPin, IrPinDirection, IrTerminator, IrType, IrVariableScope,
    };

    use crate::visual::compiler::lowering::lower_visual_project_json;
    use crate::visual::compiler::source_map::SourceMap;

    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn validates_all_graphs_from_integration_fixture() {
        let lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        for graph in &lowered.ir.graphs {
            validate_ir_graph(graph).expect("Все графы fixture должны проходить IR Validation");
        }
    }

    #[test]
    fn rejects_blueprint_struct_name_conflicting_with_global_variable() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");
        lowered.ir.structs.push(crate::visual::compiler::ir::IrStruct {
            id: "struct_conflict".to_string(),
            name: lowered.ir.globals[0].name.clone(),
            fields: Vec::new(),
        });

        assert!(
            validate_visual_ir(&lowered.ir, &lowered.source_map).is_err(),
            "IR Validation должен запрещать конфликт Struct с глобальной переменной"
        );
    }

    #[test]
    fn rejects_duplicate_blueprint_struct_field_ids() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");
        lowered.ir.structs.push(crate::visual::compiler::ir::IrStruct {
            id: "struct_duplicate_fields".to_string(),
            name: "StructWithDuplicateFields".to_string(),
            fields: vec![
                crate::visual::compiler::ir::IrStructField {
                    id: "field_same".to_string(),
                    name: "First".to_string(),
                    data_type: IrType::Integer,
                },
                crate::visual::compiler::ir::IrStructField {
                    id: "field_same".to_string(),
                    name: "Second".to_string(),
                    data_type: IrType::Float,
                },
            ],
        });

        assert!(
            validate_visual_ir(&lowered.ir, &lowered.source_map).is_err(),
            "IR Validation должен запрещать повторяющиеся Struct Field ID"
        );
    }

    #[test]
    fn rejects_ir_structure_variable_with_unknown_struct_reference() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");
        let mut variable = lowered.ir.globals[0].clone();
        variable.id = "var_struct_reference".to_string();
        variable.name = "struct_reference".to_string();
        variable.default_value = None;
        variable.array_capacity = None;
        variable.array_default_values.clear();
        variable.structure_id = Some("struct_missing".to_string());
        lowered.ir.globals.push(variable);
        let error = validate_visual_ir(&lowered.ir, &lowered.source_map).unwrap_err();
        assert!(error.contains("неизвестную Blueprint Struct"));
    }

    #[test]
    fn rejects_function_entry_parameter_owned_by_another_function() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| graph.id.starts_with("function:"))
            .expect("Fixture должен содержать Function Graph");

        let expression = graph
            .expressions
            .expressions
            .iter_mut()
            .find(|expression| matches!(&expression.kind, IrExpressionKind::EntryParameter { .. }))
            .expect("Fixture должен содержать EntryParameter");

        let IrExpressionKind::EntryParameter { function_id, .. } = &mut expression.kind else {
            unreachable!();
        };

        *function_id = "__foreign_function__".to_string();

        assert!(
            validate_ir_graph(graph).is_err(),
            "IR Validation должен запрещать использование Entry Parameter другой функции"
        );
    }

    #[test]
    fn rejects_function_entry_parameter_with_wrong_name() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| graph.id.starts_with("function:"))
            .expect("Fixture должен содержать Function Graph");

        let expression = graph
            .expressions
            .expressions
            .iter_mut()
            .find(|expression| matches!(&expression.kind, IrExpressionKind::EntryParameter { .. }))
            .expect("Fixture должен содержать EntryParameter");

        let IrExpressionKind::EntryParameter { parameter_name, .. } = &mut expression.kind else {
            unreachable!();
        };

        *parameter_name = "__wrong_parameter__".to_string();

        assert!(
            validate_ir_graph(graph).is_err(),
            "IR Validation должен запрещать несовпадение имени Entry Parameter и исходного Pin"
        );
    }

    #[test]
    fn rejects_dangling_expression_value_reference() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph.expressions.expressions.iter().any(|expression| {
                    matches!(
                        &expression.kind,
                        IrExpressionKind::Operation { operands, .. }
                            if operands.iter().any(|operand| {
                                matches!(operand, IrExpressionOperand::Value(_))
                            })
                    )
                })
            })
            .expect("Fixture должен содержать Data Value Connection");

        let graph = &mut lowered.ir.graphs[graph_index];
        let mut corrupted = false;

        'expressions: for expression in &mut graph.expressions.expressions {
            let IrExpressionKind::Operation { operands, .. } = &mut expression.kind else {
                continue;
            };

            for operand in operands {
                if let IrExpressionOperand::Value(value_id) = operand {
                    value_id.pin_id = "__missing_output_pin__".to_string();
                    corrupted = true;
                    break 'expressions;
                }
            }
        }

        assert!(corrupted, "Тест должен повредить Value ID");
        assert!(
            validate_ir_graph(graph).is_err(),
            "IR Validation должен отклонить отсутствующий Value"
        );
    }

    #[test]
    fn rejects_dangling_control_flow_target() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph.control_flow.blocks.iter().any(|block| {
                    matches!(
                        &block.terminator,
                        IrTerminator::Branch {
                            then_target: Some(_),
                            ..
                        }
                    )
                })
            })
            .expect("Fixture должен содержать Branch с подключённой веткой");

        let graph = &mut lowered.ir.graphs[graph_index];
        let mut corrupted = false;

        for block in &mut graph.control_flow.blocks {
            if let IrTerminator::Branch {
                then_target: Some(target),
                ..
            } = &mut block.terminator
            {
                target.block_id.node_id = "__missing_basic_block__".to_string();
                corrupted = true;
                break;
            }
        }

        assert!(corrupted, "Тест должен повредить CFG Target");
        assert!(
            validate_ir_graph(graph).is_err(),
            "IR Validation должен отклонить отсутствующий Basic Block"
        );
    }

    #[test]
    fn rejects_cfg_target_redirected_to_another_existing_block() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph.control_flow.blocks.iter().any(|block| {
                    matches!(
                        &block.terminator,
                        IrTerminator::Branch {
                            then_target: Some(_),
                            else_target: Some(_),
                            ..
                        }
                    )
                })
            })
            .expect("Fixture должен содержать Branch с двумя переходами");

        let graph = &mut lowered.ir.graphs[graph_index];
        let mut corrupted = false;

        for block in &mut graph.control_flow.blocks {
            if let IrTerminator::Branch {
                then_target: Some(then_target),
                else_target: Some(else_target),
                ..
            } = &mut block.terminator
            {
                // Цель существует, но не соответствует исходному True Edge.
                let redirected_block = else_target.block_id.clone();

                then_target.block_id = redirected_block;
                corrupted = true;
                break;
            }
        }

        assert!(corrupted, "Тест должен перенаправить Branch Target");

        let result = validate_ir_graph(graph);

        assert!(
            result.is_err(),
            "IR Validation должен отклонять переход на неправильный Basic Block"
        );
    }

    #[test]
    fn rejects_branch_condition_not_matching_data_input() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph
                    .control_flow
                    .blocks
                    .iter()
                    .any(|block| matches!(&block.terminator, IrTerminator::Branch { .. }))
            })
            .expect("Fixture должен содержать Branch");

        let graph = &mut lowered.ir.graphs[graph_index];
        let mut corrupted = false;

        for block in &mut graph.control_flow.blocks {
            if let IrTerminator::Branch { condition, .. } = &mut block.terminator {
                // Оставляем Boolean-тип, но подменяем источник значения.
                // Существующая проверка только типа такую ошибку не поймала бы.
                *condition = IrExpressionOperand::Literal {
                    data_type: IrType::Boolean,
                    value: "false".to_string(),
                };

                corrupted = true;
                break;
            }
        }

        assert!(corrupted, "Тест должен изменить Branch Condition");

        let result = validate_ir_graph(graph);

        assert!(
            result.is_err(),
            "IR Validation должен отклонять Condition, не соответствующий Data Input"
        );
    }

    #[test]
    fn structure_pin_identity_must_match_across_data_edge() {
        let source = IrPin {
            id: "source".to_string(),
            name: "Structure".to_string(),
            data_type: IrType::String,
            direction: IrPinDirection::Output,
            container_kind: Some(crate::visual::model::PinContainerKind::Structure),
            structure_id: Some("player_stats".to_string()),
        };
        let mut target = source.clone();
        target.id = "target".to_string();
        target.direction = IrPinDirection::Input;

        assert!(super::validate_ir_pin_container_pair(&source, &target).is_ok());
        target.structure_id = Some("vehicle_stats".to_string());
        assert!(super::validate_ir_pin_container_pair(&source, &target)
            .expect_err("Разные Struct нельзя соединять")
            .contains("identity"));
        target.structure_id = Some("player_stats".to_string());
        target.container_kind = None;
        assert!(super::validate_ir_pin_container_pair(&source, &target)
            .expect_err("Structure нельзя соединять со scalar")
            .contains("containerKind"));
    }

    #[test]
    fn validates_complete_visual_ir_and_source_map() {
        let lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        validate_visual_ir(&lowered.ir, &lowered.source_map)
            .expect("Полный Visual IR должен проходить проверку");
    }

    #[test]
    fn rejects_function_call_to_unknown_function() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let operation = lowered
            .ir
            .graphs
            .iter_mut()
            .flat_map(|graph| graph.operations.iter_mut())
            .find(|operation| operation.source_node_id == "user_call_calculate")
            .expect("Fixture должен содержать Function Call");

        let IrOpcode::FunctionCall { function_id, .. } = &mut operation.opcode else {
            panic!("Ожидался FunctionCall Opcode");
        };

        *function_id = Some("__missing_function__".to_string());

        operation.function_id = Some("__missing_function__".to_string());

        assert!(
            validate_visual_ir(&lowered.ir, &lowered.source_map).is_err(),
            "Visual IR не должен принимать ссылку на неизвестную функцию"
        );
    }

    #[test]
    fn rejects_event_graph_access_to_local_variable() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        // Переносим существующую переменную score из Globals
        // в Local Variables функции CalculateScore.
        //
        // Event Graph продолжает ссылаться на прежний Variable ID.
        let mut variable = lowered
            .ir
            .globals
            .iter()
            .find(|variable| variable.id == "global_score")
            .expect("Fixture должен содержать global_score")
            .clone();

        lowered
            .ir
            .globals
            .retain(|candidate| candidate.id != "global_score");

        variable.scope = IrVariableScope::Local;
        variable.owner_function_id = Some("fn_calculate_score".to_string());

        let function = lowered
            .ir
            .functions
            .iter_mut()
            .find(|function| function.id == "fn_calculate_score")
            .expect("Fixture должен содержать CalculateScore");

        function.local_variables.push(variable);

        assert!(
            validate_visual_ir(&lowered.ir, &lowered.source_map).is_err(),
            "Event Graph не должен обращаться к локальным переменным функции"
        );
    }

    #[test]
    fn rejects_missing_operation_source_map_entry() {
        let lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let incomplete_source_map = SourceMap::new();

        assert!(
            validate_visual_ir(&lowered.ir, &incomplete_source_map,).is_err(),
            "Visual IR должен отклонять отсутствующие Source Map Entries"
        );
    }

    #[test]
    fn rejects_function_graph_with_wrong_function_identity() {
        let mut lowered = lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let function_graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| graph.id == "function:fn_calculate_score")
            .expect("Function Graph должен существовать");

        function_graph.kind = super::super::ir::IrGraphKind::Function {
            function_id: "__wrong_function__".to_string(),
        };

        assert!(
            validate_visual_ir(&lowered.ir, &lowered.source_map).is_err(),
            "Function Graph не должен принадлежать неизвестной функции"
        );
    }
}
