use super::super::ir::{IrOperation, OperationId};
use super::super::optimization::OptimizationReport;

use crate::diagnostics::{Diagnostic, SourcePosition};

use serde::{Deserialize, Serialize};

use super::super::source_map::{SourceMap, SourceOrigin};

/// Привязка диапазона сгенерированного Pawn-кода к Visual Node.
///
/// Номера строк начинаются с 1.
/// generated_line_end является включительной границей.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PawnSourceMapping {
    pub generated_line_start: usize,
    pub generated_line_end: usize,
    /// Нулевая колонка начала первой строки (UTF-16 code units, LSP).
    pub generated_column_start: usize,
    /// Исключающая колонка конца последней строки (UTF-16 code units, LSP).
    pub generated_column_end: usize,

    pub operation_id: OperationId,

    pub source_graph_id: String,
    pub source_node_id: String,
}

/// Результат построения Pawn source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PawnGeneratedSource {
    /// Версия формата SourceMap с точными UTF-16 колонками.
    pub source_map_version: u8,

    /// Полный Pawn Source.
    pub code: String,

    /// Привязка сгенерированных строк к Visual Nodes.
    pub source_map: Vec<PawnSourceMapping>,

    /// Статические диагностики анализа Visual IR до Pawn Backend.
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,

    /// Метрики оптимизации исходного Visual IR.
    #[serde(default)]
    pub optimization_report: OptimizationReport,
}

// ============================================================================
// SOURCE MAP LOOKUP
// ============================================================================

impl PawnSourceMapping {
    /// Проверяет, относится ли LSP-строка к этому mapping range.
    ///
    /// PawnSourceMapping:
    /// - generated_line_start — 1-based;
    /// - generated_line_end — 1-based inclusive.
    ///
    /// LSP:
    /// - position.line — 0-based.
    ///
    /// Поэтому перед сравнением LSP line преобразуется
    /// в 1-based Pawn line.
    pub fn contains_lsp_line(&self, line: u32) -> bool {
        let Some(generated_line) = usize::try_from(line)
            .ok()
            .and_then(|line| line.checked_add(1))
        else {
            return false;
        };

        generated_line >= self.generated_line_start && generated_line <= self.generated_line_end
    }
}

impl PawnGeneratedSource {
    /// Находит Visual Node по позиции в сгенерированном Pawn-файле.
    ///
    /// Используется для:
    /// - диагностики pawncc;
    /// - перехода от compiler error к Visual Node;
    /// - подсветки исходного узла;
    /// - будущей синхронизации Debugger и Blueprint Editor.
    ///
    /// Колонки SourceMap используют UTF-16 code units, как LSP.
    /// Они позволяют редактору подсвечивать точный диапазон внутри строки.
    pub fn mapping_at_lsp_position(&self, position: SourcePosition) -> Option<&PawnSourceMapping> {
        self.source_map
            .iter()
            .find(|mapping| mapping.contains_lsp_line(position.line))
    }

    /// Возвращает все сгенерированные диапазоны конкретного Visual Node.
    ///
    /// Один Node может создавать несколько раздельных участков кода.
    ///
    /// Например:
    /// - Branch создаёт if и else;
    /// - Sequence создаёт несколько участков;
    /// - сложная операция может создавать несколько выражений.
    ///
    /// Поэтому здесь используется Iterator, а не Option.
    pub fn mappings_for_source_node<'a>(
        &'a self,
        graph_id: &'a str,
        node_id: &'a str,
    ) -> impl Iterator<Item = &'a PawnSourceMapping> + 'a {
        self.source_map.iter().filter(move |mapping| {
            mapping.source_graph_id == graph_id && mapping.source_node_id == node_id
        })
    }

    /// Добавляет Visual Graph context к диагностике Pawn Compiler.
    ///
    /// Важно:
    /// - diagnostic.location остаётся привязанным к .pwn;
    /// - graph_id и node_id указывают на Visual Node;
    /// - чужие документы не обрабатываются;
    /// - если строка не имеет mapping, диагностика остаётся неизменной.
    ///
    /// generated_uri должен совпадать с URI файла, который компилировался.
    pub fn map_diagnostic_to_visual(
        &self,
        diagnostic: Diagnostic,
        generated_uri: &str,
    ) -> Diagnostic {
        let mapping = diagnostic
            .location
            .as_ref()
            .filter(|location| location.uri == generated_uri)
            .and_then(|location| self.mapping_at_lsp_position(location.range.start));

        let Some(mapping) = mapping else {
            return diagnostic;
        };

        diagnostic.with_graph_context(
            mapping.source_graph_id.clone(),
            Some(mapping.source_node_id.clone()),
        )
    }

    /// Обогащает набор диагностик данными Visual Graph.
    ///
    /// Диагностики без SourceMap сохраняются.
    /// Порядок сообщений не изменяется.
    pub fn map_diagnostics_to_visual(
        &self,
        diagnostics: impl IntoIterator<Item = Diagnostic>,
        generated_uri: &str,
    ) -> Vec<Diagnostic> {
        diagnostics
            .into_iter()
            .map(|diagnostic| self.map_diagnostic_to_visual(diagnostic, generated_uri))
            .collect()
    }
}

