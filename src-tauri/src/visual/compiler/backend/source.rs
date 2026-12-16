use super::super::ir::{IrGraphKind, IrOpcode, VisualIr};
use super::super::source_map::SourceMap;

use super::events::PawnEventCallbackEmitter;
use super::functions::PawnFunctionModuleEmitter;
use super::structs::{emit_struct_declaration, emit_variable_declaration_with_structs};
use super::writer::{PawnGeneratedSource, PawnWriter};

use crate::diagnostics::Diagnostic;

/// Стандартный текст SA-MP Game Mode.
///
/// Сохраняет поведение существующего TypeScript Codegen.
const DEFAULT_GAME_MODE_TEXT: &str = "Samp Engine";

/// Тип независимой единицы генерации Rust Pawn Backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawnBackendCompilationUnitKind {
    /// Общий заголовок и глобальные объявления проекта.
    Shared,
    /// Отдельная пользовательская Function Graph.
    Function,
    /// Event Graph и его SA-MP callbacks.
    Event,
    /// Общий Pawn entry point.
    EntryPoint,
}

/// Результат генерации одного независимого backend unit.
///
/// SourceMap внутри generated использует локальные строки unit до сборки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnBackendCompilationUnit {
    pub id: String,
    pub kind: PawnBackendCompilationUnitKind,
    pub generated: PawnGeneratedSource,
}

/// Генерирует полный Pawn Source из Visual IR.
///
/// Отвечает за:
/// - Generated Header;
/// - Includes;
/// - Global Variables;
/// - Function Modules;
/// - Event Callbacks;
/// - Default OnGameModeInit;
/// - Pawn Entry Point;
/// - объединение SourceMap.
///
/// PawnSourceGenerator не занимается генерацией отдельных выражений
/// или Control Flow. Для этого используются уже существующие Emitter.
pub struct PawnSourceGenerator;

impl PawnSourceGenerator {
    // ------------------------------------------------------------------------
    // PUBLIC API
    // ------------------------------------------------------------------------

    /// Полностью генерирует Pawn Source.
    ///
    /// Возвращает:
    /// - готовый .pwn source;
    /// - SourceMap с координатами исходных Visual Nodes.
    ///
    /// Для записи во внешний файл можно использовать PawnGeneratedSource.code.
    pub fn generate(
        ir: &VisualIr,
        source_map: &SourceMap,
    ) -> Result<PawnGeneratedSource, Vec<Diagnostic>> {
        let mut writer = PawnWriter::new();

        Self::emit(ir, source_map, &mut writer)?;

        Ok(writer.finish())
    }

    /// Генерирует полный Pawn Source в переданный Writer.
    ///
    /// Гарантии:
    /// - Backend Preflight выполняется до генерации;
    /// - все модули сначала собираются отдельно;
    /// - при ошибке основной Writer остаётся нетронутым;
    /// - SourceMap сохраняет правильные номера строк;
    /// - порядок секций детерминирован.
    pub fn emit(
        ir: &VisualIr,
        source_map: &SourceMap,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        // --------------------------------------------------------------------
        // BACKEND PREFLIGHT
        // --------------------------------------------------------------------
        //
        // Не начинаем генерацию, если IR содержит неподдерживаемые
        // операции, неправильные типы, Pawn ABI или Event Contracts.
        //

        super::validate_backend_input(ir, source_map)?;

        // --------------------------------------------------------------------
        // EVENT GRAPH CONTRACT
        // --------------------------------------------------------------------

        let event_graph = ir
            .graphs
            .iter()
            .find(|graph| matches!(&graph.kind, IrGraphKind::Event))
            .ok_or_else(|| {
                vec![super::backend_diagnostic(
                    "VISUAL_BACKEND_EVENT_GRAPH_NOT_FOUND",
                    "Visual IR не содержит Event Graph",
                )
                .with_graph_context("VisualProject".to_string(), None)]
            })?;

        let has_event_callbacks = event_graph
            .operations
            .iter()
            .any(|operation| matches!(&operation.opcode, IrOpcode::Event { .. }));

        let has_game_mode_init = event_graph.operations.iter().any(|operation| {
            matches!(
                &operation.opcode,
                IrOpcode::Event { kind } if kind == "event_init"
            )
        });

        // --------------------------------------------------------------------
        // TRANSACTIONAL SOURCE GENERATION
        // --------------------------------------------------------------------
        //
        // До завершения всех этапов не изменяем переданный Writer.
        //

        let mut generated = PawnWriter::new();

        Self::emit_header(&mut generated)?;
        Self::emit_struct_definitions(ir, &mut generated)?;
        Self::emit_global_variables(ir, &mut generated)?;

        Self::emit_function_modules(ir, source_map, &mut generated)?;

        Self::emit_event_callbacks(
            ir,
            source_map,
            has_game_mode_init,
            has_event_callbacks,
            &mut generated,
        )?;

        Self::emit_entry_point(&mut generated);

        // Единственное место, где меняется внешний Writer.
        writer.append(generated);

        Ok(())
    }

