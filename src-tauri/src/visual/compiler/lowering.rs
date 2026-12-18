use std::collections::HashMap;

use crate::visual::model::{
    PinContainerKind, PinType, VariableScope, VisualFunction, VisualPin, VisualProject, VisualVariable,
};

use crate::visual::validator::parse_and_validate_visual_graph;

use super::ir::{
    IrBasicBlock, IrBlockId, IrBlockTarget, IrControlFlowGraph, IrDataInput, IrDataInputSource,
    IrEdge, IrEdgeKind, IrExpression, IrExpressionGraph, IrExpressionKind, IrExpressionOperand,
    IrFunction, IrGraph, IrGraphKind, IrOpcode, IrOperation, IrPin, IrPinDirection, IrStruct,
    IrStructField, IrTerminator, IrType, IrValueId, IrVariable, IrVariableScope, OperationId,
    VisualIr,
};

use super::source_map::{SourceMap, SourceOrigin};

#[derive(Debug, Clone)]
pub struct LoweredVisualProject {
    pub ir: VisualIr,
    pub source_map: SourceMap,
}

fn lower_pin(pin: &VisualPin) -> IrPin {
    IrPin {
        id: pin.id.clone(),
        name: pin.name.clone(),
        data_type: IrType::from(pin.pin_type),
        direction: IrPinDirection::from(pin.direction),
        container_kind: pin.container_kind,
        structure_id: pin.structure_id.clone(),
    }
}

/// Значения по умолчанию должны совпадать с frontend defaultValueFor().
///
/// GraphNode показывает пользователю эти значения даже тогда,
/// когда pinValues ещё не содержит соответствующей записи.
/// Поэтому отсутствие pinValues не означает отсутствие Operand.
fn default_data_pin_value(pin_type: PinType) -> Option<&'static str> {
    match pin_type {
        PinType::Boolean => Some("false"),
        PinType::Integer => Some("0"),
        PinType::Float => Some("0.0"),
        PinType::String => Some(""),
        PinType::Vector => Some("0.0, 0.0, 0.0"),
        PinType::Vector2d => Some("0.0, 0.0"),
        PinType::Rotator => Some("0.0, 0.0, 0.0"),
        PinType::Transform => Some("0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0"),
        // Wildcard не создаёт пустой Literal: тип появится после подключения Array,
        // а неподключённый параметр должен остаться Unbound.
        PinType::Wildcard => None,
        PinType::Exec => None,
    }
}

/// Преобразует входные Data Pins в типизированные операнды IR.
///
/// Приоритет источников:
/// 1. Подключённое соединение.
/// 2. Явно сохранённое значение pinValues.
/// 3. Значение по умолчанию, отображаемое frontend.
/// 4. Unbound.
///
/// Подключённое соединение всегда имеет приоритет над сохранённым
/// значением по умолчанию, чтобы устаревший pinValues не влиял
/// на семантику графа.
fn lower_data_inputs(
    node: &crate::visual::model::VisualNode,
    connections: &[crate::visual::model::VisualConnection],
    lowered_pins: &[IrPin],
) -> Vec<IrDataInput> {
    use crate::visual::model::{PinDirection, PinType};

    node.pins
        .iter()
        .filter(|pin| pin.direction == PinDirection::Input && pin.pin_type != PinType::Exec)
        .map(|pin| {
            let source = connections
                .iter()
                .find(|connection| connection.to_node == node.id && connection.to_pin == pin.id)
                .map(|connection| IrDataInputSource::Connection {
                    source_node_id: connection.from_node.clone(),
                    source_pin_id: connection.from_pin.clone(),
                })
                .or_else(|| {
                    node.pin_values
                        .get(&pin.id)
                        .map(|value| IrDataInputSource::Literal {
                            value: value.clone(),
                        })
                })
                .or_else(|| {
                    default_data_pin_value(pin.pin_type).map(|value| IrDataInputSource::Literal {
                        value: value.to_string(),
                    })
                })
                .unwrap_or(IrDataInputSource::Unbound);

            let data_type = lowered_pins
                .iter()
                .find(|lowered_pin| lowered_pin.id == pin.id)
                .map(|lowered_pin| lowered_pin.data_type)
                .unwrap_or_else(|| IrType::from(pin.pin_type));

            IrDataInput {
                target_pin_id: pin.id.clone(),
                data_type,
                source,
            }
        })
        .collect()
}

