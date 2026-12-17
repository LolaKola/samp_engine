use std::collections::HashMap;

use super::super::ir::{IrGraphKind, IrOpcode, IrOperation, IrPinDirection, IrType, VisualIr};

use super::super::source_map::SourceMap;

use super::backend_diagnostic;
use super::control_flow::PawnControlFlowEmitter;
use super::writer::PawnWriter;

use crate::diagnostics::Diagnostic;

type EventParameter = (&'static str, IrType);

/// Контракт одного параметра SA-MP callback.
#[derive(Debug, Clone, Copy)]
struct EventCallbackSpec {
    kind: &'static str,
    signature: &'static str,
    default_return: &'static str,
    parameters: &'static [EventParameter],
}

// -----------------------------------------------------------------------------
// EVENT PARAMETER CONTRACTS
// -----------------------------------------------------------------------------

const PARAM_NONE: &[EventParameter] = &[];

const PARAM_PLAYER: &[EventParameter] = &[("playerid", IrType::Integer)];

const PARAM_PLAYER_CLASS: &[EventParameter] =
    &[("playerid", IrType::Integer), ("classid", IrType::Integer)];

const PARAM_PLAYER_REASON: &[EventParameter] =
    &[("playerid", IrType::Integer), ("reason", IrType::Integer)];

const PARAM_PLAYER_DEATH: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("killerid", IrType::Integer),
    ("reason", IrType::Integer),
];

const PARAM_PLAYER_TEXT: &[EventParameter] =
    &[("playerid", IrType::Integer), ("text", IrType::String)];

const PARAM_PLAYER_COMMAND: &[EventParameter] =
    &[("playerid", IrType::Integer), ("cmdtext", IrType::String)];

const PARAM_PLAYER_STATE: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("newstate", IrType::Integer),
    ("oldstate", IrType::Integer),
];

const PARAM_PLAYER_ENTER_VEHICLE: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("vehicleid", IrType::Integer),
    ("ispassenger", IrType::Boolean),
];

const PARAM_PLAYER_DIALOG: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("dialogid", IrType::Integer),
    ("response", IrType::Boolean),
    ("listitem", IrType::Integer),
    ("inputtext", IrType::String),
];

const PARAM_PLAYER_KEYS: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("newkeys", IrType::Integer),
    ("oldkeys", IrType::Integer),
];

const PARAM_VEHICLE: &[EventParameter] = &[("vehicleid", IrType::Integer)];

const PARAM_VEHICLE_DEATH: &[EventParameter] = &[
    ("vehicleid", IrType::Integer),
    ("killerid", IrType::Integer),
];

const PARAM_PLAYER_VEHICLE: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("vehicleid", IrType::Integer),
];

const PARAM_RCON: &[EventParameter] = &[("cmd", IrType::String)];

const PARAM_CLICK_PLAYER: &[EventParameter] = &[
    ("playerid", IrType::Integer),
    ("clickedplayerid", IrType::Integer),
    ("source", IrType::Integer),
];

// -----------------------------------------------------------------------------
// SA-MP EVENT CALLBACK REGISTRY
// -----------------------------------------------------------------------------
//
// Сигнатуры и значения fallback return соответствуют старому
// TypeScript Codegen EVENT_MAP.
//
// Важно:
// - event_command по умолчанию возвращает 0;
// - остальные callbacks по умолчанию возвращают 1;
// - типы параметров используются для проверки Visual Graph;
// - сами callback signatures сохраняют штатный SA-MP ABI.
//