    /// Генерирует независимые backend units без сборки общего Pawn-файла.
    ///
    /// Каждая Function Graph получает собственный Pawn source и локальный SourceMap.
    /// Event Graph, общие объявления и entry point остаются отдельными единицами.
    /// Production preflight выполняется до генерации любого unit.
    pub fn generate_units(
        ir: &VisualIr,
        source_map: &SourceMap,
    ) -> Result<Vec<PawnBackendCompilationUnit>, Vec<Diagnostic>> {
        super::validate_backend_input(ir, source_map)?;

        let mut units = Vec::with_capacity(ir.functions.len() + 3);

        // Общий модуль содержит header и globals; его порядок фиксирован.
        let mut shared_writer = PawnWriter::new();
        Self::emit_header(&mut shared_writer)?;
        Self::emit_struct_definitions(ir, &mut shared_writer)?;
        Self::emit_global_variables(ir, &mut shared_writer)?;
        units.push(PawnBackendCompilationUnit {
            id: "project:shared".to_string(),
            kind: PawnBackendCompilationUnitKind::Shared,
            generated: shared_writer.finish(),
        });

        // Каждая функция генерируется независимо, но использует полный IR
        // для проверки сигнатур и вызовов других функций.
        for (index, function) in ir.functions.iter().enumerate() {
            let graph_id = format!("function:{}", function.id);
            let graph = ir.graphs.iter().find(|graph| graph.id == graph_id);
            let mut function_writer = PawnWriter::new();

            if index > 0 {
                function_writer.push_blank_line();
            }

            let graph_source_map = Self::source_map_for_graph(source_map, graph);
            PawnFunctionModuleEmitter::emit_function(
                ir,
                function,
                &graph_source_map,
                &mut function_writer,
            )?;

            units.push(PawnBackendCompilationUnit {
                id: graph_id,
                kind: PawnBackendCompilationUnitKind::Function,
                generated: function_writer.finish(),
            });
        }

        // Event callbacks образуют самостоятельный unit.
        let event_graph = ir
            .graphs
            .iter()
            .find(|graph| matches!(&graph.kind, IrGraphKind::Event))
            .ok_or_else(|| {
                vec![super::backend_diagnostic(
                    "VISUAL_BACKEND_EVENT_GRAPH_NOT_FOUND",
                    "Visual IR не содержит Event Graph",
                )
                .with_graph_context("VisualProject".to_string(), None)]
            })?;
        let mut event_writer = PawnWriter::new();
        if !ir.functions.is_empty() {
            // Эквивалент пустой строки, которую добавляет старый Function Module.
            event_writer.push_blank_line();
        }

        let event_source_map = Self::source_map_for_graph(source_map, Some(event_graph));
        let has_event_callbacks = event_graph
            .operations
            .iter()
            .any(|operation| matches!(&operation.opcode, IrOpcode::Event { .. }));
        let has_game_mode_init = event_graph.operations.iter().any(|operation| {
            matches!(
                &operation.opcode,
                IrOpcode::Event { kind } if kind == "event_init"
            )
        });

        PawnEventCallbackEmitter::emit(ir, &event_source_map, &mut event_writer)?;
        if !has_game_mode_init {
            if has_event_callbacks {
                event_writer.push_blank_line();
            }
            Self::emit_default_game_mode_init(&mut event_writer);
        }

        units.push(PawnBackendCompilationUnit {
            id: "eventGraph".to_string(),
            kind: PawnBackendCompilationUnitKind::Event,
            generated: event_writer.finish(),
        });

        // Pawn main() всегда остаётся последней независимой единицей.
        let mut entry_writer = PawnWriter::new();
        Self::emit_entry_point(&mut entry_writer);
        units.push(PawnBackendCompilationUnit {
            id: "project:entry-point".to_string(),
            kind: PawnBackendCompilationUnitKind::EntryPoint,
            generated: entry_writer.finish(),
        });

        Ok(units)
    }