/// Единая точка записи Pawn-кода.
///
/// Writer:
/// - сохраняет порядок строк;
/// - управляет пустыми строками;
/// - отслеживает исходные операции;
/// - объединяет соседние диапазоны одной операции.
#[derive(Debug, Clone, Default)]
pub struct PawnWriter {
    lines: Vec<String>,
    source_map: Vec<PawnSourceMapping>,
}

impl PawnWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Добавляет обычную строку без привязки к Visual Node.
    pub fn push_line(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    /// Добавляет пустую строку.
    pub fn push_blank_line(&mut self) {
        self.lines.push(String::new());
    }

    /// Добавляет содержимое другого Writer в текущий Writer.
    ///
    /// Все SourceMap ranges автоматически смещаются
    /// относительно текущего количества строк.
    ///
    /// Соседние диапазоны одной Operation объединяются,
    /// если между ними нет разрыва.
    ///
    /// Метод нужен для безопасной сборки отдельных модулей:
    /// - Global declarations;
    /// - Function modules;
    /// - Event callbacks;
    /// - Generated Pawn source.
    pub fn append(&mut self, mut other: Self) {
        let line_offset = self.lines.len();

        self.lines.append(&mut other.lines);

        for mut mapping in other.source_map.drain(..) {
            mapping.generated_line_start += line_offset;
            mapping.generated_line_end += line_offset;

            if let Some(previous) = self.source_map.last_mut() {
                let is_same_operation = previous.operation_id == mapping.operation_id
                    && previous.source_graph_id == mapping.source_graph_id
                    && previous.source_node_id == mapping.source_node_id;

                let is_contiguous = previous.generated_line_end + 1 == mapping.generated_line_start;

                if is_same_operation && is_contiguous {
                    previous.generated_line_end = mapping.generated_line_end;
                    previous.generated_column_end = mapping.generated_column_end;
                    continue;
                }
            }

            self.source_map.push(mapping);
        }
    }

    /// Добавляет ранее сгенерированный backend unit с корректным смещением SourceMap.
    ///
    /// Unit хранит локальные номера строк; при сборке проекта они переводятся
    /// в глобальные координаты итогового Pawn-файла.
    pub fn append_generated(&mut self, generated: PawnGeneratedSource) {
        let line_offset = self.lines.len();
        let code_without_final_newline = generated
            .code
            .strip_suffix('\n')
            .unwrap_or(&generated.code);

        if !code_without_final_newline.is_empty() {
            self.lines.extend(
                code_without_final_newline
                    .split('\n')
                    .map(str::to_string),
            );
        }

        for mut mapping in generated.source_map {
            mapping.generated_line_start += line_offset;
            mapping.generated_line_end += line_offset;

            if let Some(previous) = self.source_map.last_mut() {
                let is_same_operation = previous.operation_id == mapping.operation_id
                    && previous.source_graph_id == mapping.source_graph_id
                    && previous.source_node_id == mapping.source_node_id;
                let is_contiguous = previous.generated_line_end + 1 == mapping.generated_line_start;

                if is_same_operation && is_contiguous {
                    previous.generated_line_end = mapping.generated_line_end;
                    previous.generated_column_end = mapping.generated_column_end;
                    continue;
                }
            }

            self.source_map.push(mapping);
        }
    }

    /// Текущий номер следующей генерируемой строки.
    ///
    /// Строки нумеруются с единицы.
    pub fn next_line_number(&self) -> usize {
        self.lines.len() + 1
    }

    /// Добавляет строку Pawn-кода с привязкой к исходной операции.
    ///
    /// Если предыдущая строка принадлежит той же операции
    /// и диапазоны непрерывны, диапазон расширяется.
    pub fn push_mapped_line(
        &mut self,
        line: impl Into<String>,
        operation_id: &OperationId,
        origin: &SourceOrigin,
    ) {
        let line_number = self.next_line_number();
        let line = line.into();
        let generated_column_end = line.encode_utf16().count();

        self.lines.push(line);

        if let Some(previous) = self.source_map.last_mut() {
            let is_same_operation = previous.operation_id == *operation_id
                && previous.source_graph_id == origin.graph_id
                && previous.source_node_id == origin.node_id;

            let is_contiguous = previous.generated_line_end + 1 == line_number;

            if is_same_operation && is_contiguous {
                previous.generated_line_end = line_number;
                previous.generated_column_end = generated_column_end;
                return;
            }
        }

        self.source_map.push(PawnSourceMapping {
            generated_line_start: line_number,
            generated_line_end: line_number,
            generated_column_start: 0,
            generated_column_end,
            operation_id: operation_id.clone(),
            source_graph_id: origin.graph_id.clone(),
            source_node_id: origin.node_id.clone(),
        });
    }

    /// Добавляет строку непосредственно по IrOperation и SourceMap.
    ///
    /// Отсутствие Source Origin считается ошибкой:
    /// генератор не должен терять трассировку исходного кода.
    pub fn push_operation_line(
        &mut self,
        line: impl Into<String>,
        operation: &IrOperation,
        source_map: &SourceMap,
    ) -> Result<(), String> {
        let origin = source_map.get(&operation.id).ok_or_else(|| {
            format!(
                "Pawn Writer: отсутствует Source Origin для Operation {}",
                operation.source_node_id
            )
        })?;

        self.push_mapped_line(line, &operation.id, origin);

        Ok(())
    }

    /// Возвращает готовый Pawn source и его Source Map.
    ///
    /// Для непустого файла добавляется завершающий перевод строки.
    pub fn finish(self) -> PawnGeneratedSource {
        let mut code = self.lines.join("\n");

        if !self.lines.is_empty() {
            code.push('\n');
        }

        PawnGeneratedSource {
            source_map_version: 2,
            code,
            source_map: self.source_map,
            diagnostics: Vec::new(),
            optimization_report: OptimizationReport::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PawnGeneratedSource, PawnWriter};

    use crate::diagnostics::{
        Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
        SourcePosition, SourceRange,
    };

    use crate::visual::compiler::ir::OperationId;
    use crate::visual::compiler::source_map::SourceOrigin;

    fn operation_id() -> OperationId {
        OperationId {
            graph_id: "eventGraph".to_string(),
            node_id: "print_0".to_string(),
            ordinal: 0,
        }
    }

    fn source_origin() -> SourceOrigin {
        SourceOrigin {
            graph_id: "eventGraph".to_string(),
            node_id: "print_0".to_string(),
        }
    }

    #[test]
    fn writer_preserves_line_order_and_trailing_newline() {
        let mut writer = PawnWriter::new();

        writer.push_line("#include <a_samp>");
        writer.push_blank_line();
        writer.push_line("main() {}");

        let generated = writer.finish();

        assert_eq!(generated.code, "#include <a_samp>\n\nmain() {}\n");

        assert!(generated.source_map.is_empty());
    }

    #[test]
    fn writer_tracks_generated_lines() {
        let mut writer = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        writer.push_mapped_line("print(\"First\");", &operation_id, &origin);

        writer.push_mapped_line("print(\"Second\");", &operation_id, &origin);

        let generated = writer.finish();

        assert_eq!(generated.source_map.len(), 1);

        let mapping = &generated.source_map[0];

        assert_eq!(mapping.generated_line_start, 1);
        assert_eq!(mapping.generated_line_end, 2);
        assert_eq!(mapping.generated_column_start, 0);
        assert_eq!(
            mapping.generated_column_end,
            "print(\"Second\");".encode_utf16().count()
        );
        assert_eq!(mapping.operation_id.node_id, "print_0");
        assert_eq!(mapping.source_node_id, "print_0");
    }

    #[test]
    fn writer_splits_non_contiguous_operation_ranges() {
        let mut writer = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        writer.push_mapped_line("print(\"First\");", &operation_id, &origin);

        writer.push_blank_line();

        writer.push_line("// Unmapped");

        writer.push_mapped_line("print(\"Second\");", &operation_id, &origin);

        let generated = writer.finish();

        assert_eq!(generated.source_map.len(), 2);

        assert_eq!(generated.source_map[0].generated_line_start, 1);

        assert_eq!(generated.source_map[0].generated_line_end, 1);

        assert_eq!(generated.source_map[1].generated_line_start, 4);

        assert_eq!(generated.source_map[1].generated_line_end, 4);
    }

    #[test]
    fn writer_appends_fragments_and_offsets_source_mapping() {
        let mut writer = PawnWriter::new();

        writer.push_line("#include <a_samp>");

        let mut fragment = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        fragment.push_mapped_line("print(\"Fragment\");", &operation_id, &origin);

        writer.append(fragment);

        let generated = writer.finish();

        assert_eq!(generated.code, "#include <a_samp>\nprint(\"Fragment\");\n");

        assert_eq!(generated.source_map.len(), 1);

        assert_eq!(generated.source_map[0].generated_line_start, 2,);

        assert_eq!(generated.source_map[0].generated_line_end, 2,);

        assert_eq!(generated.source_map[0].source_node_id, "print_0",);
    }

    #[test]
    fn writer_merges_contiguous_ranges_after_append() {
        let mut writer = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        writer.push_mapped_line("print(\"First\");", &operation_id, &origin);

        let mut fragment = PawnWriter::new();

        fragment.push_mapped_line("print(\"Second\");", &operation_id, &origin);

        writer.append(fragment);

        let generated = writer.finish();

        assert_eq!(generated.source_map.len(), 1);

        assert_eq!(generated.source_map[0].generated_line_start, 1,);

        assert_eq!(generated.source_map[0].generated_line_end, 2,);
    }

    // ========================================================================
    // SOURCE MAP LOOKUP
    // ========================================================================

    fn generated_source_with_multiple_ranges() -> PawnGeneratedSource {
        let mut writer = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        writer.push_line("#include <a_samp>");

        writer.push_mapped_line("if (playerid == INVALID_PLAYER_ID)", &operation_id, &origin);

        writer.push_blank_line();

        writer.push_line("// Unmapped generated helper");

        writer.push_mapped_line(
            "SendClientMessage(playerid, -1, \"Hello\");",
            &operation_id,
            &origin,
        );

        writer.finish()
    }

    fn compiler_diagnostic(uri: &str, line: u32, character: u32) -> Diagnostic {
        let position = SourcePosition::new(line, character);

        let location = SourceLocation::new(uri, SourceRange::empty(position))
            .expect("Compiler diagnostic должен иметь корректный URI");

        Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Compiler,
            DiagnosticCode::new("PAWNCC_ERROR").unwrap(),
            "Invalid expression",
        )
        .with_location(location)
    }

    #[test]
    fn resolves_visual_node_from_zero_based_lsp_line() {
        let generated = generated_source_with_multiple_ranges();

        // Pawn line 2 = LSP line 1.
        let mapping = generated
            .mapping_at_lsp_position(SourcePosition::new(1, 0))
            .expect("LSP line 1 должна находить Pawn mapping");

        assert_eq!(mapping.source_graph_id, "eventGraph",);

        assert_eq!(mapping.source_node_id, "print_0",);

        assert_eq!(mapping.generated_line_start, 2,);
    }

    #[test]
    fn returns_none_for_unmapped_generated_lines() {
        let generated = generated_source_with_multiple_ranges();

        // LSP line 2 = пустая строка Pawn.
        assert!(
            generated
                .mapping_at_lsp_position(SourcePosition::new(2, 0))
                .is_none(),
            "Пустая строка не должна привязываться к Visual Node"
        );

        // LSP line 3 = обычный helper comment.
        assert!(
            generated
                .mapping_at_lsp_position(SourcePosition::new(3, 0))
                .is_none(),
            "Непривязанная строка не должна создавать ложный mapping"
        );
    }

    #[test]
    fn finds_all_disjoint_ranges_for_same_visual_node() {
        let generated = generated_source_with_multiple_ranges();

        let mappings = generated
            .mappings_for_source_node("eventGraph", "print_0")
            .collect::<Vec<_>>();

        assert_eq!(
            mappings.len(),
            2,
            "Один Visual Node может создавать несколько диапазонов"
        );

        assert_eq!(mappings[0].generated_line_start, 2,);

        assert_eq!(mappings[0].generated_line_end, 2,);

        assert_eq!(mappings[1].generated_line_start, 5,);

        assert_eq!(mappings[1].generated_line_end, 5,);
    }

    #[test]
    fn maps_compiler_diagnostic_to_visual_node() {
        let generated = generated_source_with_multiple_ranges();

        let uri = "file:///gamemodes/test.pwn";

        let diagnostic = compiler_diagnostic(uri, 1, 5);

        let mapped = generated.map_diagnostic_to_visual(diagnostic, uri);

        assert_eq!(mapped.graph_id.as_deref(), Some("eventGraph"),);

        assert_eq!(mapped.node_id.as_deref(), Some("print_0"),);

        assert_eq!(mapped.code.as_str(), "PAWNCC_ERROR",);

        assert_eq!(mapped.message, "Invalid expression",);

        assert_eq!(
            mapped
                .location
                .as_ref()
                .map(|location| location.uri.as_str()),
            Some(uri),
            "Исходная Pawn location должна сохраняться"
        );
    }

    #[test]
    fn does_not_map_diagnostics_from_another_document() {
        let generated = generated_source_with_multiple_ranges();

        let diagnostic = compiler_diagnostic("file:///gamemodes/another.pwn", 1, 0);

        let mapped = generated.map_diagnostic_to_visual(diagnostic, "file:///gamemodes/test.pwn");

        assert!(
            mapped.graph_id.is_none(),
            "Чужой документ не должен привязываться к Visual Graph"
        );

        assert!(
            mapped.node_id.is_none(),
            "Чужой документ не должен привязываться к Visual Node"
        );
    }

    #[test]
    fn maps_diagnostic_batches_without_changing_order() {
        let generated = generated_source_with_multiple_ranges();

        let uri = "file:///gamemodes/test.pwn";

        let diagnostics = vec![
            compiler_diagnostic(uri, 1, 0),
            compiler_diagnostic(uri, 2, 0),
            compiler_diagnostic(uri, 4, 0),
        ];

        let mapped = generated.map_diagnostics_to_visual(diagnostics, uri);

        assert_eq!(mapped.len(), 3);

        assert_eq!(mapped[0].node_id.as_deref(), Some("print_0"),);

        assert!(
            mapped[1].node_id.is_none(),
            "Диагностика на незамапленной строке должна остаться без Node"
        );

        assert_eq!(mapped[2].node_id.as_deref(), Some("print_0"),);
    }

    #[test]
    fn serializes_and_deserializes_generated_source_with_source_map() {
        let generated = generated_source_with_multiple_ranges();

        let serialized =
            serde_json::to_string(&generated).expect("Generated Source должен сериализоваться");

        assert!(serialized.contains("\"sourceMapVersion\":2"));
        assert!(serialized.contains("\"generatedColumnStart\""));
        assert!(
            serialized.contains("\"sourceMap\""),
            "JSON должен использовать camelCase"
        );

        assert!(
            serialized.contains("\"generatedLineStart\""),
            "Mapping должен сериализовать номера строк"
        );

        assert!(
            serialized.contains("\"operationId\""),
            "OperationId должен сериализоваться"
        );

        let deserialized: PawnGeneratedSource =
            serde_json::from_str(&serialized).expect("Generated Source должен десериализоваться");

        assert_eq!(
            deserialized, generated,
            "После сериализации Source и SourceMap должны сохраняться"
        );
    }
}
