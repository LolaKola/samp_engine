mod arrays;
mod maps;
mod control_flow;
mod events;
mod expressions;
mod functions;
mod source;
mod structs;
mod types;
mod writer;

pub use arrays::{PawnArrayLayout, PAWN_ARRAY_MAX_CAPACITY};
pub use maps::{PawnMapKeyType, PawnMapLayout, PAWN_MAP_MAX_CAPACITY};
pub use control_flow::PawnControlFlowEmitter;
pub use events::PawnEventCallbackEmitter;

pub use expressions::{PawnExpression, PawnExpressionEmitter, PawnExpressionStatement};

pub use functions::PawnFunctionModuleEmitter;
pub use source::{
    PawnBackendCompilationUnit, PawnBackendCompilationUnitKind, PawnSourceGenerator,
};

pub use types::{
    emit_function_signature, emit_variable_declaration, format_pawn_literal,
    validate_pawn_identifier, PawnType, PAWN_STRING_CAPACITY,
};

pub use writer::{PawnGeneratedSource, PawnSourceMapping, PawnWriter};

use super::ir::{IrOpcode, IrTerminator, IrType, VisualIr};
use super::structs::emit_variable_declaration_with_structs;

use super::source_map::SourceMap;

use super::validation::validate_visual_ir;

use crate::diagnostics::{Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource};

/// Создаёт структурированную ошибку Rust Pawn Backend.
fn backend_diagnostic(code: &str, message: impl Into<String>) -> Diagnostic {
    let code =
        DiagnosticCode::new(code).expect("static Pawn Backend diagnostic code must be valid");

    Diagnostic::new(
        DiagnosticSeverity::Error,
        DiagnosticSource::Compiler,
        code,
        message,
    )
}

/// Проверяет, поддерживается ли событие текущим Pawn Backend.
///
/// Единственный источник callback contracts находится в events.rs.
fn is_supported_event(kind: &str) -> bool {
    events::is_supported_event(kind)
}

/// Привязывает диагностику к исходному Visual Graph.
fn with_operation_context(diagnostic: Diagnostic, graph_id: &str, node_id: &str) -> Diagnostic {
    diagnostic.with_graph_context(graph_id.to_string(), Some(node_id.to_string()))
}

/// Проверяет точный публичный ABI обычного индексного For Loop.
fn validate_for_loop_operation(
    operation: &super::ir::IrOperation,
) -> Result<(), Diagnostic> {
    let expected_pins = [
        ("In", IrType::Execution, super::ir::IrPinDirection::Input),
        ("First Index", IrType::Integer, super::ir::IrPinDirection::Input),
        ("Last Index", IrType::Integer, super::ir::IrPinDirection::Input),
        ("Loop Body", IrType::Execution, super::ir::IrPinDirection::Output),
        ("Index", IrType::Integer, super::ir::IrPinDirection::Output),
        ("Completed", IrType::Execution, super::ir::IrPinDirection::Output),
    ];
    let valid = operation.pins.len() == expected_pins.len()
        && operation.pins.iter().zip(expected_pins.iter()).all(|(pin, expected)| {
            pin.name == expected.0
                && pin.data_type == expected.1
                && pin.direction == expected.2
        });

    if valid {
        Ok(())
    } else {
        Err(backend_diagnostic(
            "VISUAL_BACKEND_FOR_LOOP_PIN_CONTRACT",
            "For Loop должен содержать ровно шесть pins в порядке: In, First Index, Last Index, Loop Body, Index, Completed",
        ))
    }
}