/// Преобразует Data Input в самостоятельный Expression Operand.
fn lower_expression_operand(graph_id: &str, input: &IrDataInput) -> IrExpressionOperand {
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

/// Строит Expression IR для всех выходных Data Pins.
///
/// Один узел может производить несколько значений.
/// Каждое значение получает собственный IrValueId.
///
/// Entry в Function Graph представляет входные параметры функции,
/// а не обычную вычисляемую операцию.
fn lower_expression_graph(
    graph_id: &str,
    graph_kind: &IrGraphKind,
    operations: &[IrOperation],
) -> IrExpressionGraph {
    let mut expressions = Vec::new();

    for operation in operations {
        let operands = operation
            .data_inputs
            .iter()
            .map(|input| lower_expression_operand(graph_id, input))
            .collect::<Vec<_>>();

        for pin in &operation.pins {
            if pin.direction != IrPinDirection::Output || pin.data_type == IrType::Execution {
                continue;
            }

            let kind = match (&operation.opcode, graph_kind) {
                (IrOpcode::Event { kind }, IrGraphKind::Event) => {
                    IrExpressionKind::EventParameter {
                        event_kind: kind.clone(),
                        parameter_name: pin.name.clone(),
                    }
                }

                (IrOpcode::Entry, IrGraphKind::Function { function_id }) => {
                    IrExpressionKind::EntryParameter {
                        function_id: function_id.clone(),
                        parameter_name: pin.name.clone(),
                    }
                }

                (IrOpcode::GetVariable, _) => IrExpressionKind::VariableRead {
                    variable_id: operation.variable_id.clone(),
                },

                (opcode, _) => IrExpressionKind::Operation {
                    opcode: opcode.clone(),
                    operands: operands.clone(),
                },
            };

            expressions.push(IrExpression {
                id: IrValueId {
                    graph_id: graph_id.to_string(),
                    node_id: operation.source_node_id.clone(),
                    pin_id: pin.id.clone(),
                },
                data_type: pin.data_type,
                kind,
            });
        }
    }

    IrExpressionGraph { expressions }
}

/// Возвращает цель перехода для Execution Edge.
fn lower_block_target(graph_id: &str, edge: &IrEdge) -> IrBlockTarget {
    IrBlockTarget {
        block_id: IrBlockId {
            graph_id: graph_id.to_string(),
            node_id: edge.to_node.clone(),
        },
        source_pin_id: edge.from_pin.clone(),
        target_pin_id: edge.to_pin.clone(),
    }
}

/// Находит операнд условия Branch по имени входного пина.
fn lower_branch_condition(graph_id: &str, operation: &IrOperation) -> IrExpressionOperand {
    let condition_pin = operation.pins.iter().find(|pin| {
        pin.direction == IrPinDirection::Input
            && pin.name.eq_ignore_ascii_case("condition")
            && pin.data_type != IrType::Execution
    });

    if let Some(pin) = condition_pin {
        if let Some(input) = operation
            .data_inputs
            .iter()
            .find(|input| input.target_pin_id == pin.id)
        {
            return lower_expression_operand(graph_id, input);
        }
    }

    IrExpressionOperand::Unbound {
        data_type: IrType::Boolean,
    }
}

/// Строит Control Flow IR.
///
/// Каждый исходный узел становится отдельным Basic Block.
/// Execution Edges определяют переходы между блоками.
fn lower_control_flow_graph(
    graph_id: &str,
    graph_kind: &IrGraphKind,
    operations: &[IrOperation],
    edges: &[IrEdge],
) -> IrControlFlowGraph {
    let execution_edges = edges
        .iter()
        .filter(|edge| edge.kind == IrEdgeKind::Execution)
        .collect::<Vec<_>>();

    let mut entry_blocks = Vec::new();

    for operation in operations {
        let is_entry = match (&operation.opcode, graph_kind) {
            (IrOpcode::Event { .. }, IrGraphKind::Event) => true,
            (IrOpcode::Entry, IrGraphKind::Function { .. }) => true,
            _ => false,
        };

        if is_entry {
            entry_blocks.push(IrBlockId {
                graph_id: graph_id.to_string(),
                node_id: operation.source_node_id.clone(),
            });
        }
    }

    let mut blocks = Vec::with_capacity(operations.len());

    for operation in operations {
        let outgoing = execution_edges
            .iter()
            .filter(|edge| edge.from_node == operation.source_node_id)
            .copied()
            .collect::<Vec<_>>();

        let terminator = match &operation.opcode {
            IrOpcode::Return => IrTerminator::Return,

            IrOpcode::Branch => {
                let mut then_target = None;
                let mut else_target = None;

                for edge in &outgoing {
                    let source_pin = operation.pins.iter().find(|pin| pin.id == edge.from_pin);

                    let Some(source_pin) = source_pin else {
                        continue;
                    };

                    if source_pin.name.eq_ignore_ascii_case("true") {
                        then_target = Some(lower_block_target(graph_id, edge));
                    } else if source_pin.name.eq_ignore_ascii_case("false") {
                        else_target = Some(lower_block_target(graph_id, edge));
                    }
                }

                IrTerminator::Branch {
                    condition: lower_branch_condition(graph_id, operation),
                    then_target,
                    else_target,
                }
            }

            IrOpcode::Sequence => {
                let targets = operation
                    .pins
                    .iter()
                    .filter(|pin| pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution)
                    .filter_map(|pin| outgoing.iter().find(|edge| edge.from_pin == pin.id)
                        .map(|edge| lower_block_target(graph_id, edge)))
                    .collect();
                IrTerminator::Sequence { targets }
            }
            IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak | IrOpcode::ForLoop => {
                let target_for = |name: &str| operation.pins.iter()
                    .find(|pin| pin.direction == IrPinDirection::Output
                        && pin.data_type == IrType::Execution && pin.name.eq_ignore_ascii_case(name))
                    .and_then(|pin| outgoing.iter().find(|edge| edge.from_pin == pin.id))
                    .map(|edge| lower_block_target(graph_id, edge));
                let body_target = target_for("Loop Body");
                let completed_target = target_for("Completed");
                match operation.opcode {
                    IrOpcode::ForLoop => IrTerminator::ForLoop { body_target, completed_target },
                    IrOpcode::ArrayForEachWithBreak => IrTerminator::ForEachWithBreak { body_target, completed_target },
                    _ => IrTerminator::ForEach { body_target, completed_target },
                }
            }
            IrOpcode::LoopBreak => IrTerminator::LoopBreak,
            IrOpcode::LoopContinue => IrTerminator::LoopContinue,
            _ => {
                let targets = outgoing
                    .iter()
                    .map(|edge| lower_block_target(graph_id, edge))
                    .collect::<Vec<_>>();

                match targets.len() {
                    0 => IrTerminator::Exit,

                    1 => IrTerminator::Jump {
                        target: targets.into_iter().next().unwrap(),
                    },

                    _ => IrTerminator::Dispatch { targets },
                }
            }
        };

        blocks.push(IrBasicBlock {
            id: IrBlockId {
                graph_id: graph_id.to_string(),
                node_id: operation.source_node_id.clone(),
            },
            operation_id: operation.id.clone(),
            terminator,
        });
    }

    IrControlFlowGraph {
        entry_blocks,
        blocks,
    }
}

fn lower_variable(variable: &VisualVariable) -> IrVariable {
    let scope = match variable.scope {
        VariableScope::Global => IrVariableScope::Global,
        VariableScope::Local => IrVariableScope::Local,
    };

    IrVariable {
        id: variable.id.clone(),
        name: variable.name.clone(),
        data_type: IrType::from(variable.data_type),
        scope,
        owner_function_id: variable.function_id.clone(),
        default_value: variable.default_value.clone(),
        array_capacity: variable.array_capacity,
        array_default_values: variable.array_default_values.clone(),
        structure_id: variable.structure_id.clone(),
    }
}

/// Преобразует Visual Function в типизированный Function IR.
///
/// Pure сохраняется как семантическая характеристика функции.
/// Pawn ABI при этом остаётся обычным:
/// outputs[0] — scalar return, outputs[1..] — ref/out.
fn lower_function(function: &VisualFunction) -> IrFunction {
    IrFunction {
        id: function.id.clone(),

        name: function.name.clone(),

        pure: function.pure,

        inputs: function.inputs.iter().map(lower_pin).collect(),

        outputs: function.outputs.iter().map(lower_pin).collect(),

        local_variables: function
            .local_variables
            .iter()
            .map(lower_variable)
            .collect(),
    }
}

fn lower_graph(
    graph_id: String,
    graph_kind: IrGraphKind,
    nodes: &[crate::visual::model::VisualNode],
    connections: &[crate::visual::model::VisualConnection],
    source_map: &mut SourceMap,
) -> Result<IrGraph, String> {
    let node_index = nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect::<HashMap<_, _>>();

    let mut operations = Vec::with_capacity(nodes.len());

    // ---------------------------------------------------------------------
    // NODES -> IR OPERATIONS
    // ---------------------------------------------------------------------

    for node in nodes {
        let operation_id = OperationId {
            graph_id: graph_id.clone(),
            node_id: node.id.clone(),
            ordinal: 0,
        };

        source_map.insert(
            operation_id.clone(),
            SourceOrigin {
                graph_id: graph_id.clone(),
                node_id: node.id.clone(),
            },
        );

        // Тип элемента Array выводится из подключённого Array Variable Get.
        // Такой тип используется для Wildcard Inputs и Outputs всей операции.
        let array_element_type = if node.kind.starts_with("array_") {
            let array_input = node.pins.iter().find(|pin| {
                pin.direction == crate::visual::model::PinDirection::Input
                    && pin.name.eq_ignore_ascii_case("array")
            });
            array_input
                .and_then(|pin| connections.iter().find(|edge| {
                    edge.to_node == node.id && edge.to_pin == pin.id
                }))
                .and_then(|edge| {
                    let source = node_index.get(edge.from_node.as_str()).copied()?;
                    if source.kind != "var_get" {
                        return None;
                    }
                    source.pins.iter()
                        .find(|pin| pin.id == edge.from_pin)
                        .map(|pin| IrType::from(pin.pin_type))
                })
                .filter(|data_type| *data_type != IrType::Execution)
        } else {
            None
        };

        let lowered_pins = node
            .pins
            .iter()
            .map(|pin| {
                let mut lowered = lower_pin(pin);

                if pin.pin_type == PinType::Wildcard {
                    // Wildcard получает тип подключённого Output или элемента Array.
                    // Если значение не задано, вход остаётся Unbound, а не пустым String literal.
                    let source_type = connections
                        .iter()
                        .find(|connection| {
                            connection.to_node == node.id && connection.to_pin == pin.id
                        })
                        .and_then(|connection| {
                            let source_node = node_index.get(connection.from_node.as_str()).copied()?;
                            let source_pin = source_node
                                .pins
                                .iter()
                                .find(|source_pin| source_pin.id == connection.from_pin)?;

                            // Wildcard Output Array For Each не является String:
                            // берём тип элемента из Array Variable, подключённой к самой ноде.
                            if source_pin.pin_type == PinType::Wildcard
                                && source_node.kind.starts_with("array_")
                            {
                                array_element_type
                            } else {
                                Some(IrType::from(source_pin.pin_type))
                            }
                        })
                        .or(array_element_type)
                        .unwrap_or(IrType::String);

                    lowered.data_type = source_type;
                }

                lowered
            })
            .collect::<Vec<_>>();

        let opcode = IrOpcode::from_visual_node(node);

        // Array Reference разрешается исключительно через подключённый Data Pin Array.
        // Это исключает скрытую привязку функциональной ноды к Variable ID.
        let connected_array_variable = if node.kind.starts_with("array_") {
            let array_input = node.pins.iter().find(|pin| {
                pin.direction == crate::visual::model::PinDirection::Input
                    && pin.name.eq_ignore_ascii_case("array")
                    && pin.pin_type != PinType::Exec
            });

            array_input
                .and_then(|pin| connections.iter().find(|edge| {
                    edge.to_node == node.id && edge.to_pin == pin.id
                }))
                .and_then(|edge| {
                    let source = node_index.get(edge.from_node.as_str()).copied()?;
                    if source.kind != "var_get" {
                        return None;
                    }
                    source.var_id.clone()
                })
        } else {
            None
        };

        // Structure Reference разрешается только из подключённого Structure Data Pin.
        // Backend получает storage ID из источника соединения, а не из самой Struct-ноды.
        let connected_structure_variable = if matches!(
            node.kind.as_str(),
            "struct_get" | "struct_set" | "struct_break"
        ) {
            let structure_input = node.pins.iter().find(|pin| {
                pin.direction == crate::visual::model::PinDirection::Input
                    && pin.name.eq_ignore_ascii_case("structure")
                    && pin.container_kind == Some(PinContainerKind::Structure)
            });

            structure_input
                .and_then(|pin| connections.iter().find(|edge| {
                    edge.to_node == node.id && edge.to_pin == pin.id
                }))
                .and_then(|edge| {
                    let source = node_index.get(edge.from_node.as_str()).copied()?;
                    if source.kind != "var_get" {
                        return None;
                    }
                    let source_pin = source.pins.iter().find(|pin| pin.id == edge.from_pin)?;
                    if source_pin.container_kind != Some(PinContainerKind::Structure)
                        || source_pin.structure_id.as_deref()
                            != structure_input.and_then(|input| input.structure_id.as_deref())
                    {
                        return None;
                    }
                    source.var_id.clone()
                })
        } else {
            None
        };

        let variable_id = if node.kind.starts_with("array_") {
            connected_array_variable
        } else if matches!(node.kind.as_str(), "struct_get" | "struct_set" | "struct_break") {
            connected_structure_variable
        } else {
            node.var_id.clone()
        };

        operations.push(IrOperation {
            id: operation_id,
            source_node_id: node.id.clone(),
            opcode,
            title: node.title.clone(),

            pins: lowered_pins.clone(),

            data_inputs: lower_data_inputs(node, connections, &lowered_pins),

            pin_values: node.pin_values.clone(),

            variable_id,
            function_id: node.function_id.clone(),
        });
    }

    // ---------------------------------------------------------------------
    // CONNECTIONS -> TYPED EDGES
    // ---------------------------------------------------------------------

    // Используем уже разрешённые типы IR-пинов, а не только исходные VisualPin.
    // Это важно для Wildcard Outputs Array For Each: их тип выведен из подключённого Array.
    let lowered_pin_types = operations
        .iter()
        .map(|operation| {
            (
                operation.source_node_id.as_str(),
                operation
                    .pins
                    .iter()
                    .map(|pin| (pin.id.as_str(), pin.data_type))
                    .collect::<HashMap<_, _>>(),
            )
        })
        .collect::<HashMap<_, _>>();

    let mut edges = Vec::with_capacity(connections.len());

    for connection in connections {
        let source_node = node_index
            .get(connection.from_node.as_str())
            .copied()
            .ok_or_else(|| {
                format!(
                    "IR Lowering: не найден исходный узел {}",
                    connection.from_node
                )
            })?;

        let target_node = node_index
            .get(connection.to_node.as_str())
            .copied()
            .ok_or_else(|| format!("IR Lowering: не найден целевой узел {}", connection.to_node))?;

        let source_pin = source_node
            .pins
            .iter()
            .find(|pin| pin.id == connection.from_pin)
            .ok_or_else(|| {
                format!(
                    "IR Lowering: не найден исходный пин {}",
                    connection.from_pin
                )
            })?;

        let target_pin = target_node
            .pins
            .iter()
            .find(|pin| pin.id == connection.to_pin)
            .ok_or_else(|| format!("IR Lowering: не найден целевой пин {}", connection.to_pin))?;

        let source_type = lowered_pin_types
            .get(connection.from_node.as_str())
            .and_then(|pins| pins.get(connection.from_pin.as_str()))
            .copied()
            .unwrap_or_else(|| IrType::from(source_pin.pin_type));
        let target_type = lowered_pin_types
            .get(connection.to_node.as_str())
            .and_then(|pins| pins.get(connection.to_pin.as_str()))
            .copied()
            .unwrap_or_else(|| IrType::from(target_pin.pin_type));

        if source_type != target_type {
            return Err(format!(
                "IR Lowering: несовместимые типы соединения {} ({:?} -> {:?})",
                connection.id,
                source_type,
                target_type
            ));
        }

        let kind = if source_pin.pin_type == PinType::Exec {
            IrEdgeKind::Execution
        } else {
            IrEdgeKind::Data
        };

        edges.push(IrEdge {
            id: connection.id.clone(),
            from_node: connection.from_node.clone(),
            from_pin: connection.from_pin.clone(),
            to_node: connection.to_node.clone(),
            to_pin: connection.to_pin.clone(),
            kind,
        });
    }

    // ---------------------------------------------------------------------
    // DATA FLOW -> EXPRESSION IR
    // ---------------------------------------------------------------------

    let expressions = lower_expression_graph(&graph_id, &graph_kind, &operations);

    // ---------------------------------------------------------------------
    // EXECUTION FLOW -> CONTROL FLOW IR
    // ---------------------------------------------------------------------

    let control_flow = lower_control_flow_graph(&graph_id, &graph_kind, &operations, &edges);

    // ---------------------------------------------------------------------
    // FINAL GRAPH IR
    // ---------------------------------------------------------------------

    let lowered_graph = IrGraph {
        id: graph_id,
        kind: graph_kind,
        operations,
        edges,
        expressions,
        control_flow,
    };

    Ok(lowered_graph)
}


/// Разворачивает Collapse to Nodes в обычные операции перед Typed IR.
/// Вложенные графы не попадают в Pawn ABI: они становятся прозрачными группами узлов.
fn expand_collapsed_nodes_in_graph(
    graph: &mut serde_json::Value,
    depth: usize,
) -> Result<HashMap<(String, String), (String, String)>, String> {
    if depth > 64 {
        return Err("Collapse to Nodes: превышена максимальная глубина вложенности".into());
    }

    let nodes = graph
        .get("nodes")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .ok_or_else(|| "Collapse to Nodes: отсутствует массив nodes".to_string())?;
    let connections = graph
        .get("connections")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .ok_or_else(|| "Collapse to Nodes: отсутствует массив connections".to_string())?;

    let mut expanded_nodes = Vec::<serde_json::Value>::new();
    let mut expanded_connections = Vec::<serde_json::Value>::new();
    let mut boundary_map = HashMap::<(String, String), (String, String)>::new();

    for node in nodes {
        let kind = node.get("kind").and_then(serde_json::Value::as_str).unwrap_or_default();
        if !matches!(kind, "collapsed_nodes" | "macro") {
            expanded_nodes.push(node);
            continue;
        }

        let node_id = node
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "Collapse to Nodes/Macro: у контейнера отсутствует ID".to_string())?
            .to_string();
        let mut nested_graph = node
            .get("nestedGraph")
            .cloned()
            .ok_or_else(|| format!("Collapse to Nodes/Macro {node_id}: отсутствует nestedGraph"))?;

        let nested_boundaries = expand_collapsed_nodes_in_graph(&mut nested_graph, depth + 1)?;
        let nested_nodes = nested_graph
            .get("nodes")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .ok_or_else(|| format!("Collapse to Nodes/Macro {node_id}: nestedGraph.nodes повреждён"))?;
        let nested_connections = nested_graph
            .get("connections")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .ok_or_else(|| format!("Collapse to Nodes/Macro {node_id}: nestedGraph.connections повреждён"))?;
        let mappings = node
            .get("nestedPinMappings")
            .and_then(serde_json::Value::as_object)
            .ok_or_else(|| format!("Collapse to Nodes/Macro {node_id}: отсутствует nestedPinMappings"))?;

        for (outer_pin_id, mapping) in mappings {
            let inner_node_id = mapping
                .get("nodeId")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("Collapse to Nodes {node_id}: некорректный nodeId mapping"))?;
            let inner_pin_id = mapping
                .get("pinId")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("Collapse to Nodes {node_id}: некорректный pinId mapping"))?;
            let resolved = nested_boundaries
                .get(&(inner_node_id.to_string(), inner_pin_id.to_string()))
                .cloned()
                .unwrap_or_else(|| (inner_node_id.to_string(), inner_pin_id.to_string()));
            boundary_map.insert((node_id.clone(), outer_pin_id.clone()), resolved);
        }

        expanded_nodes.extend(nested_nodes);
        expanded_connections.extend(nested_connections);
    }

    for mut connection in connections {
        for endpoint in ["from", "to"] {
            let node_key = format!("{endpoint}Node");
            let pin_key = format!("{endpoint}Pin");
            let node_id = connection
                .get(&node_key)
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("Collapse to Nodes: connection без {node_key}"))?
                .to_string();
            let pin_id = connection
                .get(&pin_key)
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("Collapse to Nodes: connection без {pin_key}"))?
                .to_string();

            if let Some((resolved_node, resolved_pin)) =
                boundary_map.get(&(node_id.clone(), pin_id.clone()))
            {
                let object = connection
                    .as_object_mut()
                    .ok_or_else(|| "Collapse to Nodes: connection должен быть объектом".to_string())?;
                object.insert(node_key, serde_json::Value::String(resolved_node.clone()));
                object.insert(pin_key, serde_json::Value::String(resolved_pin.clone()));
            } else if expanded_nodes.iter().any(|node| {
                node.get("id").and_then(serde_json::Value::as_str) == Some(node_id.as_str())
            }) {
                // Обычная конечная точка остаётся без изменений.
            } else {
                return Err(format!(
                    "Collapse to Nodes: не удалось разрешить endpoint {node_id}:{pin_id}"
                ));
            }
        }
        expanded_connections.push(connection);
    }

    *graph
        .get_mut("nodes")
        .ok_or_else(|| "Collapse to Nodes: nodes отсутствует".to_string())? =
        serde_json::Value::Array(expanded_nodes);
    *graph
        .get_mut("connections")
        .ok_or_else(|| "Collapse to Nodes: connections отсутствует".to_string())? =
        serde_json::Value::Array(expanded_connections);

    Ok(boundary_map)
}

