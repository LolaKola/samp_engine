
use std::collections::{HashMap, HashSet};

use super::ir::{
    IrBlockId, IrBlockTarget, IrDataInput, IrDataInputSource, IrEdgeKind,
    IrExpression, IrExpressionKind, IrExpressionOperand, IrGraph, IrGraphKind,
    IrOpcode, IrOperation, IrPin, IrPinDirection, IrTerminator, IrType,
    IrValueId,
};

fn fail<T>(graph: &IrGraph, message: impl Into<String>) -> Result<T, String> {
    Err(format!(
        "IR Validation [{}]: {}",
        graph.id,
        message.into()
    ))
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
                source_operation.source_node_id,
                target.block_id.node_id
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
                source_operation.source_node_id,
                target.source_pin_id
            ),
        );
    };

    let pin = &source_operation.pins[pin_index];

    if pin.direction != IrPinDirection::Output || pin.data_type != IrType::Execution {
        return fail(
            graph,
            format!(
                "Переход из узла {} использует не Exec Output Pin {}",
                source_operation.source_node_id,
                pin.id
            ),
        );
    }

    if let Some(expected_name) = expected_pin_name {
        if !pin.name.eq_ignore_ascii_case(expected_name) {
            return fail(
                graph,
                format!(
                    "Переход {} узла {} должен исходить из пина {}",
                    pin.id,
                    source_operation.source_node_id,
                    expected_name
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
    });

    if matching_edges.next().is_none() {
        return fail(
            graph,
            format!(
                "CFG Target {} узла {} не соответствует Execution Edge",
                target.block_id.node_id,
                source_operation.source_node_id
            ),
        );
    }

    // Текущий IrBlockTarget не содержит Edge ID и Target Pin ID.
    // Поэтому неоднозначное соответствие нескольких рёбер запрещено.
    if matching_edges.next().is_some() {
        return fail(
            graph,
            format!(
                "CFG Target {} узла {} соответствует нескольким Execution Edges",
                target.block_id.node_id,
                source_operation.source_node_id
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
                        value_id.node_id,
                        value_id.pin_id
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
        pin.direction == IrPinDirection::Input
            && pin.name.eq_ignore_ascii_case("condition")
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
                format!(
                    "Повторяющийся Source Node ID {}",
                    operation.source_node_id
                ),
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
            return fail(
                graph,
                format!("Повторяющийся Edge ID {}", edge.id),
            );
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
                    expression.id.pin_id,
                    expression.id.node_id
                ),
            );
        };

        if pin.direction != IrPinDirection::Output
            || pin.data_type == IrType::Execution
        {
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
                    expression.id.node_id,
                    expression.id.pin_id
                ),
            );
        }

        expressions_by_id.insert(expression.id.clone(), expression);
    }

    // Каждый выходной Data Pin обязан иметь ровно одно определение.
    for operation in &graph.operations {
        for pin in &operation.pins {
            if pin.direction != IrPinDirection::Output
                || pin.data_type == IrType::Execution
            {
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
                IrExpressionKind::VariableRead { variable_id },
                IrOpcode::GetVariable,
            ) => {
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
                IrExpressionKind::Operation { opcode, operands },
                actual_opcode,
            ) => {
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
                edge.kind == IrEdgeKind::Execution
                    && edge.from_node == operation.source_node_id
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
                validate_branch_condition(
                    graph,
                    operation,
                    condition,
                    &value_types,
                )?;

                let mut target_pin_ids = HashSet::new();
                let mut target_count = 0usize;

                if let Some(target) = then_target {
                    validate_block_target(
                        graph,
                        operation,
                        target,
                        &block_ids,
                        Some("true"),
                    )?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Branch повторно использует Exec Output");
                    }

                    target_count += 1;
                }

                if let Some(target) = else_target {
                    validate_block_target(
                        graph,
                        operation,
                        target,
                        &block_ids,
                        Some("false"),
                    )?;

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
                    let pin_index = validate_block_target(
                        graph,
                        operation,
                        target,
                        &block_ids,
                        None,
                    )?;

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
                ) {
                    return fail(
                        graph,
                        format!(
                            "Узел {} имеет неправильный Jump Terminator",
                            operation.source_node_id
                        ),
                    );
                }

                validate_block_target(
                    graph,
                    operation,
                    target,
                    &block_ids,
                    None,
                )?;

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
                    validate_block_target(
                        graph,
                        operation,
                        target,
                        &block_ids,
                        None,
                    )?;

                    if !target_pin_ids.insert(target.source_pin_id.as_str()) {
                        return fail(graph, "Dispatch повторно использует Exec Output");
                    }
                }
            }

            (_, IrTerminator::Exit) => {
                if matches!(
                    operation.opcode,
                    IrOpcode::Branch | IrOpcode::Sequence | IrOpcode::Return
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

#[cfg(test)]
mod tests {
    use super::validate_ir_graph;

    use crate::visual::compiler::ir::{
        IrExpressionKind,
        IrExpressionOperand,
        IrTerminator,
        IrType,
    };
    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn validates_all_graphs_from_integration_fixture() {
        let lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        for graph in &lowered.ir.graphs {
            validate_ir_graph(graph)
                .expect("Все графы fixture должны проходить IR Validation");
        }
    }

    #[test]
    fn rejects_dangling_expression_value_reference() {
        let mut lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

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
        let mut lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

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
        let mut lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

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
        let mut lowered =
            lower_visual_project_json(FIXTURE).expect("Fixture должен lower-иться");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph.control_flow.blocks.iter().any(|block| {
                    matches!(
                        &block.terminator,
                        IrTerminator::Branch { .. }
                    )
                })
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

}