    /// Генерирует только одну backend unit, не вызывая emitter-ы остальных графов.
    ///
    /// Полный IR остаётся доступен emitter-у для проверки сигнатур и вызовов,
    /// но код и SourceMap создаются исключительно для запрошенной единицы.
    /// Выполняет единый Backend Preflight без генерации кода.
    pub(crate) fn validate_input(
        ir: &VisualIr,
        source_map: &SourceMap,
    ) -> Result<(), Vec<Diagnostic>> {
        super::validate_backend_input(ir, source_map)
    }

    /// Публичный безопасный API: сначала проверяет полный IR, затем генерирует unit.
    pub fn generate_unit(
        ir: &VisualIr,
        source_map: &SourceMap,
        unit_id: &str,
    ) -> Result<PawnBackendCompilationUnit, Vec<Diagnostic>> {
        Self::validate_input(ir, source_map)?;
        Self::generate_unit_validated(ir, source_map, unit_id)
    }

    /// Генерация после единого preflight вызывающей стороны.
    ///
    /// Вызывать только после успешного validate_input для тех же IR и SourceMap.
    pub(crate) fn generate_unit_validated(
        ir: &VisualIr,
        source_map: &SourceMap,
        unit_id: &str,
    ) -> Result<PawnBackendCompilationUnit, Vec<Diagnostic>> {
        match unit_id {
            "project:shared" => {
                let mut writer = PawnWriter::new();
                Self::emit_header(&mut writer)?;
                Self::emit_struct_definitions(ir, &mut writer)?;
                Self::emit_global_variables(ir, &mut writer)?;
                Ok(PawnBackendCompilationUnit {
                    id: unit_id.to_string(),
                    kind: PawnBackendCompilationUnitKind::Shared,
                    generated: writer.finish(),
                })
            }
            "eventGraph" => {
                let event_graph = ir.graphs.iter()
                    .find(|graph| matches!(&graph.kind, IrGraphKind::Event))
                    .ok_or_else(|| vec![super::backend_diagnostic(
                        "VISUAL_BACKEND_EVENT_GRAPH_NOT_FOUND",
                        "Visual IR не содержит Event Graph",
                    ).with_graph_context("VisualProject".to_string(), None)])?;
                let mut writer = PawnWriter::new();
                if !ir.functions.is_empty() {
                    writer.push_blank_line();
                }
                let graph_source_map = Self::source_map_for_graph(source_map, Some(event_graph));
                let has_callbacks = event_graph.operations.iter()
                    .any(|operation| matches!(&operation.opcode, IrOpcode::Event { .. }));
                let has_init = event_graph.operations.iter().any(|operation| {
                    matches!(&operation.opcode, IrOpcode::Event { kind } if kind == "event_init")
                });
                PawnEventCallbackEmitter::emit(ir, &graph_source_map, &mut writer)?;
                if !has_init {
                    if has_callbacks {
                        writer.push_blank_line();
                    }
                    Self::emit_default_game_mode_init(&mut writer);
                }
                Ok(PawnBackendCompilationUnit {
                    id: unit_id.to_string(),
                    kind: PawnBackendCompilationUnitKind::Event,
                    generated: writer.finish(),
                })
            }
            "project:entry-point" => {
                let mut writer = PawnWriter::new();
                Self::emit_entry_point(&mut writer);
                Ok(PawnBackendCompilationUnit {
                    id: unit_id.to_string(),
                    kind: PawnBackendCompilationUnitKind::EntryPoint,
                    generated: writer.finish(),
                })
            }
            _ if unit_id.starts_with("function:") => {
                let function_id = unit_id.strip_prefix("function:").unwrap_or_default();
                let Some((index, function)) = ir.functions.iter().enumerate()
                    .find(|(_, function)| function.id == function_id) else {
                    return Err(vec![super::backend_diagnostic(
                        "VISUAL_BACKEND_FUNCTION_UNIT_NOT_FOUND",
                        format!("Function Graph '{}' отсутствует в Visual IR", unit_id),
                    ).with_graph_context(unit_id.to_string(), None)]);
                };
                let graph = ir.graphs.iter().find(|graph| graph.id == unit_id);
                let graph_source_map = Self::source_map_for_graph(source_map, graph);
                let mut writer = PawnWriter::new();
                if index > 0 {
                    writer.push_blank_line();
                }
                PawnFunctionModuleEmitter::emit_function(
                    ir, function, &graph_source_map, &mut writer,
                )?;
                Ok(PawnBackendCompilationUnit {
                    id: unit_id.to_string(),
                    kind: PawnBackendCompilationUnitKind::Function,
                    generated: writer.finish(),
                })
            }
            _ => Err(vec![super::backend_diagnostic(
                "VISUAL_BACKEND_UNKNOWN_COMPILATION_UNIT",
                format!("Неизвестная backend compilation unit '{}'", unit_id),
            ).with_graph_context("VisualProject".to_string(), None)]),
        }
    }

