use std::collections::HashSet;

use super::super::ir::{
    IrBlockId,
    IrFunction,
    IrGraph,
    IrGraphKind,
    IrOpcode,
    IrTerminator,
    IrType,
    VisualIr,
};

use super::super::source_map::SourceMap;

use super::backend_diagnostic;

use super::control_flow::PawnControlFlowEmitter;

use super::types::{
    emit_function_signature,
    emit_variable_declaration,
    format_pawn_literal,
};

use super::writer::PawnWriter;

use crate::diagnostics::Diagnostic;

// ============================================================================
// PAWN FUNCTION MODULE EMITTER
// ============================================================================

/// Генератор пользовательских Pawn-функций.
///
/// Отвечает за:
/// - Pawn function signature;
/// - Local Variables;
/// - Function Entry;
/// - Control Flow;
/// - Function Return;
/// - Fallback Return;
/// - SourceMap.
///
/// Существующий PawnControlFlowEmitter отвечает только за тело функции.
/// Этот модуль отвечает за полноценную структуру Pawn Function.
pub struct PawnFunctionModuleEmitter;

impl PawnFunctionModuleEmitter {
    /// Генерирует все пользовательские функции проекта.
    ///
    /// Функции сохраняют порядок VisualIr.functions.
    ///
    /// Генерация выполняется во временный Writer.
    /// Основной Writer изменяется только после успешной генерации
    /// всех функций.
    pub fn emit(
        ir: &VisualIr,
        source_map: &SourceMap,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        let mut module_writer = PawnWriter::new();

        for (index, function) in ir.functions.iter().enumerate() {
            if index > 0 {
                module_writer.push_blank_line();
            }

            Self::emit_function(
                ir,
                function,
                source_map,
                &mut module_writer,
            )?;
        }

        // Атомарно добавляем готовый Function Module.
        writer.append(module_writer);

        Ok(())
    }

    /// Генерирует одну пользовательскую Pawn-функцию.
    fn emit_function(
        ir: &VisualIr,
        function: &IrFunction,
        source_map: &SourceMap,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        let graph_id = format!("function:{}", function.id);

        // -----------------------------------------------------------------
        // FUNCTION GRAPH
        // -----------------------------------------------------------------

        let graph = ir
            .graphs
            .iter()
            .find(|graph| {
                graph.id == graph_id
                    && matches!(
                        &graph.kind,
                        IrGraphKind::Function {
                            function_id
                        } if function_id == &function.id
                    )
            })
            .ok_or_else(|| {
                vec![Self::diagnostic(
                    &graph_id,
                    "VISUAL_BACKEND_FUNCTION_GRAPH_NOT_FOUND",
                    format!(
                        "Для функции {} отсутствует Function Graph {}",
                        function.name,
                        graph_id
                    ),
                )]
            })?;

        // -----------------------------------------------------------------
        // FUNCTION ENTRY
        // -----------------------------------------------------------------

        if graph.control_flow.entry_blocks.len() != 1 {
            return Err(vec![Self::diagnostic(
                &graph_id,
                "VISUAL_BACKEND_INVALID_FUNCTION_ENTRY_COUNT",
                format!(
                    "Функция {} должна иметь ровно один Entry Block, найдено {}",
                    function.name,
                    graph.control_flow.entry_blocks.len()
                ),
            )]);
        }

        let entry_block = &graph.control_flow.entry_blocks[0];

        if entry_block.graph_id != graph_id {
            return Err(vec![Self::diagnostic(
                &graph_id,
                "VISUAL_BACKEND_INVALID_FUNCTION_ENTRY",
                "Function Entry принадлежит другому Graph",
            )]);
        }

        let entry_operation = graph
            .operations
            .iter()
            .find(|operation| {
                operation.source_node_id == entry_block.node_id
            })
            .ok_or_else(|| {
                vec![Self::diagnostic(
                    &graph_id,
                    "VISUAL_BACKEND_FUNCTION_ENTRY_NOT_FOUND",
                    format!(
                        "Entry Operation {} не найдена",
                        entry_block.node_id
                    ),
                )]
            })?;

        if !matches!(&entry_operation.opcode, IrOpcode::Entry) {
            return Err(vec![Self::diagnostic(
                &graph_id,
                "VISUAL_BACKEND_INVALID_FUNCTION_ENTRY",
                format!(
                    "Operation {} не является Function Entry",
                    entry_block.node_id
                ),
            )]);
        }

        // -----------------------------------------------------------------
        // FUNCTION SIGNATURE
        // -----------------------------------------------------------------

        let signature = emit_function_signature(function)
            .map_err(|diagnostic| {
                vec![diagnostic.with_graph_context(
                    graph_id.clone(),
                    None,
                )]
            })?;

        // -----------------------------------------------------------------
        // LOCAL VARIABLES
        // -----------------------------------------------------------------

        let mut local_declarations = Vec::with_capacity(
            function.local_variables.len(),
        );

        for variable in &function.local_variables {
            let declaration = emit_variable_declaration(variable)
                .map_err(|diagnostic| {
                    vec![diagnostic.with_graph_context(
                        graph_id.clone(),
                        None,
                    )]
                })?;

            local_declarations.push(declaration);
        }

        // -----------------------------------------------------------------
        // WRITE FUNCTION HEADER
        // -----------------------------------------------------------------

        writer.push_line(signature);
        writer.push_line("{");

        for declaration in &local_declarations {
            writer.push_line(format!("    {}", declaration));
        }

        if !local_declarations.is_empty() {
            writer.push_blank_line();
        }

        // -----------------------------------------------------------------
        // CONTROL FLOW
        // -----------------------------------------------------------------

        let mut control_flow = PawnControlFlowEmitter::new(
            ir,
            &graph_id,
            source_map,
        )
        .map_err(|diagnostic| {
            vec![diagnostic.with_graph_context(
                graph_id.clone(),
                None,
            )]
        })?;

        control_flow
            .emit_entry(
                &entry_block.node_id,
                writer,
                "    ",
            )
            .map_err(|diagnostic| vec![diagnostic])?;

        // -----------------------------------------------------------------
        // FALLBACK RETURN
        // -----------------------------------------------------------------
        //
        // Если хотя бы один путь Control Flow доходит до Exit,
        // функция может завершиться без Return.
        //
        // В таком случае мы добавляем безопасный fallback.
        //
        // Если все пути заканчиваются Return, дополнительная строка
        // не нужна.
        //

        if Self::can_reach_fallthrough(graph, entry_block) {
            let fallback = Self::default_return_statement(function)
                .map_err(|diagnostic| {
                    vec![diagnostic.with_graph_context(
                        graph_id.clone(),
                        None,
                    )]
                })?;

            writer.push_line(format!("    {}", fallback));
        }

        // -----------------------------------------------------------------
        // FUNCTION FOOTER
        // -----------------------------------------------------------------

        writer.push_line("}");

        Ok(())
    }