const EVENT_CALLBACKS: &[EventCallbackSpec] = &[
    EventCallbackSpec {
        kind: "event_init",
        signature: "public OnGameModeInit()",
        default_return: "1",
        parameters: PARAM_NONE,
    },
    EventCallbackSpec {
        kind: "event_exit",
        signature: "public OnGameModeExit()",
        default_return: "1",
        parameters: PARAM_NONE,
    },
    EventCallbackSpec {
        kind: "event_request_class",
        signature: "public OnPlayerRequestClass(playerid, classid)",
        default_return: "1",
        parameters: PARAM_PLAYER_CLASS,
    },
    EventCallbackSpec {
        kind: "event_connect",
        signature: "public OnPlayerConnect(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_disconnect",
        signature: "public OnPlayerDisconnect(playerid, reason)",
        default_return: "1",
        parameters: PARAM_PLAYER_REASON,
    },
    EventCallbackSpec {
        kind: "event_spawn",
        signature: "public OnPlayerSpawn(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_death",
        signature: "public OnPlayerDeath(playerid, killerid, reason)",
        default_return: "1",
        parameters: PARAM_PLAYER_DEATH,
    },
    EventCallbackSpec {
        kind: "event_text",
        signature: "public OnPlayerText(playerid, text[])",
        default_return: "1",
        parameters: PARAM_PLAYER_TEXT,
    },
    EventCallbackSpec {
        kind: "event_command",
        signature: "public OnPlayerCommandText(playerid, cmdtext[])",
        default_return: "0",
        parameters: PARAM_PLAYER_COMMAND,
    },
    EventCallbackSpec {
        kind: "event_state",
        signature: "public OnPlayerStateChange(playerid, newstate, oldstate)",
        default_return: "1",
        parameters: PARAM_PLAYER_STATE,
    },
    EventCallbackSpec {
        kind: "event_enter_vehicle",
        signature: "public OnPlayerEnterVehicle(playerid, vehicleid, ispassenger)",
        default_return: "1",
        parameters: PARAM_PLAYER_ENTER_VEHICLE,
    },
    EventCallbackSpec {
        kind: "event_dialog",
        signature: "public OnDialogResponse(playerid, dialogid, response, listitem, inputtext[])",
        default_return: "1",
        parameters: PARAM_PLAYER_DIALOG,
    },
    EventCallbackSpec {
        kind: "event_key",
        signature: "public OnPlayerKeyStateChange(playerid, newkeys, oldkeys)",
        default_return: "1",
        parameters: PARAM_PLAYER_KEYS,
    },
    EventCallbackSpec {
        kind: "event_update",
        signature: "public OnPlayerUpdate(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_vehicle_spawn",
        signature: "public OnVehicleSpawn(vehicleid)",
        default_return: "1",
        parameters: PARAM_VEHICLE,
    },
    EventCallbackSpec {
        kind: "event_vehicle_death",
        signature: "public OnVehicleDeath(vehicleid, killerid)",
        default_return: "1",
        parameters: PARAM_VEHICLE_DEATH,
    },
    EventCallbackSpec {
        kind: "event_exit_vehicle",
        signature: "public OnPlayerExitVehicle(playerid, vehicleid)",
        default_return: "1",
        parameters: PARAM_PLAYER_VEHICLE,
    },
    EventCallbackSpec {
        kind: "event_checkpoint",
        signature: "public OnPlayerEnterCheckpoint(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_leave_cp",
        signature: "public OnPlayerLeaveCheckpoint(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_rcon",
        signature: "public OnRconCommand(cmd[])",
        default_return: "1",
        parameters: PARAM_RCON,
    },
    EventCallbackSpec {
        kind: "event_request_spawn",
        signature: "public OnPlayerRequestSpawn(playerid)",
        default_return: "1",
        parameters: PARAM_PLAYER,
    },
    EventCallbackSpec {
        kind: "event_click_player",
        signature: "public OnPlayerClickPlayer(playerid, clickedplayerid, source)",
        default_return: "1",
        parameters: PARAM_CLICK_PLAYER,
    },
];

/// Возвращает контракт SA-MP callback по типу Visual Event.
fn event_callback_spec(kind: &str) -> Option<&'static EventCallbackSpec> {
    EVENT_CALLBACKS
        .iter()
        .find(|callback| callback.kind == kind)
}

/// Проверяет, поддерживается ли событие Rust Pawn Backend.
///
/// Используется также Backend Preflight, чтобы список событий
/// не дублировался в нескольких местах.
pub(super) fn is_supported_event(kind: &str) -> bool {
    event_callback_spec(kind).is_some()
}

/// Создаёт диагностику с привязкой к исходному Event Node.
fn event_diagnostic(operation: &IrOperation, code: &str, message: impl Into<String>) -> Diagnostic {
    backend_diagnostic(code, message).with_graph_context(
        operation.id.graph_id.clone(),
        Some(operation.source_node_id.clone()),
    )
}