    /// Собирает единицы в единый Pawn source с глобальными SourceMap координатами.
    pub fn assemble_units(
        units: &[PawnBackendCompilationUnit],
    ) -> PawnGeneratedSource {
        let mut writer = PawnWriter::new();
        for unit in units {
            writer.append_generated(unit.generated.clone());
        }
        writer.finish()
    }

    /// Создаёт локальную SourceMap только для операций выбранного графа.
    fn source_map_for_graph(
        source_map: &SourceMap,
        graph: Option<&super::super::ir::IrGraph>,
    ) -> SourceMap {
        let mut graph_source_map = source_map.clone();
        let operation_ids = graph
            .map(|graph| {
                graph
                    .operations
                    .iter()
                    .map(|operation| operation.id.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        graph_source_map.retain_operations(&operation_ids);
        graph_source_map
    }

    // ------------------------------------------------------------------------
    // HEADER
    // ------------------------------------------------------------------------

    /// Генерирует заголовок Pawn файла и стандартные Includes.
    fn emit_header(writer: &mut PawnWriter) -> Result<(), Vec<Diagnostic>> {
        writer.push_line("// Generated by Samp Engine Visual Graph");
        writer.push_line("#include <a_samp>");
        writer.push_blank_line();

        Ok(())
    }

    // ------------------------------------------------------------------------
    // BLUEPRINT STRUCT ABI
    // ------------------------------------------------------------------------

    /// Генерирует Pawn enum-layout для каждой Blueprint Struct.
    ///
    /// Pawn хранит такие структуры как enum-indexed cell arrays:
    /// скаляр занимает одну cell, Vector/Rotator — три, Transform — девять,
    /// String — фиксированный буфер. Никакой скрытой heap-аллокации нет.
    fn emit_struct_definitions(
        ir: &VisualIr,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        for structure in &ir.structs {
            let declaration = emit_struct_declaration(structure).map_err(|diagnostic| {
                vec![diagnostic.with_graph_context("project".to_string(), None)]
            })?;

            writer.push_line(declaration);
            writer.push_blank_line();
        }

        Ok(())
    }

    // ------------------------------------------------------------------------
    // GLOBAL VARIABLES
    // ------------------------------------------------------------------------

    /// Генерирует глобальные Pawn Variables.
    ///
    /// Порядок соответствует VisualIr.globals.
    fn emit_global_variables(
        ir: &VisualIr,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        for variable in &ir.globals {
            let declaration = emit_variable_declaration_with_structs(variable, &ir.structs).map_err(|diagnostic| {
                vec![diagnostic.with_graph_context("project".to_string(), None)]
            })?;

            for line in declaration.lines() {
                writer.push_line(line);
            }
        }

        if !ir.globals.is_empty() {
            writer.push_blank_line();
        }

        Ok(())
    }

    // ------------------------------------------------------------------------
    // FUNCTION MODULES
    // ------------------------------------------------------------------------

    /// Подключает генерацию пользовательских Pawn Functions.
    ///
    /// PawnFunctionModuleEmitter отвечает за:
    /// - stock signature;
    /// - ref/out parameters;
    /// - local variables;
    /// - Function Entry;
    /// - Control Flow;
    /// - Return;
    /// - fallback return.
    fn emit_function_modules(
        ir: &VisualIr,
        source_map: &SourceMap,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        if ir.functions.is_empty() {
            return Ok(());
        }

        PawnFunctionModuleEmitter::emit(ir, source_map, writer)?;

        writer.push_blank_line();

        Ok(())
    }

    // ------------------------------------------------------------------------
    // EVENT CALLBACKS
    // ------------------------------------------------------------------------

    /// Генерирует пользовательские SA-MP callbacks.
    ///
    /// Если event_init отсутствует, создаёт стандартный OnGameModeInit,
    /// как это делает старый TypeScript Codegen.
    ///
    /// Пользовательский OnGameModeInit всегда имеет приоритет.
    fn emit_event_callbacks(
        ir: &VisualIr,
        source_map: &SourceMap,
        has_game_mode_init: bool,
        has_event_callbacks: bool,
        writer: &mut PawnWriter,
    ) -> Result<(), Vec<Diagnostic>> {
        PawnEventCallbackEmitter::emit(ir, source_map, writer)?;

        // --------------------------------------------------------------------
        // DEFAULT GAME MODE INIT
        // --------------------------------------------------------------------

        if !has_game_mode_init {
            // Если пользовательские callbacks уже были записаны,
            // отделяем стандартный callback пустой строкой.
            if has_event_callbacks {
                writer.push_blank_line();
            }

            Self::emit_default_game_mode_init(writer);
        }

        Ok(())
    }

    /// Генерирует стандартный OnGameModeInit.
    ///
    /// Сохраняет совместимость с TypeScript Codegen.
    fn emit_default_game_mode_init(writer: &mut PawnWriter) {
        writer.push_line("public OnGameModeInit()");
        writer.push_line("{");

        writer.push_line(format!(
            "    SetGameModeText(\"{}\");",
            DEFAULT_GAME_MODE_TEXT
        ));

        writer.push_line("    return 1;");
        writer.push_line("}");
    }

    // ------------------------------------------------------------------------
    // PAWN ENTRY POINT
    // ------------------------------------------------------------------------

    /// Генерирует Pawn main().
    ///
    /// SA-MP Game Mode должен содержать entry point.
    fn emit_entry_point(writer: &mut PawnWriter) {
        writer.push_blank_line();
        writer.push_line("main() {}");
    }
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::PawnSourceGenerator;

    use crate::visual::compiler::backend::PawnWriter;

    use crate::visual::compiler::ir::{IrGraphKind, IrOpcode};

    use crate::visual::compiler::lowering::lower_visual_project_json;

    const FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/visual-codegen-integration.json");

    // ------------------------------------------------------------------------
    // COMPLETE PAWN SOURCE
    // ------------------------------------------------------------------------

    #[test]
    fn independent_backend_units_assemble_to_the_full_source() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let full = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Полная генерация должна завершиться успешно");
        let units = PawnSourceGenerator::generate_units(&lowered.ir, &lowered.source_map)
            .expect("Независимые units должны генерироваться");
        let assembled = PawnSourceGenerator::assemble_units(&units);

        assert_eq!(
            assembled.code, full.code,
            "Сборка независимых units должна быть byte-for-byte эквивалентна full generation"
        );
        assert_eq!(
            assembled.source_map, full.source_map,
            "SourceMap независимых units должен совпадать с full generation"
        );
        assert_eq!(units.len(), lowered.ir.functions.len() + 3);
        assert_eq!(units.first().map(|unit| unit.id.as_str()), Some("project:shared"));
        assert_eq!(units.last().map(|unit| unit.id.as_str()), Some("project:entry-point"));
    }

    #[test]
    fn generating_each_backend_unit_independently_matches_bulk_generation() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");
        let bulk = PawnSourceGenerator::generate_units(&lowered.ir, &lowered.source_map)
            .expect("Bulk units должны генерироваться");
        let individual = bulk.iter().map(|unit| {
            PawnSourceGenerator::generate_unit(&lowered.ir, &lowered.source_map, &unit.id)
                .expect("Каждая unit должна генерироваться отдельно")
        }).collect::<Vec<_>>();
        assert_eq!(individual, bulk);
        assert_eq!(
            PawnSourceGenerator::assemble_units(&individual),
            PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
                .expect("Full source должен генерироваться")
        );
    }

    #[test]
    fn generates_complete_pawn_source() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Full Pawn Source должен успешно генерироваться");

        let code = &generated.code;

        assert!(
            code.starts_with("// Generated by Samp Engine Visual Graph\n#include <a_samp>\n"),
            "Pawn Source должен начинаться с Generated Header и Include"
        );

        assert!(
            code.contains("new score = 5;"),
            "Global Integer должен генерироваться"
        );

        assert!(
            code.contains("new welcome[144] = "),
            "Global String должен генерироваться как Pawn Array"
        );

        assert!(
            code.contains("stock CalculateScore(base, &bonus)"),
            "Function Module должен генерировать Pawn Signature"
        );

        assert!(
            code.contains("public OnGameModeInit()"),
            "Event Callback должен генерироваться"
        );

        assert!(
            code.contains("main() {}"),
            "Pawn Source должен иметь main()"
        );

        assert_eq!(
            code.lines().last(),
            Some("main() {}"),
            "main() должен быть последней строкой Generated Source"
        );

        assert_eq!(
            code.matches("main() {}").count(),
            1,
            "Должен генерироваться ровно один main()"
        );
    }