    /// Создаёт структурированную Backend Diagnostic.
    fn diagnostic(
        graph_id: &str,
        code: &str,
        message: impl Into<String>,
    ) -> Diagnostic {
        backend_diagnostic(code, message)
            .with_graph_context(graph_id.to_string(), None)
    }

    // ------------------------------------------------------------------------
    // FALLBACK RETURN
    // ------------------------------------------------------------------------

    /// Возвращает безопасный Pawn Return для функции.
    ///
    /// Pawn требует scalar return type для обычного return.
    ///
    /// ABI:
    /// - outputs[0] — scalar return;
    /// - outputs[1..] — ref/out.
    ///
    /// Если функция не возвращает scalar value,
    /// используется обычный `return;`.
    fn default_return_statement(
        function: &IrFunction,
    ) -> Result<String, Diagnostic> {
        let Some(return_pin) = function.outputs.first() else {
            return Ok("return;".to_string());
        };

        let default_value = match return_pin.data_type {
            IrType::Boolean => "false",
            IrType::Integer => "0",
            IrType::Float => "0.0",

            IrType::String
            | IrType::Vector3
            | IrType::Vector2
            | IrType::Execution => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_INVALID_RETURN_ABI",
                    format!(
                        "Невозможно создать scalar fallback return для функции {}",
                        function.name
                    ),
                ));
            }
        };

        let value = format_pawn_literal(
            return_pin.data_type,
            default_value,
        )?;

        Ok(format!("return {};", value))
    }

    // ------------------------------------------------------------------------
    // CONTROL FLOW FALLTHROUGH ANALYSIS
    // ------------------------------------------------------------------------

    /// Проверяет, существует ли путь из Entry до Exit
    /// без прохождения через Return.
    ///
    /// Это позволяет избежать безусловного добавления
    /// лишнего `return` в функции, где все ветки уже возвращают значение.
    ///
    /// active_path защищает от циклических CFG.
    fn can_reach_fallthrough(
        graph: &IrGraph,
        entry: &IrBlockId,
    ) -> bool {
        let mut active_path = HashSet::new();

        Self::block_can_fall_through(
            graph,
            entry,
            &mut active_path,
        )
    }

    /// Анализирует возможность завершения Basic Block без Return.
    fn block_can_fall_through(
        graph: &IrGraph,
        block_id: &IrBlockId,
        active_path: &mut HashSet<IrBlockId>,
    ) -> bool {
        if block_id.graph_id != graph.id {
            return false;
        }

        // Повторное посещение блока в текущем пути означает цикл.
        //
        // Сам по себе цикл не является путём завершения функции.
        if !active_path.insert(block_id.clone()) {
            return false;
        }

        let result = graph
            .control_flow
            .blocks
            .iter()
            .find(|block| block.id == *block_id)
            .map(|block| {
                match &block.terminator {
                    // -----------------------------------------------------
                    // JUMP
                    // -----------------------------------------------------

                    IrTerminator::Jump { target } => {
                        Self::block_can_fall_through(
                            graph,
                            &target.block_id,
                            active_path,
                        )
                    }

                    // -----------------------------------------------------
                    // BRANCH
                    // -----------------------------------------------------

                    IrTerminator::Branch {
                        then_target,
                        else_target,
                        ..
                    } => {
                        // Отсутствующая ветка означает, что выполнение
                        // продолжится после if/else.
                        let then_can_fall_through =
                            then_target
                                .as_ref()
                                .map(|target| {
                                    Self::block_can_fall_through(
                                        graph,
                                        &target.block_id,
                                        active_path,
                                    )
                                })
                                .unwrap_or(true);

                        let else_can_fall_through =
                            else_target
                                .as_ref()
                                .map(|target| {
                                    Self::block_can_fall_through(
                                        graph,
                                        &target.block_id,
                                        active_path,
                                    )
                                })
                                .unwrap_or(true);

                        then_can_fall_through
                            || else_can_fall_through
                    }

                    // -----------------------------------------------------
                    // SEQUENCE
                    // -----------------------------------------------------

                    IrTerminator::Sequence { targets } => {
                        // Sequence выполняет выходы последовательно.
                        //
                        // Если один из них гарантированно возвращает
                        // управление из функции, остальные после него
                        // не смогут завершить обычный fallthrough.
                        targets.iter().all(|target| {
                            Self::block_can_fall_through(
                                graph,
                                &target.block_id,
                                active_path,
                            )
                        })
                    }

                    // -----------------------------------------------------
                    // RETURN
                    // -----------------------------------------------------

                    IrTerminator::Return => false,

                    // -----------------------------------------------------
                    // EXIT
                    // -----------------------------------------------------

                    IrTerminator::Exit => true,

                    // -----------------------------------------------------
                    // DISPATCH
                    // -----------------------------------------------------
                    //
                    // Dispatch будет отклонён Backend Preflight.
                    // Здесь сохраняем консервативную оценку.
                    //

                    IrTerminator::Dispatch { targets } => {
                        targets.iter().any(|target| {
                            Self::block_can_fall_through(
                                graph,
                                &target.block_id,
                                active_path,
                            )
                        })
                    }
                }
            })
            .unwrap_or(false);

        active_path.remove(block_id);

        result
    }
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::PawnFunctionModuleEmitter;

    use crate::visual::compiler::backend::PawnWriter;

    use crate::visual::compiler::ir::{
        IrGraphKind,
        IrTerminator,
        IrType,
        IrVariable,
        IrVariableScope,
    };

    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    // ------------------------------------------------------------------------
    // FUNCTION SIGNATURE AND BODY
    // ------------------------------------------------------------------------

    #[test]
    fn emits_function_signature_and_control_flow_body() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let mut writer = PawnWriter::new();

        PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect("Function Module Generator должен обработать fixture");

        let generated = writer.finish();

        assert!(
            generated.code.contains(
                "stock CalculateScore(base, &bonus)"
            ),
            "Function Signature должна учитывать Pawn ref/out ABI"
        );

        assert!(
            generated.code.contains("if (true)"),
            "Function Branch должен генерироваться через Control Flow Emitter"
        );

        assert!(
            generated.code.contains("bonus = 1;"),
            "Первый Return должен записывать ref/out параметр"
        );

        assert!(
            generated.code.contains("return 10;"),
            "Первый Return должен возвращать scalar value"
        );

        assert!(
            generated.code.contains("bonus = 2;"),
            "Второй Return должен записывать ref/out параметр"
        );

        assert!(
            generated.code.contains("return 20;"),
            "Второй Return должен возвращать scalar value"
        );

        assert!(
            !generated.code.contains("return 0;"),
            "Fallback не должен добавляться, когда все ветки заканчиваются Return"
        );
    }

    // ------------------------------------------------------------------------
    // LOCAL VARIABLES
    // ------------------------------------------------------------------------

    #[test]
    fn emits_function_local_variable_declarations() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let function = lowered
            .ir
            .functions
            .iter_mut()
            .find(|function| function.id == "fn_calculate_score")
            .expect("CalculateScore должна существовать");

        function.local_variables.push(IrVariable {
            id: "local_bonus_cache".to_string(),
            name: "bonus_cache".to_string(),
            data_type: IrType::Integer,
            scope: IrVariableScope::Local,
            owner_function_id: Some(
                "fn_calculate_score".to_string(),
            ),
            default_value: Some("15".to_string()),
        });

        let mut writer = PawnWriter::new();

        PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect("Local Variables должны генерироваться");

        let generated = writer.finish();

        assert!(
            generated.code.contains(
                "new bonus_cache = 15;"
            ),
            "Local Variable должна иметь корректное Pawn declaration"
        );

        let signature_position = generated
            .code
            .find("stock CalculateScore")
            .expect("Function Signature должна существовать");

        let local_position = generated
            .code
            .find("new bonus_cache = 15;")
            .expect("Local Variable должна существовать");

        let body_position = generated
            .code
            .find("if (true)")
            .expect("Function Body должен существовать");

        assert!(
            signature_position < local_position
                && local_position < body_position,
            "Порядок должен быть Signature -> Locals -> Body"
        );
    }

    // ------------------------------------------------------------------------
    // FALLBACK RETURN
    // ------------------------------------------------------------------------

    #[test]
    fn emits_fallback_return_when_function_path_reaches_exit() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| {
                matches!(
                    &graph.kind,
                    IrGraphKind::Function {
                        function_id
                    } if function_id == "fn_calculate_score"
                )
            })
            .expect("Function Graph должен существовать");

        let entry_id = graph
            .control_flow
            .entry_blocks
            .first()
            .expect("Entry Block должен существовать")
            .clone();

        let entry_block = graph
            .control_flow
            .blocks
            .iter_mut()
            .find(|block| block.id == entry_id)
            .expect("Entry Basic Block должен существовать");

        // Создаём функцию с пустым телом.
        // В такой ситуации Function Module должен добавить fallback.
        entry_block.terminator = IrTerminator::Exit;

        let mut writer = PawnWriter::new();

        PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect("Fallback Return должен генерироваться");

        let generated = writer.finish();

        assert!(
            generated.code.contains("return 0;"),
            "Integer Return должен иметь fallback 0"
        );
    }

    // ------------------------------------------------------------------------
    // VOID FALLBACK
    // ------------------------------------------------------------------------

    #[test]
    fn emits_void_return_for_function_without_outputs() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let function = lowered
            .ir
            .functions
            .iter_mut()
            .find(|function| function.id == "fn_calculate_score")
            .expect("CalculateScore должна существовать");

        function.outputs.clear();

        let mut writer = PawnWriter::new();

        PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect("Void Function должна генерироваться");

        let generated = writer.finish();

        assert!(
            generated.code.contains("return;"),
            "Void Function должна завершаться обычным return"
        );
    }

    // ------------------------------------------------------------------------
    // INVALID ENTRY
    // ------------------------------------------------------------------------

    #[test]
    fn rejects_function_without_entry_block() {
        let mut lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let graph = lowered
            .ir
            .graphs
            .iter_mut()
            .find(|graph| {
                matches!(
                    &graph.kind,
                    IrGraphKind::Function {
                        function_id
                    } if function_id == "fn_calculate_score"
                )
            })
            .expect("Function Graph должен существовать");

        graph.control_flow.entry_blocks.clear();

        let mut writer = PawnWriter::new();

        writer.push_line("// Existing source");

        let diagnostics = PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect_err("Функция без Entry не должна генерироваться");

        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code.as_str()
                    == "VISUAL_BACKEND_INVALID_FUNCTION_ENTRY_COUNT"
            }),
            "Нужна точная диагностика отсутствующего Entry"
        );

        // Генератор не должен частично менять основной Writer.
        let generated = writer.finish();

        assert_eq!(
            generated.code,
            "// Existing source\n"
        );
    }

    // ------------------------------------------------------------------------
    // SOURCE MAP
    // ------------------------------------------------------------------------

    #[test]
    fn appends_function_module_without_losing_source_map_offsets() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let mut writer = PawnWriter::new();

        writer.push_line("#include <a_samp>");
        writer.push_blank_line();

        PawnFunctionModuleEmitter::emit(
            &lowered.ir,
            &lowered.source_map,
            &mut writer,
        )
        .expect("Function Module должен генерироваться");

        let generated = writer.finish();

        let branch_mapping = generated
            .source_map
            .iter()
            .find(|mapping| {
                mapping.source_graph_id == "function:fn_calculate_score"
                    && mapping.source_node_id == "function_branch"
            })
            .expect("Function Branch должен иметь SourceMap");

        assert!(
            branch_mapping.generated_line_start > 2,
            "SourceMap должен учитывать строки, записанные до Function Module"
        );

        let lines = generated.code.lines().collect::<Vec<_>>();

        let mapped_line = lines
            .get(branch_mapping.generated_line_start - 1)
            .expect("Mapped line должен находиться в Generated Source");

        assert_eq!(
            *mapped_line,
            "    if (true)"
        );
    }
}