/// Проверяет ABI Array Operation до начала генерации Pawn source.
fn validate_array_operation(
    ir: &VisualIr,
    operation: &super::ir::IrOperation,
) -> Result<(), Diagnostic> {
    let variable_id = operation.variable_id.as_deref().ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_ARRAY_VARIABLE_MISSING",
            "Array Node не содержит Variable ID",
        )
    })?;

    let variable = ir
        .globals
        .iter()
        .chain(ir.functions.iter().flat_map(|function| function.local_variables.iter()))
        .find(|variable| variable.id == variable_id)
        .ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_VARIABLE_NOT_FOUND",
                format!("Array Variable '{}' не найдена", variable_id),
            )
        })?;

    let capacity = variable.array_capacity.ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_ARRAY_VARIABLE_REQUIRED",
            format!("Переменная '{}' не является bounded Array", variable.name),
        )
    })?;

    let layout = PawnArrayLayout::new(variable.data_type, capacity)?;

    match &operation.opcode {
        IrOpcode::ArrayAdd => match variable.data_type {
            IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                layout.emit_add_from_value(&variable.name, "array_value")?;
            }
            _ => {
                layout.emit_add_value(&variable.name, "array_value")?;
            }
        },
        IrOpcode::ArrayRemoveAt => {
            layout.emit_remove_at(&variable.name, "array_index", "__se_array_shift")?;
        }
        IrOpcode::ArrayClear => {
            layout.emit_clear(&variable.name)?;
        }
        IrOpcode::ArrayLength => {
            layout.emit_length_expression(&variable.name)?;
        }
        IrOpcode::ArrayIsValidIndex => {
            layout.emit_is_valid_index(&variable.name, "array_index")?;
        }
        IrOpcode::ArrayContains => {
            layout.emit_contains(
                &variable.name,
                "array_value",
                "__se_array_search",
                "__se_array_contains",
            )?;
        }
        IrOpcode::ArrayGet => {
            layout.emit_get_value(&variable.name, "array_index", "array_result")?;
        }
        IrOpcode::ArraySet => match variable.data_type {
            IrType::Vector3 | IrType::Vector2 | IrType::Rotator | IrType::Transform => {
                layout.emit_set_from_value(&variable.name, "array_index", "array_value")?;
            }
            _ => {
                layout.emit_set_value(&variable.name, "array_index", "array_value")?;
            }
        },
        IrOpcode::ArrayAddUnique => {
            layout.emit_add_unique_value(&variable.name, "array_value", "__se_array_unique_index", "__se_array_unique_found")?;
        }
        IrOpcode::ArrayRandomIndex => { layout.emit_random_index(&variable.name, "array_result")?; }
        IrOpcode::ArrayInsert => { layout.emit_insert_from_value(&variable.name, "array_index", "array_value", "__se_array_insert_shift")?; }
        IrOpcode::ArraySwap => { layout.emit_swap(&variable.name, "array_first", "array_second", "__se_array_swap_storage")?; }
        IrOpcode::ArrayReverse => { layout.emit_reverse(&variable.name, "__se_array_reverse_left", "__se_array_reverse_right", "__se_array_reverse_storage")?; }
        IrOpcode::ArrayFindIndex => { layout.emit_find_index(&variable.name, "array_value", "array_result", "__se_array_find_scan")?; }
        IrOpcode::ArrayRemoveValue => { layout.emit_remove_value(&variable.name, "array_value", "__se_array_remove_index", "__se_array_remove_found", "__se_array_remove_scan")?; }
        IrOpcode::ArrayShuffle => { layout.emit_shuffle(&variable.name, "__se_array_shuffle_index", "__se_array_shuffle_other", "__se_array_shuffle_storage")?; }
        IrOpcode::ArrayForEach | IrOpcode::ArrayForEachWithBreak => {
            let expected_pins = if matches!(&operation.opcode, IrOpcode::ArrayForEachWithBreak) {
                vec![
                    ("In", IrType::Execution, super::ir::IrPinDirection::Input),
                    ("Array", variable.data_type, super::ir::IrPinDirection::Input),
                    ("Break", IrType::Execution, super::ir::IrPinDirection::Input),
                    ("Loop Body", IrType::Execution, super::ir::IrPinDirection::Output),
                    ("Array Element", variable.data_type, super::ir::IrPinDirection::Output),
                    ("Array Index", IrType::Integer, super::ir::IrPinDirection::Output),
                    ("Completed", IrType::Execution, super::ir::IrPinDirection::Output),
                ]
            } else {
                vec![
                    ("In", IrType::Execution, super::ir::IrPinDirection::Input),
                    ("Array", variable.data_type, super::ir::IrPinDirection::Input),
                    ("Loop Body", IrType::Execution, super::ir::IrPinDirection::Output),
                    ("Element", variable.data_type, super::ir::IrPinDirection::Output),
                    ("Index", IrType::Integer, super::ir::IrPinDirection::Output),
                    ("Completed", IrType::Execution, super::ir::IrPinDirection::Output),
                ]
            };
            let valid = operation.pins.len() == expected_pins.len()
                && operation.pins.iter().zip(expected_pins.iter()).all(|(pin, expected)| {
                    pin.name == expected.0
                        && pin.data_type == expected.1
                        && pin.direction == expected.2
                });
            if !valid {
                let code = if matches!(&operation.opcode, IrOpcode::ArrayForEachWithBreak) {
                    "VISUAL_BACKEND_ARRAY_FOREACH_BREAK_PIN_CONTRACT"
                } else {
                    "VISUAL_BACKEND_ARRAY_FOREACH_PIN_CONTRACT"
                };
                return Err(backend_diagnostic(
                    code,
                    "Array For Each содержит неверный порядок, имя, направление или тип публичных pins",
                ));
            }
            layout.emit_get_value(&variable.name, "__se_array_foreach_index", "__se_array_foreach_value")?;
        }
        IrOpcode::LoopBreak | IrOpcode::LoopContinue => {
            if operation.pins.len() != 1 || !operation.pins.iter().any(|pin| pin.name == "In"
                && pin.direction == super::ir::IrPinDirection::Input && pin.data_type == IrType::Execution) {
                return Err(backend_diagnostic("VISUAL_BACKEND_LOOP_CONTROL_PIN_CONTRACT", "Break/Continue должен содержать только Exec Input In"));
            }
        }
        _ => {}
    }

    Ok(())
}