    // ------------------------------------------------------------------------
    // BLUEPRINT STRUCT ABI
    // ------------------------------------------------------------------------

    #[test]
    fn emits_blueprint_structs_as_pawn_enum_layouts_in_shared_unit() {
        let mut document: serde_json::Value = serde_json::from_str(FIXTURE)
            .expect("Fixture должен быть корректным JSON");
        document["structs"] = serde_json::json!([
            {
                "id": "struct_player_state",
                "name": "PlayerState",
                "fields": [
                    { "id": "field_health", "name": "Health", "type": "integer" },
                    { "id": "field_position", "name": "Position", "type": "vector" },
                    { "id": "field_rotation", "name": "Rotation", "type": "rotator" },
                    { "id": "field_name", "name": "Name", "type": "string" }
                ]
            }
        ]);

        let lowered = lower_visual_project_json(&document.to_string())
            .expect("Blueprint Struct должна преобразоваться в IR");
        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Pawn Backend должен генерировать Struct ABI");

        let expected_layout = concat!(
            "enum E_PlayerState\n",
            "{\n",
            "    PlayerState_Health,\n",
            "    Float:PlayerState_Position[3],\n",
            "    Float:PlayerState_Rotation[3],\n",
            "    PlayerState_Name[144]\n",
            "}"
        );
        assert!(generated.code.contains(expected_layout));

        let units = PawnSourceGenerator::generate_units(&lowered.ir, &lowered.source_map)
            .expect("Shared unit должен генерироваться независимо");
        let shared = units.iter()
            .find(|unit| unit.id == "project:shared")
            .expect("Shared unit должен существовать");
        assert!(shared.generated.code.contains(expected_layout));

        let standalone = PawnSourceGenerator::generate_unit(
            &lowered.ir,
            &lowered.source_map,
            "project:shared",
        ).expect("Standalone shared unit должен генерироваться");
        assert!(standalone.generated.code.contains(expected_layout));
    }

