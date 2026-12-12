use std::collections::HashMap;

use crate::visual::model::{
    PinType,
    VisualFunction,
    VisualPin,
    VisualProject,
    VisualVariable,
    VariableScope,
};

use crate::visual::validator::validate_visual_graph_content;

use super::ir::{
    IrDataInput,
    IrDataInputSource,
    IrEdge,
    IrEdgeKind,
    IrFunction,
    IrGraph,
    IrGraphKind,
    IrOpcode,
    IrOperation,
    IrPin,
    IrPinDirection,
    IrType,
    IrVariable,
    IrVariableScope,
    OperationId,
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
    }
}

/// Преобразует входные Data Pins в типизированные операнды IR.
///
/// Приоритет источников:
/// 1. Подключённое соединение.
/// 2. Значение по умолчанию.
/// 3. Unbound.
///
/// Подключённое соединение всегда имеет приоритет над сохранённым
/// значением по умолчанию, чтобы устаревший pinValues не влиял
/// на семантику графа.
fn lower_data_inputs(
    node: &crate::visual::model::VisualNode,
    connections: &[crate::visual::model::VisualConnection],
) -> Vec<IrDataInput> {
    use crate::visual::model::{PinDirection, PinType};

    node.pins
        .iter()
        .filter(|pin| {
            pin.direction == PinDirection::Input
                && pin.pin_type != PinType::Exec
        })
        .map(|pin| {
            let source = connections
                .iter()
                .find(|connection| {
                    connection.to_node == node.id
                        && connection.to_pin == pin.id
                })
                .map(|connection| {
                    IrDataInputSource::Connection {
                        source_node_id: connection.from_node.clone(),
                        source_pin_id: connection.from_pin.clone(),
                    }
                })
                .or_else(|| {
                    node.pin_values
                        .get(&pin.id)
                        .map(|value| {
                            IrDataInputSource::Literal {
                                value: value.clone(),
                            }
                        })
                })
                .unwrap_or(IrDataInputSource::Unbound);

            IrDataInput {
                target_pin_id: pin.id.clone(),
                data_type: IrType::from(pin.pin_type),
                source,
            }
        })
        .collect()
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
    }
}

fn lower_function(function: &VisualFunction) -> IrFunction {
    IrFunction {
        id: function.id.clone(),
        name: function.name.clone(),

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

        operations.push(IrOperation {
            id: operation_id,
            source_node_id: node.id.clone(),
            opcode: IrOpcode::from_visual_node(node),
            title: node.title.clone(),

            pins: node.pins.iter().map(lower_pin).collect(),

            data_inputs: lower_data_inputs(node, connections),

            pin_values: node.pin_values.clone(),

            variable_id: node.var_id.clone(),
            function_id: node.function_id.clone(),
        });
    }

    // ---------------------------------------------------------------------
    // CONNECTIONS -> TYPED EDGES
    // ---------------------------------------------------------------------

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

        if source_pin.pin_type != target_pin.pin_type {
            return Err(format!(
                "IR Lowering: несовместимые типы соединения {}",
                connection.id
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

    Ok(IrGraph {
        id: graph_id,
        kind: graph_kind,
        operations,
        edges,
    })
}

/// Выполняет полную проверку VisualProject и преобразует его
/// в типизированный Graph IR.
///
/// Входная JSON-схема остаётся совместимой с VisualProject v1.
///
/// IR не зависит от Svelte, TypeScript Codegen и Pawn Backend.
pub fn lower_visual_project_json(content: &str) -> Result<LoweredVisualProject, String> {
    // Structural and semantic validation must happen first.
    validate_visual_graph_content(content)?;

    let project: VisualProject = serde_json::from_str(content)
        .map_err(|error| format!("IR Lowering: ошибка модели VisualProject: {error}"))?;

    if project.version != 1 {
        return Err(format!(
            "IR Lowering: неподдерживаемая версия VisualProject {}",
            project.version
        ));
    }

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

        functions: project.functions.iter().map(lower_function).collect(),

        graphs,
    };

    Ok(LoweredVisualProject { ir, source_map })
}

#[cfg(test)]
mod tests {
    use super::lower_visual_project_json;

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
}