/// Выполняет предварительную проверку готовности Visual IR к Pawn Backend.
///
/// Проверяет:
/// - полную целостность Visual IR;
/// - корректность Pawn-идентификаторов;
/// - типы и значения переменных;
/// - Pawn ABI пользовательских функций;
/// - поддерживаемые события;
/// - поддерживаемые операции;
/// - неоднозначные Dispatch Terminators.
///
/// Функция ничего не генерирует и не изменяет IR.
/// Её можно вызывать перед каждым следующим этапом компиляции.
pub fn validate_backend_input(
    ir: &VisualIr,
    source_map: &SourceMap,
) -> Result<(), Vec<Diagnostic>> {
    if let Err(error) = validate_visual_ir(ir, source_map) {
        return Err(vec![backend_diagnostic("VISUAL_BACKEND_INVALID_IR", error)
            .with_graph_context("VisualProject", None)]);
    }

    let mut diagnostics = Vec::new();

    // ---------------------------------------------------------------------
    // GLOBAL VARIABLES
    // ---------------------------------------------------------------------

    for variable in &ir.globals {
        if let Err(diagnostic) = emit_variable_declaration_with_structs(variable, &ir.structs) {
            diagnostics.push(diagnostic.with_graph_context("project", None));
        }
    }

    // ---------------------------------------------------------------------
    // FUNCTION SIGNATURES AND LOCAL VARIABLES
    // ---------------------------------------------------------------------

    for function in &ir.functions {
        let graph_id = format!("function:{}", function.id);

        if let Err(diagnostic) = emit_function_signature(function) {
            diagnostics.push(diagnostic.with_graph_context(graph_id.clone(), None));
        }

        for variable in &function.local_variables {
            if let Err(diagnostic) = emit_variable_declaration_with_structs(variable, &ir.structs) {
                diagnostics.push(diagnostic.with_graph_context(graph_id.clone(), None));
            }
        }
    }

    // ---------------------------------------------------------------------
    // OPERATIONS
    // ---------------------------------------------------------------------

    for graph in &ir.graphs {
        for operation in &graph.operations {
            let diagnostic = match &operation.opcode {
                IrOpcode::Event { kind } if !is_supported_event(kind) => Some(backend_diagnostic(
                    "VISUAL_BACKEND_UNSUPPORTED_EVENT",
                    format!("Событие {} пока не поддерживается Pawn Backend", kind),
                )),

                IrOpcode::Event { .. } => events::validate_event_operation(operation).err(),

                IrOpcode::NativeCall { symbol } => validate_pawn_identifier(symbol).err(),

                IrOpcode::FunctionCall { symbol, .. } => validate_pawn_identifier(symbol).err(),

                IrOpcode::ArrayAdd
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
                | IrOpcode::ArrayForEachWithBreak => validate_array_operation(ir, operation).err(),
                IrOpcode::ForLoop => validate_for_loop_operation(operation).err(),
                IrOpcode::LoopBreak | IrOpcode::LoopContinue => {
                    let valid = operation.pins.len() == 1 && operation.pins.iter().any(|pin|
                        pin.name == "In" && pin.direction == super::ir::IrPinDirection::Input
                            && pin.data_type == IrType::Execution);
                    (!valid).then(|| backend_diagnostic("VISUAL_BACKEND_LOOP_CONTROL_PIN_CONTRACT", "Break/Continue должен содержать только Exec Input In"))
                },

                IrOpcode::Delay => Some(backend_diagnostic(
                    "VISUAL_BACKEND_UNSUPPORTED_OPERATION",
                    format!(
                        "Delay Node {} пока не поддерживается Rust Pawn Backend. \
                             Для него требуется отдельная асинхронная реализация через SetTimerEx.",
                        operation.source_node_id
                    ),
                )),

                IrOpcode::Custom { kind } if kind == "format_string" => {
                    expressions::validate_format_string_operation(operation).err()
                }

                IrOpcode::Custom { kind } if kind == "append_string" => {
                    expressions::validate_append_string_operation(operation).err()
                }

                IrOpcode::Custom { kind } if kind == "struct_get" || kind == "struct_set" || kind == "struct_make" || kind == "struct_break" => {
                    let variable = operation.variable_id.as_deref().and_then(|id| ir.globals.iter().chain(ir.functions.iter().flat_map(|function| function.local_variables.iter())).find(|variable| variable.id == id));
                    let structure = variable.and_then(|variable| variable.structure_id.as_deref()).and_then(|id| ir.structs.iter().find(|structure| structure.id == id));
                    let fields_valid = structure.is_some_and(|structure| {
                        if kind == "struct_get" || kind == "struct_set" {
                            operation.pin_values.get("__structFieldId").is_some_and(|field_id| structure.fields.iter().any(|field| &field.id == field_id))
                        } else {
                            operation.pins.iter().filter(|pin| pin.data_type != IrType::Execution && pin.name != "Index").all(|pin| operation.pin_values.get(&format!("__structFieldId:{}", pin.id)).is_some_and(|field_id| structure.fields.iter().any(|field| &field.id == field_id)))
                        }
                    });
                    let index_pin_count = operation.pins.iter().filter(|pin| pin.name == "Index" && pin.direction == super::ir::IrPinDirection::Input && pin.data_type == IrType::Integer).count();
                    let index_valid = match variable.and_then(|variable| variable.array_capacity) {
                        Some(_) => index_pin_count == 1,
                        None => index_pin_count == 0,
                    };
                    (!(fields_valid && index_valid)).then(|| backend_diagnostic("VISUAL_BACKEND_INVALID_STRUCT_REFERENCE", "Struct operation содержит неизвестную переменную, структуру, поле или неверный Index Pin"))
                }

                IrOpcode::Custom { kind } => Some(backend_diagnostic(
                    "VISUAL_BACKEND_UNSUPPORTED_OPERATION",
                    format!(
                        "Узел {} имеет неподдерживаемый тип {}",
                        operation.source_node_id, kind
                    ),
                )),

                _ => None,
            };

            if let Some(diagnostic) = diagnostic {
                diagnostics.push(with_operation_context(
                    diagnostic,
                    &graph.id,
                    &operation.source_node_id,
                ));
            }
        }

        // -----------------------------------------------------------------
        // CONTROL FLOW SEMANTICS
        // -----------------------------------------------------------------

        for block in &graph.control_flow.blocks {
            if !matches!(&block.terminator, IrTerminator::Dispatch { .. }) {
                continue;
            }

            let operation = graph
                .operations
                .iter()
                .find(|operation| operation.id == block.operation_id);

            let Some(operation) = operation else {
                // Проверка Visual IR уже должна была отклонить
                // отсутствующую Operation.
                continue;
            };

            diagnostics.push(with_operation_context(
                backend_diagnostic(
                    "VISUAL_BACKEND_AMBIGUOUS_CONTROL_FLOW",
                    format!(
                        "Узел {} содержит несколько независимых Exec Outputs. \
                             Их семантика пока не определена для Pawn Backend.",
                        operation.source_node_id
                    ),
                ),
                &graph.id,
                &operation.source_node_id,
            ));
        }
    }

    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::validate_backend_input;

    use crate::visual::compiler::ir::{IrExpressionKind, IrOpcode};
    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    #[test]
    fn backend_preflight_accepts_supported_integration_fixture() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        validate_backend_input(&lowered.ir, &lowered.source_map).unwrap_or_else(|diagnostics| {
            panic!("Backend Preflight отклонил корректный fixture: {diagnostics:#?}");
        });
    }

    #[test]
    fn backend_preflight_rejects_delay_operation() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let operation = lowered
            .ir
            .graphs
            .iter_mut()
            .flat_map(|graph| graph.operations.iter_mut())
            .find(|operation| operation.source_node_id == "print_0")
            .expect("Fixture должен содержать print_0");

        operation.opcode = IrOpcode::Delay;

        let diagnostics = validate_backend_input(&lowered.ir, &lowered.source_map)
            .expect_err("Delay пока не должен поддерживаться");

        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code.as_str() == "VISUAL_BACKEND_UNSUPPORTED_OPERATION"
            }),
            "Нужна точная диагностика неподдерживаемого узла"
        );
    }

    #[test]
    fn backend_preflight_rejects_invalid_native_symbol() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let graph_index = lowered
            .ir
            .graphs
            .iter()
            .position(|graph| {
                graph
                    .operations
                    .iter()
                    .any(|operation| operation.source_node_id == "native_set_score")
            })
            .expect("Fixture должен содержать Event Graph с Native Call");

        let invalid_symbol = "SetPlayerScore;main".to_string();

        let node_id = {
            let graph = &mut lowered.ir.graphs[graph_index];

            let operation = graph
                .operations
                .iter_mut()
                .find(|operation| operation.source_node_id == "native_set_score")
                .expect("Fixture должен содержать Native Call");

            let IrOpcode::NativeCall { symbol } = &mut operation.opcode else {
                panic!("Ожидался NativeCall");
            };

            *symbol = invalid_symbol.clone();

            operation.source_node_id.clone()
        };

        // Expression IR хранит копию Opcode.
        // Синхронизируем её, чтобы тест проверял именно Pawn Identifier,
        // а не повреждение целостности Visual IR.
        let graph = &mut lowered.ir.graphs[graph_index];
        let mut synchronized_expressions = 0usize;

        for expression in &mut graph.expressions.expressions {
            if expression.id.node_id != node_id {
                continue;
            }

            let IrExpressionKind::Operation { opcode, .. } = &mut expression.kind else {
                continue;
            };

            let IrOpcode::NativeCall { symbol } = opcode else {
                continue;
            };

            *symbol = invalid_symbol.clone();
            synchronized_expressions += 1;
        }

        assert!(
            synchronized_expressions > 0,
            "NativeCall должен иметь Expression IR"
        );

        let diagnostics = validate_backend_input(&lowered.ir, &lowered.source_map)
            .expect_err("Недопустимый Pawn symbol не должен проходить");

        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code.as_str() == "VISUAL_BACKEND_INVALID_IDENTIFIER"
            }),
            "Нужна диагностика неправильного Pawn identifier: {diagnostics:#?}"
        );
    }
}