    #[test]
    fn emits_global_and_local_structure_variable_storage() {
        let mut document: serde_json::Value = serde_json::from_str(FIXTURE)
            .expect("Fixture должен быть корректным JSON");
        document["structs"] = serde_json::json!([{
            "id": "struct_player_state",
            "name": "PlayerState",
            "fields": [
                { "id": "field_health", "name": "Health", "type": "integer" },
                { "id": "field_position", "name": "Position", "type": "vector" }
            ]
        }]);
        document["globals"].as_array_mut()
            .expect("Globals должны быть массивом")
            .push(serde_json::json!({
                "id": "var_global_state",
                "name": "global_state",
                "type": "integer",
                "scope": "global",
                "containerKind": "structure",
                "structureId": "struct_player_state"
            }));
        let function_id = document["functions"][0]["id"].as_str()
            .expect("Fixture должен содержать функцию").to_string();
        document["functions"][0]["localVariables"].as_array_mut()
            .expect("Local Variables должны быть массивом")
            .push(serde_json::json!({
                "id": "var_local_state",
                "name": "local_state",
                "type": "integer",
                "scope": "local",
                "functionId": function_id,
                "containerKind": "structure",
                "structureId": "struct_player_state"
            }));

        let lowered = lower_visual_project_json(&document.to_string())
            .expect("Structure variables должны lower-иться");
        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Global и Local Struct ABI должны генерироваться");
        assert!(generated.code.contains("new global_state[E_PlayerState];"));
        assert!(generated.code.contains("new local_state[E_PlayerState];"));
    }