/// Проверяет соответствие Event Node контракту SA-MP callback.
///
/// Проверяется:
/// - наличие единственного Exec Output `Then`;
/// - наличие всех ожидаемых Data Outputs;
/// - порядок параметров;
/// - имена параметров;
/// - типы параметров.
pub(super) fn validate_event_operation(operation: &IrOperation) -> Result<(), Diagnostic> {
    let IrOpcode::Event { kind } = &operation.opcode else {
        return Ok(());
    };

    let Some(spec) = event_callback_spec(kind) else {
        return Err(event_diagnostic(
            operation,
            "VISUAL_BACKEND_UNSUPPORTED_EVENT",
            format!("Событие {} пока не поддерживается Pawn Backend", kind),
        ));
    };

    let exec_outputs = operation
        .pins
        .iter()
        .filter(|pin| pin.direction == IrPinDirection::Output && pin.data_type == IrType::Execution)
        .collect::<Vec<_>>();

    if exec_outputs.len() != 1 || exec_outputs[0].name != "Then" {
        return Err(event_diagnostic(
            operation,
            "VISUAL_BACKEND_INVALID_EVENT_EXEC_PIN",
            format!(
                "Event {} должен содержать один Exec Output с именем Then",
                kind
            ),
        ));
    }

    let actual_parameters = operation
        .pins
        .iter()
        .filter(|pin| pin.direction == IrPinDirection::Output && pin.data_type != IrType::Execution)
        .collect::<Vec<_>>();

    let parameters_match = actual_parameters.len() == spec.parameters.len()
        && actual_parameters.iter().zip(spec.parameters.iter()).all(
            |(actual, (expected_name, expected_type))| {
                actual.name == *expected_name && actual.data_type == *expected_type
            },
        );

    if !parameters_match {
        let expected = spec
            .parameters
            .iter()
            .map(|(name, data_type)| format!("{}: {:?}", name, data_type))
            .collect::<Vec<_>>()
            .join(", ");

        let actual = actual_parameters
            .iter()
            .map(|pin| format!("{}: {:?}", pin.name, pin.data_type))
            .collect::<Vec<_>>()
            .join(", ");

        return Err(event_diagnostic(
            operation,
            "VISUAL_BACKEND_INVALID_EVENT_SIGNATURE",
            format!(
                "Event {} не соответствует контракту {}. Ожидались [{}], получены [{}]",
                kind, spec.signature, expected, actual
            ),
        ));
    }

    Ok(())
}

/// Генератор публичных SA-MP Event Callbacks.
///
/// Генерирует:
/// - public callback signature;
/// - тело callback через PawnControlFlowEmitter;
/// - fallback return согласно SA-MP callback contract.
///
/// Несколько Event Nodes одного типа объединяются в один public callback.
pub struct PawnEventCallbackEmitter;