/// Преобразует Macro Call в обычный Function Call до типизированного Lowering.
///
/// Macro Asset имеет тот же Entry/Return ABI, что и Blueprint Function. Поэтому
/// мы компилируем его как синтетическую функцию: существующие CFG, Data Flow,
/// оптимизатор, Pawn Backend и SourceMap работают без отдельного macro-opcode.
fn expand_macro_calls_in_project_document(document: &mut serde_json::Value) -> Result<(), String> {
    let macro_assets = document
        .get("macros")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    if macro_assets.is_empty() {
        return Ok(());
    }

    let mut used_function_ids = document
        .get("functions")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|function| function.get("id").and_then(serde_json::Value::as_str))
        .map(str::to_string)
        .collect::<std::collections::HashSet<_>>();
    // Macro helpers используют отдельные Pawn symbols, чтобы не конфликтовать
    // с пользовательскими функциями и глобальными переменными проекта.
    let mut used_symbol_names = document
        .get("functions")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|function| function.get("name").and_then(serde_json::Value::as_str))
        .chain(
            document
                .get("globals")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|variable| variable.get("name").and_then(serde_json::Value::as_str)),
        )
        .chain(
            document
                .get("structs")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|structure| structure.get("name").and_then(serde_json::Value::as_str)),
        )
        .map(str::to_ascii_lowercase)
        .collect::<std::collections::HashSet<_>>();

    let mut contracts = HashMap::<String, (String, bool, String)>::new();
    for (index, macro_asset) in macro_assets.iter().enumerate() {
        let context = format!("project.macros[{index}]");
        let macro_id = macro_asset
            .get("id")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("{context}: отсутствует ID Macro Asset"))?;
        let macro_name = macro_asset
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| format!("{context}: отсутствует имя Macro Asset"))?;
        let pure = macro_asset
            .get("pure")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);

        let base_id = format!("__samp_engine_macro__{macro_id}");
        let mut function_id = base_id.clone();
        let mut id_suffix = 2usize;
        while !used_function_ids.insert(function_id.clone()) {
            function_id = format!("{base_id}_{id_suffix}");
            id_suffix = id_suffix.saturating_add(1);
        }

        let safe_name = macro_name
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '_' {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let base_name = format!("__SE_Macro_{safe_name}");
        let mut function_name = base_name.clone();
        let mut name_suffix = 2usize;
        while !used_symbol_names.insert(function_name.to_ascii_lowercase()) {
            function_name = format!("{base_name}_{name_suffix}");
            name_suffix = name_suffix.saturating_add(1);
        }
        contracts.insert(macro_id.to_string(), (function_id, pure, function_name));
    }

    fn rewrite_graph(
        graph: &mut serde_json::Value,
        contracts: &HashMap<String, (String, bool, String)>,
        context: &str,
    ) -> Result<(), String> {
        let nodes = graph
            .get_mut("nodes")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(|| format!("{context}: отсутствует массив nodes при Macro Expansion"))?;

        for (index, node) in nodes.iter_mut().enumerate() {
            let node_context = format!("{context}.nodes[{index}]");
            if let Some(nested_graph) = node.get_mut("nestedGraph") {
                rewrite_graph(nested_graph, contracts, &format!("{node_context}.nestedGraph"))?;
            }

            if node.get("kind").and_then(serde_json::Value::as_str) != Some("macro_call") {
                continue;
            }

            let macro_id = node
                .get("macroId")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| format!("{node_context}: Macro Call не содержит macroId"))?;
            let (function_id, pure, function_name) = contracts
                .get(macro_id)
                .ok_or_else(|| format!("{node_context}: Macro Asset {macro_id} не найден"))?;

            let object = node
                .as_object_mut()
                .ok_or_else(|| format!("{node_context}: Macro Call должен быть JSON-объектом"))?;
            object.insert("kind".to_string(), serde_json::Value::String("call".to_string()));
            object.insert("functionId".to_string(), serde_json::Value::String(function_id.clone()));
            object.insert("title".to_string(), serde_json::Value::String(function_name.clone()));
            object.insert(
                "subtitle".to_string(),
                serde_json::Value::String(if *pure { "Pure" } else { "Function" }.to_string()),
            );
            object.remove("macroId");
        }
        Ok(())
    }

    if let Some(event_graph) = document.get_mut("eventGraph") {
        rewrite_graph(event_graph, &contracts, "project.eventGraph")?;
    }

    if let Some(functions) = document.get_mut("functions").and_then(serde_json::Value::as_array_mut) {
        for (index, function) in functions.iter_mut().enumerate() {
            rewrite_graph(function, &contracts, &format!("project.functions[{index}]"))?;
        }
    }

    let synthetic_functions = {
        let Some(macros) = document.get_mut("macros").and_then(serde_json::Value::as_array_mut) else {
            return Ok(());
        };
        for (index, macro_asset) in macros.iter_mut().enumerate() {
            rewrite_graph(macro_asset, &contracts, &format!("project.macros[{index}]"))?;
        }

        // Macro Assets становятся внутренними функциями компилятора. Исходный
        // список macros остаётся в VisualProject для сохранения метаданных ABI.
        let mut synthetic_functions = Vec::with_capacity(macros.len());
        for macro_asset in macros.iter() {
            let macro_id = macro_asset
                .get("id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "Macro Expansion: Macro Asset без ID".to_string())?;
            let (function_id, _, function_name) = contracts
                .get(macro_id)
                .ok_or_else(|| format!("Macro Expansion: потерян контракт {macro_id}"))?;
            let mut function = macro_asset.clone();
            let object = function
                .as_object_mut()
                .ok_or_else(|| format!("Macro Expansion: Macro Asset {macro_id} должен быть объектом"))?;
            object.insert("id".to_string(), serde_json::Value::String(function_id.clone()));
            object.insert("name".to_string(), serde_json::Value::String(function_name.clone()));
            // Локальные переменные Macro принадлежат синтетической функции,
            // а не исходному Macro Asset ID.
            if let Some(local_variables) = object
                .get_mut("localVariables")
                .and_then(serde_json::Value::as_array_mut)
            {
                for variable in local_variables {
                    if let Some(variable_object) = variable.as_object_mut() {
                        variable_object.insert(
                            "functionId".to_string(),
                            serde_json::Value::String(function_id.clone()),
                        );
                    }
                }
            }
            synthetic_functions.push(function);
        }
        synthetic_functions
    };

    let functions = document
        .get_mut("functions")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| "Macro Expansion: отсутствует массив functions".to_string())?;
    functions.extend(synthetic_functions);

    Ok(())
}