    #[test]
    fn rejects_invalid_pawn_names_in_blueprint_struct_abi() {
        let mut document: serde_json::Value = serde_json::from_str(FIXTURE)
            .expect("Fixture должен быть корректным JSON");
        document["structs"] = serde_json::json!([
            {
                "id": "struct_invalid",
                "name": "Player-State",
                "fields": [
                    { "id": "field_value", "name": "Value", "type": "integer" }
                ]
            }
        ]);

        let result = lower_visual_project_json(&document.to_string());

        assert!(
            result.is_err(),
            "Недопустимый Pawn identifier должен отклоняться до генерации кода"
        );
        assert!(
            result
                .expect_err("Невалидное имя структуры должно быть отклонено")
                .contains("Player-State"),
            "Диагностика должна содержать исходное имя структуры"
        );
    }

    // ------------------------------------------------------------------------
    // SECTION ORDER
    // ------------------------------------------------------------------------

    #[test]
    fn emits_source_sections_in_deterministic_order() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Pawn Source должен успешно генерироваться");

        let code = &generated.code;

        let header_position = code
            .find("// Generated by Samp Engine Visual Graph")
            .expect("Header должен существовать");

        let include_position = code
            .find("#include <a_samp>")
            .expect("Include должен существовать");

        let global_position = code
            .find("new score = 5;")
            .expect("Global должен существовать");

        let function_position = code
            .find("stock CalculateScore")
            .expect("Function должен существовать");

        let event_position = code
            .find("public OnGameModeInit()")
            .expect("Event Callback должен существовать");

        let main_position = code.find("main() {}").expect("main() должен существовать");