impl PawnEventCallbackEmitter {
    /// Генерирует все Event Callbacks из Event Graph.
    ///
    /// Порядок callbacks соответствует порядку первого появления
    /// каждого события в Visual Graph.
    pub fn emit(
        ir: &VisualIr,
        source_map: &SourceMap,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        let event_graph = ir
            .graphs
            .iter()
            .find(|graph| matches!(&graph.kind, IrGraphKind::Event))
            .ok_or_else(|| {
                vec![backend_diagnostic(
                    "VISUAL_BACKEND_EVENT_GRAPH_NOT_FOUND",
                    "Visual IR не содержит Event Graph",
                )]
            })?;

        // Vec сохраняет порядок callbacks, HashMap используется только
        // для быстрого поиска уже созданной группы одинаковых событий.
        let mut callbacks = Vec::<(&'static EventCallbackSpec, Vec<String>)>::new();

        let mut callback_indices = HashMap::<String, usize>::new();

        let mut diagnostics = Vec::new();

        for operation in &event_graph.operations {
            let IrOpcode::Event { kind } = &operation.opcode else {
                continue;
            };

            let Some(spec) = event_callback_spec(kind) else {
                diagnostics.push(event_diagnostic(
                    operation,
                    "VISUAL_BACKEND_UNSUPPORTED_EVENT",
                    format!("Событие {} пока не поддерживается Pawn Backend", kind),
                ));

                continue;
            };

            if let Err(diagnostic) = validate_event_operation(operation) {
                diagnostics.push(diagnostic);
                continue;
            }

            if let Some(index) = callback_indices.get(kind).copied() {
                callbacks[index].1.push(operation.source_node_id.clone());
            } else {
                let index = callbacks.len();

                callback_indices.insert(kind.clone(), index);

                callbacks.push((spec, vec![operation.source_node_id.clone()]));
            }
        }

        if !diagnostics.is_empty() {
            return Err(diagnostics);
        }

        if callbacks.is_empty() {
            return Ok(());
        }

        let mut control_flow = PawnControlFlowEmitter::new(ir, &event_graph.id, source_map)
            .map_err(|diagnostic| vec![diagnostic])?;

        for (callback_index, (spec, event_node_ids)) in callbacks.iter().enumerate() {
            writer.push_line(spec.signature);
            writer.push_line("{");

            // Каждый Event Node является отдельным CFG Entry Point.
            // Если несколько Event Nodes имеют один kind, их тела
            // последовательно размещаются в одном public callback.
            for event_node_id in event_node_ids {
                control_flow
                    .emit_entry(event_node_id, writer, "    ")
                    .map_err(|diagnostic| vec![diagnostic])?;
            }

            // Fallback нужен для путей, которые дошли до конца callback
            // без явного Return Node.
            writer.push_line(format!("    return {};", spec.default_return));

            writer.push_line("}");

            if callback_index + 1 < callbacks.len() {
                writer.push_blank_line();
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{event_callback_spec, PawnEventCallbackEmitter, EVENT_CALLBACKS};

    use crate::visual::compiler::ir::{IrGraphKind, IrOpcode, IrPin, IrPinDirection, IrType};

    use crate::visual::compiler::backend::PawnWriter;
    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    const EVENT_PARITY_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/pawn-event-callback-parity.json");

    #[test]
    fn emits_event_callback_with_public_signature_and_fallback() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let mut writer = PawnWriter::new();

        PawnEventCallbackEmitter::emit(&lowered.ir, &lowered.source_map, &mut writer)
            .expect("Event Callback Emitter должен обработать fixture");

        let generated = writer.finish().code;

        assert!(
            generated.starts_with("public OnGameModeInit()\n{"),
            "Должна быть создана публичная сигнатура OnGameModeInit"
        );

        assert!(
            generated.contains("print(\"Sequence output 0\");"),
            "Тело Event Callback должно проходить через Control Flow Emitter"
        );

        assert!(
            generated.contains("return 1;"),
            "Для OnGameModeInit должен генерироваться fallback return 1"
        );
    }

    #[test]
    fn groups_duplicate_event_nodes_into_one_callback() {
        let mut project: serde_json::Value =
            serde_json::from_str(FIXTURE).expect("Fixture должен быть корректным JSON");

        let mut duplicate = project["eventGraph"]["nodes"][0].clone();

        duplicate["id"] = serde_json::Value::String("event_init_duplicate".to_string());

        for (index, pin) in duplicate["pins"]
            .as_array_mut()
            .expect("Event Node должен содержать pins")
            .iter_mut()
            .enumerate()
        {
            pin["id"] = serde_json::Value::String(format!("event_init_duplicate_pin_{}", index));
        }

        project["eventGraph"]["nodes"]
            .as_array_mut()
            .expect("Event Graph должен содержать nodes")
            .push(duplicate);

        let json = serde_json::to_string(&project)
            .expect("Тестовый Visual Project должен сериализоваться");

        let lowered = lower_visual_project_json(&json)
            .expect("Проект с двумя Event Nodes должен lower-иться");

        let mut writer = PawnWriter::new();

        PawnEventCallbackEmitter::emit(&lowered.ir, &lowered.source_map, &mut writer)
            .expect("Одинаковые события должны объединяться");

        let generated = writer.finish().code;

        assert_eq!(
            generated.matches("public OnGameModeInit()").count(),
            1,
            "Два event_init должны создавать один public callback"
        );
    }

    #[test]
    fn rejects_event_with_invalid_parameter_layout() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let event_graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| matches!(&graph.kind, IrGraphKind::Event))
            .expect("Event Graph должен существовать");

        let event_operation = event_graph
            .operations
            .iter_mut()
            .find(|operation| matches!(&operation.opcode, IrOpcode::Event { .. }))
            .expect("Fixture должен содержать Event Node");

        event_operation.pins.push(IrPin {
            id: "unexpected_event_parameter".to_string(),
            name: "unexpected".to_string(),
            data_type: IrType::Integer,
            direction: IrPinDirection::Output,
        
            container_kind: None,
            structure_id: None,});

        let mut writer = PawnWriter::new();

        let diagnostics =
            PawnEventCallbackEmitter::emit(&lowered.ir, &lowered.source_map, &mut writer)
                .expect_err("Неправильная Event Signature должна отклоняться");

        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code.as_str() == "VISUAL_BACKEND_INVALID_EVENT_SIGNATURE"
            }),
            "Нужна точная диагностика несовпадения Event Signature"
        );
    }

    #[test]
    fn command_callback_uses_zero_as_fallback_return() {
        let callback = event_callback_spec("event_command")
            .expect("event_command должен иметь callback contract");

        assert_eq!(
            callback.signature,
            "public OnPlayerCommandText(playerid, cmdtext[])"
        );

        assert_eq!(callback.default_return, "0");
    }

    #[test]
    fn registers_all_supported_event_callbacks() {
        assert_eq!(
            EVENT_CALLBACKS.len(),
            22,
            "Backend должен содержать контракты всех 22 SA-MP событий"
        );

        for callback in EVENT_CALLBACKS {
            assert!(
                event_callback_spec(callback.kind).is_some(),
                "Callback {} должен находиться в реестре",
                callback.kind
            );
        }
    }

    #[test]
    fn matches_shared_event_callback_parity_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(EVENT_PARITY_FIXTURE)
            .expect("Event parity fixture должен быть корректным JSON");

        let events = fixture["events"]
            .as_array()
            .expect("Fixture должен содержать events array");

        assert_eq!(
            events.len(),
            EVENT_CALLBACKS.len(),
            "Количество Event Contracts Rust должно совпадать с Fixture"
        );

        for event in events {
            let kind = event["kind"].as_str().expect("Event должен содержать kind");

            let signature = event["signature"]
                .as_str()
                .expect("Event должен содержать signature");

            let default_return = event["defaultReturn"]
                .as_str()
                .expect("Event должен содержать defaultReturn");

            let spec = event_callback_spec(kind).unwrap_or_else(|| {
                panic!("Rust не зарегистрировал Event {}", kind);
            });

            assert_eq!(spec.signature, signature, "Signature mismatch для {}", kind);

            assert_eq!(
                spec.default_return, default_return,
                "Fallback Return mismatch для {}",
                kind
            );

            let parameters = event["parameters"]
                .as_array()
                .expect("Event должен содержать parameters");

            assert_eq!(
                parameters.len(),
                spec.parameters.len(),
                "Количество параметров не совпадает для {}",
                kind
            );

            for (parameter_index, parameter) in parameters.iter().enumerate() {
                let name = parameter["name"]
                    .as_str()
                    .expect("Parameter должен содержать name");

                let type_name = parameter["type"]
                    .as_str()
                    .expect("Parameter должен содержать type");

                let expected_type = match type_name {
                    "integer" => IrType::Integer,
                    "boolean" => IrType::Boolean,
                    "string" => IrType::String,

                    unknown => {
                        panic!("Неизвестный Event parameter type: {}", unknown);
                    }
                };

                let (actual_name, actual_type) = spec.parameters[parameter_index];

                assert_eq!(
                    actual_name, name,
                    "Parameter name mismatch: {} / {}",
                    kind, parameter_index
                );

                assert_eq!(
                    actual_type, expected_type,
                    "Parameter type mismatch: {} / {}",
                    kind, parameter_index
                );
            }
        }
    }
}