/// Выполняет полную проверку VisualProject и преобразует его
/// в типизированный Graph IR.
///
/// Входная JSON-схема остаётся совместимой с VisualProject v1.
///
/// IR не зависит от Svelte, TypeScript Codegen и Pawn Backend.
pub fn lower_visual_project_json(content: &str) -> Result<LoweredVisualProject, String> {
    // JSON ограниченно разбирается и полностью проверяется один раз.
    // Десериализуем типизированную модель из того же Value, не повторяя parse строки.
    let mut document = parse_and_validate_visual_graph(content)?;

    // Перед Lowering раскрываем вложенные группы, сохраняя исходные Node/Pin ID.
    if let Some(event_graph) = document.get_mut("eventGraph") {
        expand_collapsed_nodes_in_graph(event_graph, 0)?;
    }
    if let Some(functions) = document.get_mut("functions").and_then(serde_json::Value::as_array_mut) {
        for function in functions {
            expand_collapsed_nodes_in_graph(function, 0)?;
        }
    }
    // Macro Graphs тоже могут содержать Collapse to Nodes / вложенные контейнеры.
    if let Some(macros) = document.get_mut("macros").and_then(serde_json::Value::as_array_mut) {
        for macro_asset in macros {
            expand_collapsed_nodes_in_graph(macro_asset, 0)?;
        }
    }

    // Превращаем Macro Call в Function Call, а Macro Assets — во внутренние
    // функции. Это подключает макросы к уже существующему Typed IR и Pawn Backend.
    expand_macro_calls_in_project_document(&mut document)?;

    let project: VisualProject = serde_json::from_value(document)
        .map_err(|error| format!("IR Lowering: ошибка модели VisualProject: {error}"))?;

    let mut source_map = SourceMap::new();

    // Event Graph gets a deterministic identity.
    let mut graphs = Vec::with_capacity(project.functions.len() + 1);

    graphs.push(lower_graph(
        "eventGraph".to_string(),
        IrGraphKind::Event,
        &project.event_graph.nodes,
        &project.event_graph.connections,
        &mut source_map,
    )?);

    // Function Graph identity is based on stable function ID,
    // not the current array position.
    for function in &project.functions {
        let graph_id = format!("function:{}", function.id);

        graphs.push(lower_graph(
            graph_id,
            IrGraphKind::Function {
                function_id: function.id.clone(),
            },
            &function.nodes,
            &function.connections,
            &mut source_map,
        )?);
    }

    let ir = VisualIr {
        source_version: project.version,
        project_id: project.id,
        project_name: project.name,

        globals: project.globals.iter().map(lower_variable).collect(),

        // Не теряем декларации Struct между JSON-моделью и Rust Backend.
        // Поля переводятся в тот же типизированный слой, что и обычные Pins.
        structs: project
            .structs
            .iter()
            .map(|structure| IrStruct {
                id: structure.id.clone(),
                name: structure.name.clone(),
                fields: structure
                    .fields
                    .iter()
                    .map(|field| IrStructField {
                        id: field.id.clone(),
                        name: field.name.clone(),
                        data_type: IrType::from(field.field_type),
                    })
                    .collect(),
            })
            .collect(),

        functions: project.functions.iter().map(lower_function).collect(),

        graphs,
    };

    // Финальная проверка всего проекта перед передачей Backend.
    // Внутри проверяются графы, функции, переменные и Source Map.
    super::validation::validate_visual_ir(&ir, &source_map)?;

    Ok(LoweredVisualProject { ir, source_map })
}