        assert!(
            header_position < include_position
                && include_position < global_position
                && global_position < function_position
                && function_position < event_position
                && event_position < main_position,
            "Секции должны идти в порядке Header -> Includes -> Globals -> Functions -> Events -> main"
        );
    }

    // ------------------------------------------------------------------------
    // EVENT INIT FALLBACK
    // ------------------------------------------------------------------------

    #[test]
    fn creates_default_game_mode_init_when_user_event_is_missing() {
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
            .find(|operation| {
                matches!(
                    &operation.opcode,
                    IrOpcode::Event { kind } if kind == "event_init"
                )
            })
            .expect("Fixture должен содержать event_init");

        let IrOpcode::Event { kind } = &mut event_operation.opcode else {
            unreachable!();
        };

        // event_exit имеет ту же структуру параметров, что и event_init.
        // Меняем только callback kind.
        *kind = "event_exit".to_string();

        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Проект должен генерироваться с Default Game Mode Init");

        assert!(
            generated.code.contains("public OnGameModeExit()"),
            "Пользовательский event_exit должен остаться"
        );

        assert!(
            generated.code.contains("public OnGameModeInit()"),
            "При отсутствии event_init должен появиться стандартный callback"
        );

        assert!(
            generated.code.contains("SetGameModeText(\"Samp Engine\");"),
            "Default Game Mode должен устанавливать название режима"
        );

        assert_eq!(
            generated.code.matches("public OnGameModeInit()").count(),
            1,
            "Должен существовать ровно один default OnGameModeInit"
        );
    }

    // ------------------------------------------------------------------------
    // CUSTOM EVENT INIT PRIORITY
    // ------------------------------------------------------------------------

    #[test]
    fn does_not_override_custom_game_mode_init() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Pawn Source должен успешно генерироваться");

        assert_eq!(
            generated.code.matches("public OnGameModeInit()").count(),
            1,
            "Пользовательский callback не должен дублироваться"
        );

        assert!(
            !generated.code.contains("SetGameModeText(\"Samp Engine\");"),
            "Default Game Mode Text не должен добавляться при пользовательском event_init"
        );
    }

    // ------------------------------------------------------------------------
    // SOURCE MAP
    // ------------------------------------------------------------------------

    #[test]
    fn preserves_source_map_for_function_and_event_nodes() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let generated = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Pawn Source должен успешно генерироваться");

        let function_mapping = generated
            .source_map
            .iter()
            .find(|mapping| {
                mapping.source_graph_id == "function:fn_calculate_score"
                    && mapping.source_node_id == "function_branch"
            })
            .expect("Function Branch должен иметь SourceMap");

        let line_count = generated.code.lines().count();

        assert!(
            function_mapping.generated_line_start > 0
                && function_mapping.generated_line_end >= function_mapping.generated_line_start
                && function_mapping.generated_line_end <= line_count,
            "Function SourceMap должен указывать на реальные строки Pawn Source"
        );

        let mapped_line = generated
            .code
            .lines()
            .nth(function_mapping.generated_line_start - 1)
            .expect("Mapped line должен существовать");

        assert_eq!(mapped_line, "    if (true)");

        for mapping in &generated.source_map {
            assert!(
                mapping.generated_line_start > 0 && mapping.generated_line_end <= line_count,
                "Каждый SourceMap range должен находиться внутри Generated Source"
            );
        }
    }

    // ------------------------------------------------------------------------
    // EXISTING WRITER OFFSET
    // ------------------------------------------------------------------------

    #[test]
    fn appends_full_source_after_existing_writer_content() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let mut writer = PawnWriter::new();

        writer.push_line("// Existing generated header");

        PawnSourceGenerator::emit(&lowered.ir, &lowered.source_map, &mut writer)
            .expect("Full Source должен добавляться в существующий Writer");

        let generated = writer.finish();

        assert!(
            generated
                .code
                .starts_with("// Existing generated header\n// Generated by Samp Engine"),
            "Старый Writer content должен оставаться перед новым Source"
        );

        let function_mapping = generated
            .source_map
            .iter()
            .find(|mapping| mapping.source_node_id == "function_branch")
            .expect("Function Branch должен иметь SourceMap");

        assert!(
            function_mapping.generated_line_start > 2,
            "SourceMap должен учитывать строки существующего Writer"
        );
    }

    // ------------------------------------------------------------------------
    // TRANSACTIONAL GENERATION
    // ------------------------------------------------------------------------

    #[test]
    fn keeps_destination_writer_unchanged_when_generation_fails() {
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
            .expect("Event Node должен существовать");

        let IrOpcode::Event { kind } = &mut event_operation.opcode else {
            unreachable!();
        };

        *kind = "event_unknown".to_string();

        let mut writer = PawnWriter::new();

        writer.push_line("// Existing source must survive");

        let result = PawnSourceGenerator::emit(&lowered.ir, &lowered.source_map, &mut writer);

        assert!(
            result.is_err(),
            "Неизвестный Event должен отклоняться Backend"
        );

        assert_eq!(
            writer.finish().code,
            "// Existing source must survive\n",
            "При ошибке генерации внешний Writer не должен изменяться"
        );
    }

    // ------------------------------------------------------------------------
    // DETERMINISTIC OUTPUT
    // ------------------------------------------------------------------------

    #[test]
    fn generates_deterministic_output_for_same_visual_ir() {
        let lowered = lower_visual_project_json(FIXTURE)
            .expect("Fixture должен успешно преобразовываться в IR");

        let first = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Первая генерация должна пройти");

        let second = PawnSourceGenerator::generate(&lowered.ir, &lowered.source_map)
            .expect("Вторая генерация должна пройти");

        assert_eq!(
            first.code, second.code,
            "Генератор должен выдавать одинаковый Pawn Source для одинакового IR"
        );

        assert_eq!(
            first.source_map, second.source_map,
            "SourceMap должен быть детерминированным"
        );
    }
}
