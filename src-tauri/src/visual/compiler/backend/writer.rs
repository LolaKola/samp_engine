use super::super::ir::{IrOperation, OperationId};

use super::super::source_map::{SourceMap, SourceOrigin};

/// Привязка диапазона сгенерированного Pawn-кода к Visual Node.
///
/// Номера строк начинаются с 1.
/// generated_line_end является включительной границей.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnSourceMapping {
    pub generated_line_start: usize,
    pub generated_line_end: usize,

    pub operation_id: OperationId,

    pub source_graph_id: String,
    pub source_node_id: String,
}

/// Результат построения Pawn source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnGeneratedSource {
    pub code: String,
    pub source_map: Vec<PawnSourceMapping>,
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
                let is_same_operation =
                    previous.operation_id == mapping.operation_id
                        && previous.source_graph_id == mapping.source_graph_id
                        && previous.source_node_id == mapping.source_node_id;

                let is_contiguous =
                    previous.generated_line_end + 1 == mapping.generated_line_start;

                if is_same_operation && is_contiguous {
                    previous.generated_line_end = mapping.generated_line_end;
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

        self.lines.push(line.into());

        if let Some(previous) = self.source_map.last_mut() {
            let is_same_operation = previous.operation_id == *operation_id
                && previous.source_graph_id == origin.graph_id
                && previous.source_node_id == origin.node_id;

            let is_contiguous = previous.generated_line_end + 1 == line_number;

            if is_same_operation && is_contiguous {
                previous.generated_line_end = line_number;
                return;
            }
        }

        self.source_map.push(PawnSourceMapping {
            generated_line_start: line_number,
            generated_line_end: line_number,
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
            code,
            source_map: self.source_map,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PawnWriter;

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

        fragment.push_mapped_line(
            "print(\"Fragment\");",
            &operation_id,
            &origin,
        );

        writer.append(fragment);

        let generated = writer.finish();

        assert_eq!(
            generated.code,
            "#include <a_samp>\nprint(\"Fragment\");\n"
        );

        assert_eq!(generated.source_map.len(), 1);

        assert_eq!(
            generated.source_map[0].generated_line_start,
            2,
        );

        assert_eq!(
            generated.source_map[0].generated_line_end,
            2,
        );

        assert_eq!(
            generated.source_map[0].source_node_id,
            "print_0",
        );
    }

    #[test]
    fn writer_merges_contiguous_ranges_after_append() {
        let mut writer = PawnWriter::new();

        let operation_id = operation_id();
        let origin = source_origin();

        writer.push_mapped_line(
            "print(\"First\");",
            &operation_id,
            &origin,
        );

        let mut fragment = PawnWriter::new();

        fragment.push_mapped_line(
            "print(\"Second\");",
            &operation_id,
            &origin,
        );

        writer.append(fragment);

        let generated = writer.finish();

        assert_eq!(generated.source_map.len(), 1);

        assert_eq!(
            generated.source_map[0].generated_line_start,
            1,
        );

        assert_eq!(
            generated.source_map[0].generated_line_end,
            2,
        );
    }
}