#[cfg(test)]
mod tests {
    use super::lower_data_inputs;
    use super::{expand_collapsed_nodes_in_graph, lower_expression_graph, lower_pin, lower_visual_project_json};

    use crate::visual::model::{PinDirection, PinType, VisualNode, VisualPin};

    use crate::visual::compiler::ir::{
        ArithmeticOperation, IrDataInput, IrDataInputSource, IrGraphKind, IrOpcode, IrOperation,
        IrPin, IrPinDirection, IrType, OperationId,
    };

    fn test_pin(id: &str, name: &str, data_type: IrType, direction: IrPinDirection) -> IrPin {
        IrPin {
            id: id.to_string(),
            name: name.to_string(),
            data_type,
            direction,
            container_kind: None,
            structure_id: None,
        }
    }

    fn test_operation(
        node_id: &str,
        opcode: IrOpcode,
        pins: Vec<IrPin>,
        data_inputs: Vec<IrDataInput>,
    ) -> IrOperation {
        IrOperation {
            id: OperationId {
                graph_id: "testGraph".to_string(),
                node_id: node_id.to_string(),
                ordinal: 0,
            },
            source_node_id: node_id.to_string(),
            opcode,
            title: "Test".to_string(),
            pins,
            data_inputs,
            pin_values: Default::default(),
            variable_id: None,
            function_id: None,
        }
    }

    #[test]
    fn expands_collapsed_node_and_restores_external_endpoints() {
        let mut graph = serde_json::json!({
            "nodes": [
                { "id": "source", "kind": "var_get" },
                {
                    "id": "collapsed",
                    "kind": "collapsed_nodes",
                    "nestedGraph": {
                        "nodes": [{ "id": "inner", "kind": "math_add" }],
                        "connections": []
                    },
                    "nestedPinMappings": {
                        "outer_in": { "nodeId": "inner", "pinId": "inner_in" },
                        "outer_out": { "nodeId": "inner", "pinId": "inner_out" }
                    }
                },
                { "id": "sink", "kind": "print" }
            ],
            "connections": [
                { "id": "in", "fromNode": "source", "fromPin": "out", "toNode": "collapsed", "toPin": "outer_in" },
                { "id": "out", "fromNode": "collapsed", "fromPin": "outer_out", "toNode": "sink", "toPin": "in" }
            ]
        });

        expand_collapsed_nodes_in_graph(&mut graph, 0)
            .expect("Collapsed Node должен раскрыться перед Lowering");

        let nodes = graph["nodes"].as_array().expect("nodes array");
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().any(|node| node["id"] == "inner"));
        assert!(!nodes.iter().any(|node| node["id"] == "collapsed"));

        let connections = graph["connections"].as_array().expect("connections array");
        assert_eq!(connections.len(), 2);
        assert_eq!(connections[0]["toNode"], "inner");
        assert_eq!(connections[0]["toPin"], "inner_in");
        assert_eq!(connections[1]["fromNode"], "inner");
        assert_eq!(connections[1]["fromPin"], "inner_out");
    }

    #[test]
    fn expands_macro_graph_container_and_restores_boundary_links() {
        let mut graph = serde_json::json!({
            "nodes": [
                { "id": "source", "kind": "var_get" },
                {
                    "id": "macro_node",
                    "kind": "macro",
                    "nestedGraph": {
                        "nodes": [{ "id": "macro_body", "kind": "print" }],
                        "connections": []
                    },
                    "nestedPinMappings": {
                        "macro_input": { "nodeId": "macro_body", "pinId": "body_input" }
                    }
                },
                { "id": "sink", "kind": "print" }
            ],
            "connections": [
                { "id": "macro_link", "fromNode": "source", "fromPin": "out", "toNode": "macro_node", "toPin": "macro_input" }
            ]
        });

        expand_collapsed_nodes_in_graph(&mut graph, 0)
            .expect("Macro Graph должен раскрываться перед Typed IR");

        let nodes = graph["nodes"].as_array().expect("nodes array");
        assert_eq!(nodes.len(), 3);
        assert!(nodes.iter().any(|node| node["id"] == "macro_body"));
        assert!(!nodes.iter().any(|node| node["id"] == "macro_node"));

        let connections = graph["connections"].as_array().expect("connections array");
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0]["toNode"], "macro_body");
        assert_eq!(connections[0]["toPin"], "body_input");
    }

    #[test]
    fn expands_nested_collapsed_nodes_recursively() {
        let mut graph = serde_json::json!({
            "nodes": [{
                "id": "outer",
                "kind": "collapsed_nodes",
                "nestedGraph": {
                    "nodes": [{
                        "id": "inner_container",
                        "kind": "collapsed_nodes",
                        "nestedGraph": {
                            "nodes": [{ "id": "leaf", "kind": "print" }],
                            "connections": []
                        },
                        "nestedPinMappings": {
                            "inner_outer_pin": { "nodeId": "leaf", "pinId": "leaf_pin" }
                        }
                    }],
                    "connections": []
                },
                "nestedPinMappings": {
                    "outer_pin": { "nodeId": "inner_container", "pinId": "inner_outer_pin" }
                }
            }],
            "connections": []
        });

        expand_collapsed_nodes_in_graph(&mut graph, 0)
            .expect("Вложенные Collapse Node должны раскрываться рекурсивно");

        let nodes = graph["nodes"].as_array().expect("nodes array");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0]["id"], "leaf");
    }

    #[test]
    fn rejects_collapsed_graph_without_boundary_mapping() {
        let mut graph = serde_json::json!({
            "nodes": [{
                "id": "collapsed",
                "kind": "collapsed_nodes",
                "nestedGraph": { "nodes": [], "connections": [] }
            }],
            "connections": []
        });

        let result = expand_collapsed_nodes_in_graph(&mut graph, 0);
        assert!(result.is_err());
    }

    #[test]
    fn nested_pure_macros_lower_with_typed_inputs_outputs_and_source_map() {
        let mut document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/visual-codegen-integration.json"
        ))
        .expect("Integration fixture должен быть валидным JSON");

        // Child Macro: принимает Integer и возвращает его без изменения.
        let child_macro = serde_json::json!({
            "id": "macro_child",
            "name": "Child",
            "pure": true,
            "inputs": [
                { "id": "child_input_signature", "name": "Value", "type": "integer", "direction": "input" }
            ],
            "outputs": [
                { "id": "child_output_signature", "name": "Result", "type": "integer", "direction": "output" }
            ],
            "nodes": [
                {
                    "id": "child_entry",
                    "kind": "entry",
                    "x": 80.0,
                    "y": 80.0,
                    "title": "Child",
                    "subtitle": "Entry",
                    "pins": [
                        { "id": "child_entry_then", "name": "Then", "type": "exec", "direction": "output" },
                        { "id": "child_entry_value", "name": "Value", "type": "integer", "direction": "output" }
                    ],
                    "pinValues": {}
                },
                {
                    "id": "child_return",
                    "kind": "return",
                    "x": 320.0,
                    "y": 80.0,
                    "title": "Return",
                    "subtitle": "Child",
                    "pins": [
                        { "id": "child_return_in", "name": "In", "type": "exec", "direction": "input" },
                        { "id": "child_return_result", "name": "Result", "type": "integer", "direction": "input" }
                    ],
                    "pinValues": {}
                }
            ],
            "connections": [
                {
                    "id": "child_exec_to_return",
                    "fromNode": "child_entry",
                    "fromPin": "child_entry_then",
                    "toNode": "child_return",
                    "toPin": "child_return_in"
                },
                {
                    "id": "child_value_to_return",
                    "fromNode": "child_entry",
                    "fromPin": "child_entry_value",
                    "toNode": "child_return",
                    "toPin": "child_return_result"
                }
            ],
            "localVariables": []
        });

        // Parent Macro: передаёт собственный Input во вложенный Child Macro.
        let parent_macro = serde_json::json!({
            "id": "macro_parent",
            "name": "Parent",
            "pure": true,
            "inputs": [
                { "id": "parent_input_signature", "name": "Value", "type": "integer", "direction": "input" }
            ],
            "outputs": [
                { "id": "parent_output_signature", "name": "Result", "type": "integer", "direction": "output" }
            ],
            "nodes": [
                {
                    "id": "parent_entry",
                    "kind": "entry",
                    "x": 80.0,
                    "y": 80.0,
                    "title": "Parent",
                    "subtitle": "Entry",
                    "pins": [
                        { "id": "parent_entry_then", "name": "Then", "type": "exec", "direction": "output" },
                        { "id": "parent_entry_value", "name": "Value", "type": "integer", "direction": "output" }
                    ],
                    "pinValues": {}
                },
                {
                    "id": "parent_child_call",
                    "kind": "macro_call",
                    "title": "Child",
                    "subtitle": "Macro",
                    "macroId": "macro_child",
                    "x": 180.0,
                    "y": 80.0,
                    "pins": [
                        { "id": "parent_child_value", "name": "Value", "type": "integer", "direction": "input", "macroPinId": "child_input_signature" },
                        { "id": "parent_child_result", "name": "Result", "type": "integer", "direction": "output", "macroPinId": "child_output_signature" }
                    ],
                    "pinValues": {}
                },
                {
                    "id": "parent_return",
                    "kind": "return",
                    "x": 520.0,
                    "y": 80.0,
                    "title": "Return",
                    "subtitle": "Parent",
                    "pins": [
                        { "id": "parent_return_in", "name": "In", "type": "exec", "direction": "input" },
                        { "id": "parent_return_result", "name": "Result", "type": "integer", "direction": "input" }
                    ],
                    "pinValues": {}
                }
            ],
            "connections": [
                {
                    "id": "parent_exec_to_return",
                    "fromNode": "parent_entry",
                    "fromPin": "parent_entry_then",
                    "toNode": "parent_return",
                    "toPin": "parent_return_in"
                },
                {
                    "id": "parent_entry_to_child",
                    "fromNode": "parent_entry",
                    "fromPin": "parent_entry_value",
                    "toNode": "parent_child_call",
                    "toPin": "parent_child_value"
                },
                {
                    "id": "parent_child_to_return",
                    "fromNode": "parent_child_call",
                    "fromPin": "parent_child_result",
                    "toNode": "parent_return",
                    "toPin": "parent_return_result"
                }
            ],
            "localVariables": []
        });

        document["macros"] = serde_json::json!([child_macro, parent_macro]);
        document["eventGraph"]["nodes"].as_array_mut().expect("Event Graph nodes").push(
            serde_json::json!({
                "id": "event_parent_call",
                "kind": "macro_call",
                "title": "Parent",
                "subtitle": "Macro",
                "macroId": "macro_parent",
                "x": 1800.0,
                "y": 120.0,
                "pins": [
                    { "id": "event_parent_value", "name": "Value", "type": "integer", "direction": "input", "macroPinId": "parent_input_signature" },
                    { "id": "event_parent_result", "name": "Result", "type": "integer", "direction": "output", "macroPinId": "parent_output_signature" }
                ],
                "pinValues": {}
            })
        );

        let lowered = lower_visual_project_json(&document.to_string())
            .expect("Pure Macro и вложенный Macro Call должны проходить Typed IR Lowering");

        let child_id = "__samp_engine_macro__macro_child";
        let parent_id = "__samp_engine_macro__macro_parent";
        assert!(lowered.ir.functions.iter().any(|function| {
            function.id == child_id && function.pure && function.inputs.len() == 1 && function.outputs.len() == 1
        }));
        assert!(lowered.ir.functions.iter().any(|function| {
            function.id == parent_id && function.pure && function.inputs.len() == 1 && function.outputs.len() == 1
        }));

        let parent_graph = lowered.ir.graphs.iter()
            .find(|graph| graph.id == format!("function:{parent_id}"))
            .expect("Parent Macro должен стать отдельной IR Function");
        let nested_call = parent_graph.operations.iter()
            .find(|operation| operation.source_node_id == "parent_child_call")
            .expect("Вложенный Child Macro должен сохраниться в Parent Graph");
        assert!(matches!(
            &nested_call.opcode,
            IrOpcode::FunctionCall { function_id: Some(id), .. } if id == child_id
        ));

        let event_call = lowered.ir.graphs[0].operations.iter()
            .find(|operation| operation.source_node_id == "event_parent_call")
            .expect("Event Graph должен содержать вызов Parent Macro");
        assert!(matches!(
            &event_call.opcode,
            IrOpcode::FunctionCall { function_id: Some(id), .. } if id == parent_id
        ));

        let parent_entry_id = OperationId {
            graph_id: format!("function:{parent_id}"),
            node_id: "parent_entry".to_string(),
            ordinal: 0,
        };
        assert_eq!(
            lowered.source_map.get(&parent_entry_id).map(|origin| origin.node_id.as_str()),
            Some("parent_entry")
        );
    }

    #[test]
    fn macro_calls_lower_to_internal_function_calls_with_source_ownership() {
        let mut document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/visual-codegen-integration.json"
        ))
        .expect("Integration fixture должен быть валидным JSON");

        let macro_asset = serde_json::json!({
            "id": "macro_notify",
            "name": "Notify",
            "pure": false,
            "inputs": [],
            "outputs": [],
            "nodes": [
                {
                    "id": "macro_entry",
                    "kind": "entry",
                    "title": "Notify",
                    "subtitle": "Entry",
                    "x": 80.0,
                    "y": 80.0,
                    "pins": [{ "id": "macro_entry_then", "name": "Then", "type": "exec", "direction": "output" }],
                    "pinValues": {}
                },
                {
                    "id": "macro_return",
                    "kind": "return",
                    "title": "Return",
                    "subtitle": "Notify",
                    "x": 320.0,
                    "y": 80.0,
                    "pins": [{ "id": "macro_return_in", "name": "In", "type": "exec", "direction": "input" }],
                    "pinValues": {}
                }
            ],
            "connections": [{
                "id": "macro_entry_to_return",
                "fromNode": "macro_entry",
                "fromPin": "macro_entry_then",
                "toNode": "macro_return",
                "toPin": "macro_return_in"
            }],
            "localVariables": []
        });
        document["macros"] = serde_json::json!([macro_asset]);
        document["eventGraph"]["nodes"].as_array_mut().expect("nodes array").push(
            serde_json::json!({
                "id": "macro_call_notify",
                "kind": "macro_call",
                "title": "Notify",
                "subtitle": "Macro",
                "macroId": "macro_notify",
                "x": 1800.0,
                "y": 80.0,
                "pins": [
                    { "id": "macro_call_in", "name": "In", "type": "exec", "direction": "input" },
                    { "id": "macro_call_then", "name": "Then", "type": "exec", "direction": "output" }
                ],
                "pinValues": {}
            })
        );

        let lowered = lower_visual_project_json(&document.to_string())
            .expect("Macro Call должен пройти полное преобразование в Typed IR");
        let macro_function_id = "__samp_engine_macro__macro_notify";
        assert!(lowered.ir.functions.iter().any(|function| function.id == macro_function_id));
        assert!(lowered.ir.graphs.iter().any(|graph| {
            graph.id == format!("function:{macro_function_id}")
        }));

        let macro_call = lowered.ir.graphs[0]
            .operations
            .iter()
            .find(|operation| operation.source_node_id == "macro_call_notify")
            .expect("Macro Call должен стать IR Operation");
        assert!(matches!(
            &macro_call.opcode,
            IrOpcode::FunctionCall { function_id: Some(id), .. } if id == macro_function_id
        ));
        assert_eq!(
            lowered.source_map.get(&macro_call.id).map(|origin| origin.node_id.as_str()),
            Some("macro_call_notify")
        );

        let macro_entry_id = OperationId {
            graph_id: format!("function:{macro_function_id}"),
            node_id: "macro_entry".to_string(),
            ordinal: 0,
        };
        assert_eq!(
            lowered.source_map.get(&macro_entry_id).map(|origin| origin.node_id.as_str()),
            Some("macro_entry")
        );
    }

    #[test]
    fn lowers_codegen_integration_fixture_to_typed_ir() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered = lower_visual_project_json(content)
            .expect("Integration fixture должен преобразовываться в IR");

        assert_eq!(lowered.ir.source_version, 1);
        assert_eq!(lowered.ir.graphs[0].id, "eventGraph");

        assert!(
            !lowered.ir.graphs[0].operations.is_empty(),
            "Event Graph должен содержать операции"
        );

        assert!(
            !lowered.source_map.is_empty(),
            "Для операций должен существовать Source Map"
        );
    }

    #[test]
    fn lowers_blueprint_struct_definitions_into_typed_ir() {
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tests/fixtures/visual-codegen-integration.json"))
                .expect("Integration fixture должен быть валидным JSON");

        document["structs"] = serde_json::json!([
            {
                "id": "struct_player_state",
                "name": "PlayerState",
                "fields": [
                    { "id": "field_health", "name": "Health", "type": "integer" },
                    { "id": "field_position", "name": "Position", "type": "vector" },
                    { "id": "field_rotation", "name": "Rotation", "type": "rotator" }
                ]
            }
        ]);

        let lowered = lower_visual_project_json(&document.to_string())
            .expect("Blueprint Struct должен проходить Lowering");

        assert_eq!(lowered.ir.structs.len(), 1);
        assert_eq!(lowered.ir.structs[0].id, "struct_player_state");
        assert_eq!(lowered.ir.structs[0].name, "PlayerState");
        assert_eq!(lowered.ir.structs[0].fields.len(), 3);
        assert_eq!(lowered.ir.structs[0].fields[0].data_type, IrType::Integer);
        assert_eq!(lowered.ir.structs[0].fields[1].data_type, IrType::Vector3);
        assert_eq!(lowered.ir.structs[0].fields[2].data_type, IrType::Rotator);
    }

    #[test]
    fn function_graph_ids_are_stable() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        for function in &lowered.ir.functions {
            let expected_id = format!("function:{}", function.id);

            assert!(
                lowered
                    .ir
                    .graphs
                    .iter()
                    .any(|graph| { graph.id == expected_id }),
                "Не найден Graph ID функции {}",
                function.id
            );
        }
    }

    #[test]
    fn lowers_expression_graph_for_math_nodes() {
        let operation = test_operation(
            "math_add",
            IrOpcode::Arithmetic(ArithmeticOperation::Add),
            vec![
                test_pin("input_a", "A", IrType::Integer, IrPinDirection::Input),
                test_pin("input_b", "B", IrType::Integer, IrPinDirection::Input),
                test_pin(
                    "output_result",
                    "Result",
                    IrType::Integer,
                    IrPinDirection::Output,
                ),
            ],
            vec![
                IrDataInput {
                    target_pin_id: "input_a".to_string(),
                    data_type: IrType::Integer,
                    source: IrDataInputSource::Literal {
                        value: "10".to_string(),
                    },
                },
                IrDataInput {
                    target_pin_id: "input_b".to_string(),
                    data_type: IrType::Integer,
                    source: IrDataInputSource::Literal {
                        value: "20".to_string(),
                    },
                },
            ],
        );

        let graph = lower_expression_graph("testGraph", &IrGraphKind::Event, &[operation]);

        assert_eq!(
            graph.expressions.len(),
            1,
            "Arithmetic Node должен создать одно выражение"
        );

        assert!(
            matches!(
                &graph.expressions[0].kind,
                super::super::ir::IrExpressionKind::Operation {
                    opcode: IrOpcode::Arithmetic(ArithmeticOperation::Add),
                    operands,
                } if operands.len() == 2
            ),
            "Add должен создать Expression с двумя операндами"
        );
    }

    #[test]
    fn lowers_event_parameters_to_expression_values() {
        let operation = test_operation(
            "event_connect",
            IrOpcode::Event {
                kind: "event_connect".to_string(),
            },
            vec![
                test_pin(
                    "event_then",
                    "Then",
                    IrType::Execution,
                    IrPinDirection::Output,
                ),
                test_pin(
                    "event_playerid",
                    "playerid",
                    IrType::Integer,
                    IrPinDirection::Output,
                ),
            ],
            Vec::new(),
        );

        let graph = lower_expression_graph("testGraph", &IrGraphKind::Event, &[operation]);

        assert_eq!(
            graph.expressions.len(),
            1,
            "Event Data Output должен создать одно выражение"
        );

        assert!(
            matches!(
                &graph.expressions[0].kind,
                super::super::ir::IrExpressionKind::EventParameter {
                    event_kind,
                    parameter_name,
                } if event_kind == "event_connect"
                    && parameter_name == "playerid"
            ),
            "Event Output должен стать EventParameter"
        );
    }

    #[test]
    fn lowers_function_entry_parameters_to_explicit_expression_values() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        for function in &lowered.ir.functions {
            let graph_id = format!("function:{}", function.id);

            let graph = lowered
                .ir
                .graphs
                .iter()
                .find(|graph| graph.id == graph_id)
                .expect("Function Graph должен существовать");

            let entry_operation = graph
                .operations
                .iter()
                .find(|operation| matches!(&operation.opcode, super::super::ir::IrOpcode::Entry))
                .expect("Function Graph должен содержать Entry");

            let entry_expressions = graph
                .expressions
                .expressions
                .iter()
                .filter(|expression| expression.id.node_id == entry_operation.source_node_id)
                .collect::<Vec<_>>();

            assert_eq!(
                entry_expressions.len(),
                function.inputs.len(),
                "Количество Entry Expressions должно соответствовать входным параметрам {}",
                function.name
            );

            for parameter in &function.inputs {
                let expression = entry_expressions
                    .iter()
                    .find(|expression| {
                        expression.data_type == parameter.data_type
                            && matches!(
                                &expression.kind,
                                super::super::ir::IrExpressionKind::EntryParameter {
                                    parameter_name,
                                    ..
                                } if parameter_name == &parameter.name
                            )
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "Не найден Entry Parameter {} функции {}",
                            parameter.name, function.name
                        );
                    });

                assert_eq!(
                    expression.data_type, parameter.data_type,
                    "Тип Entry Parameter должен совпадать с типом Function Input"
                );

                match &expression.kind {
                    super::super::ir::IrExpressionKind::EntryParameter {
                        function_id,
                        parameter_name,
                    } => {
                        assert_eq!(
                            function_id, &function.id,
                            "Entry Parameter должен принадлежать своей функции"
                        );

                        assert_eq!(parameter_name, &parameter.name);
                    }

                    _ => panic!(
                        "Входной параметр {} должен иметь EntryParameter Kind",
                        parameter.name
                    ),
                }
            }
        }
    }

    #[test]
    fn lowers_control_flow_entry_points() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        let event_graph = &lowered.ir.graphs[0];

        assert!(
            !event_graph.control_flow.entry_blocks.is_empty(),
            "Event Graph должен содержать Entry Points"
        );

        for function in &lowered.ir.functions {
            let graph_id = format!("function:{}", function.id);

            let graph = lowered
                .ir
                .graphs
                .iter()
                .find(|graph| graph.id == graph_id)
                .expect("Function Graph должен существовать");

            assert!(
                !graph.control_flow.entry_blocks.is_empty(),
                "Function Graph {} должен содержать Entry Point",
                function.name
            );
        }
    }

    #[test]
    fn lowers_branch_to_conditional_terminator() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        let has_branch = lowered.ir.graphs.iter().any(|graph| {
            graph.control_flow.blocks.iter().any(|block| {
                matches!(
                    block.terminator,
                    super::super::ir::IrTerminator::Branch { .. }
                )
            })
        });

        assert!(
            has_branch,
            "Branch должен преобразовываться в Conditional Terminator"
        );
    }

    #[test]
    fn lowers_sequence_to_ordered_terminator() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        let sequence = lowered
            .ir
            .graphs
            .iter()
            .flat_map(|graph| graph.control_flow.blocks.iter())
            .find_map(|block| match &block.terminator {
                super::super::ir::IrTerminator::Sequence { targets } => Some(targets),
                _ => None,
            });

        let sequence = sequence.expect("Sequence должен преобразовываться в Sequence Terminator");

        assert!(
            sequence.len() >= 2,
            "Sequence должен сохранять несколько выходов"
        );
    }

    #[test]
    fn control_flow_blocks_preserve_source_operation_ids() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        for graph in &lowered.ir.graphs {
            for block in &graph.control_flow.blocks {
                assert!(
                    graph
                        .operations
                        .iter()
                        .any(|operation| { operation.id == block.operation_id }),
                    "Basic Block должен ссылаться на существующую операцию"
                );
            }
        }
    }

    #[test]
    fn expression_ids_are_unique_inside_graph() {
        let content = include_str!("../../../../tests/fixtures/visual-codegen-integration.json");

        let lowered =
            lower_visual_project_json(content).expect("Fixture должен успешно lower-иться");

        for graph in &lowered.ir.graphs {
            let mut ids = std::collections::HashSet::new();

            for expression in &graph.expressions.expressions {
                assert!(
                    ids.insert(expression.id.clone()),
                    "Expression ID должен быть уникальным: {:?}",
                    expression.id
                );
            }
        }
    }

    #[test]
    fn lowers_typed_structure_handle_metadata_into_ir() {
        // Structure identity должна пережить переход Visual Model -> Typed IR.
        let pin = VisualPin {
            id: "structure_ref".to_string(),
            name: "Structure".to_string(),
            pin_type: PinType::Wildcard,
            direction: PinDirection::Input,
            container_kind: Some(crate::visual::model::PinContainerKind::Structure),
            structure_id: Some("player_stats".to_string()),
        };

        let lowered = lower_pin(&pin);

        assert_eq!(lowered.container_kind, Some(crate::visual::model::PinContainerKind::Structure));
        assert_eq!(lowered.structure_id.as_deref(), Some("player_stats"));
        assert_eq!(lowered.id, "structure_ref");
    }

    #[test]
    fn lowers_missing_data_inputs_using_frontend_defaults() {
        let cases = [
            ("boolean", PinType::Boolean, "false"),
            ("integer", PinType::Integer, "0"),
            ("float", PinType::Float, "0.0"),
            ("string", PinType::String, ""),
            ("vector", PinType::Vector, "0.0, 0.0, 0.0"),
            ("vector2d", PinType::Vector2d, "0.0, 0.0"),
            ("rotator", PinType::Rotator, "0.0, 0.0, 0.0"),
            ("transform", PinType::Transform, "0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0"),
        ];

        let pins = cases
            .iter()
            .map(|(id, pin_type, _)| VisualPin {
                id: (*id).to_string(),
                name: (*id).to_string(),
                pin_type: *pin_type,
                direction: PinDirection::Input,
                container_kind: None,
                structure_id: None,
            })
            .collect();

        let node = VisualNode {
            id: "node_print".into(),
            kind: "print".into(),
            title: "print".into(),
            subtitle: None,
            x: 0.0,
            y: 0.0,
            pins,
            var_id: None,
            function_id: None,
            pin_values: Default::default(),
        };

        let lowered_pins = node.pins.iter().map(lower_pin).collect::<Vec<_>>();
        let inputs = lower_data_inputs(&node, &[], &lowered_pins);

        assert_eq!(
            inputs.len(),
            cases.len(),
            "Все Data Pins должны получить IR Input"
        );

        for ((expected_id, _, expected_value), input) in cases.iter().zip(&inputs) {
            assert_eq!(&input.target_pin_id, expected_id, "Неверный Target Pin");

            match &input.source {
                IrDataInputSource::Literal { value } => {
                    assert_eq!(
                        value, expected_value,
                        "Неверное значение по умолчанию для {expected_id}"
                    );
                }

                other => {
                    panic!("Pin {expected_id} должен получить Literal, получено: {other:?}");
                }
            }
        }
    }
}
