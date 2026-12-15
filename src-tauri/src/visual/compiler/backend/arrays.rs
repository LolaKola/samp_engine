use super::super::ir::IrType;
use super::backend_diagnostic;
use super::types::{validate_pawn_identifier, PawnType, PAWN_STRING_CAPACITY};
use crate::diagnostics::Diagnostic;

/// Защитный предел статического массива в генерируемом Pawn.
pub const PAWN_ARRAY_MAX_CAPACITY: usize = 4096;

/// Описывает ABI статического Pawn-массива с runtime-счётчиком длины.
///
/// Pawn не предоставляет универсальные динамические массивы. Поэтому
/// Blueprint Array использует статическое хранилище и отдельный count,
/// который ограничивает логическую длину диапазоном 0..=Capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PawnArrayLayout {
    element_type: PawnType,
    capacity: usize,
}

impl PawnArrayLayout {
    /// Создаёт layout с проверкой типа и допустимой ёмкости.
    pub fn new(element_type: IrType, capacity: usize) -> Result<Self, Diagnostic> {
        let element_type = PawnType::from_ir(element_type).ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_ELEMENT_TYPE",
                "Blueprint Array не может хранить Exec",
            )
        })?;

        if capacity == 0 || capacity > PAWN_ARRAY_MAX_CAPACITY {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_CAPACITY",
                format!(
                    "Capacity массива должна находиться в диапазоне 1..={}",
                    PAWN_ARRAY_MAX_CAPACITY
                ),
            ));
        }

        Ok(Self {
            element_type,
            capacity,
        })
    }

    /// Возвращает максимальное число элементов.
    pub fn capacity(self) -> usize {
        self.capacity
    }

    /// Генерирует Pawn declaration для статического массива.
    pub fn emit_declaration(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;

        let prefix = self.element_type.tag_prefix();
        let declaration = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("new {}{}[{}];", prefix, name, self.capacity)
            }
            PawnType::String => format!(
                "new {}[{}][{}];",
                name, self.capacity, PAWN_STRING_CAPACITY
            ),
            PawnType::Vector3 | PawnType::Rotator => {
                format!("new Float:{}[{}][3];", name, self.capacity)
            }
            PawnType::Vector2 => format!("new Float:{}[{}][2];", name, self.capacity),
            PawnType::Transform => format!("new Float:{}[{}][9];", name, self.capacity),
        };

        Ok(declaration)
    }

    /// Генерирует отдельный счётчик фактически добавленных элементов.
    pub fn emit_count_declaration(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("new {}_count = 0;", name))
    }

    /// Генерирует проверку индекса по физической ёмкости массива.
    pub fn emit_index_guard(self, index_expression: &str) -> Result<String, Diagnostic> {
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!(
            "(({}) >= 0 && ({}) < {})",
            index_expression, index_expression, self.capacity
        ))
    }

    /// Генерирует проверку индекса по логической длине массива.
    pub fn emit_valid_index_guard(
        self,
        name: &str,
        index_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!(
            "(({}) >= 0 && ({}) < {}_count)",
            index_expression, index_expression, name
        ))
    }

    /// Генерирует выражение доступа к элементу массива.
    pub fn emit_element_access(
        self,
        name: &str,
        index_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса массива")?;
        Ok(format!("{}[{}]", name, index_expression))
    }

    /// Генерирует Pawn-код очистки логической длины без лишней перезаписи памяти.
    pub fn emit_clear(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("{}_count = 0;", name))
    }

    /// Генерирует копирование одного элемента между двумя массивами.
    ///
    /// Составные Pawn-массивы нельзя присваивать целиком: копируются все
    /// компоненты, а String копируется через format с ограниченным буфером.
    pub fn emit_copy_element(
        self,
        destination: &str,
        destination_index: &str,
        source: &str,
        source_index: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(destination_index, "индекса назначения")?;
        validate_expression(source_index, "индекса источника")?;

        let destination_element = format!("{}[{}]", destination, destination_index);
        let source_element = format!("{}[{}]", source, source_index);

        match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => Ok(format!(
                "{} = {};",
                destination_element, source_element
            )),
            PawnType::String => Ok(format!(
                "format({}, {}, \"%s\", {});",
                destination_element, PAWN_STRING_CAPACITY, source_element
            )),
            PawnType::Vector3 | PawnType::Rotator => {
                Ok(component_copy_loop(&destination_element, &source_element, 3))
            }
            PawnType::Vector2 => {
                Ok(component_copy_loop(&destination_element, &source_element, 2))
            }
            PawnType::Transform => {
                Ok(component_copy_loop(&destination_element, &source_element, 9))
            }
        }
    }

    /// Генерирует добавление scalar/string-значения с проверкой Capacity.
    ///
    /// Для Vector/Rotator/Transform используется emit_add_from_array, чтобы
    /// не терять компоненты составного значения при копировании.
    pub fn emit_add_value(
        self,
        name: &str,
        value_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "добавляемого значения")?;

        let destination = format!("{}[{}_count]", name, name);
        let write = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{} = {};", destination, value_expression)
            }
            PawnType::String => format!(
                "format({}, {}, \"%s\", {});",
                destination, PAWN_STRING_CAPACITY, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_COMPOSITE_ADD_REQUIRES_SOURCE",
                    "Для добавления Vector, Rotator или Transform требуется источник-массив",
                ));
            }
        };

        Ok(format!(
            "if ({}_count < {}) {{\n    {}\n    {}_count++;\n}}",
            name, self.capacity, write, name
        ))
    }

    /// Добавляет элемент из другого массива с покомпонентным копированием.
    pub fn emit_add_from_array(
        self,
        destination: &str,
        source: &str,
        source_index: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(destination)?;
        validate_pawn_identifier(source)?;
        validate_expression(source_index, "индекса источника")?;

        let copy = self.emit_copy_element(
            destination,
            &format!("{}_count", destination),
            source,
            source_index,
        )?;

        Ok(format!(
            "if ({}_count < {}) {{\n    {}\n    {}_count++;\n}}",
            destination, self.capacity, copy, destination
        ))
    }

    /// Генерирует Add Unique для поддерживаемых scalar/string типов.
    ///
    /// Составные значения требуют специализированного сравнения по компонентам
    /// и намеренно отклоняются, чтобы не создавать ложную семантику равенства.
    pub fn emit_add_unique(
        self,
        name: &str,
        value_expression: &str,
        loop_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(value_expression, "добавляемого значения")?;
        validate_pawn_identifier(loop_variable)?;
        if loop_variable == name {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_LOOP_VARIABLE_COLLISION",
                "Имя временной переменной не должно совпадать с именем массива",
            ));
        }

        let comparison = match self.element_type {
            PawnType::Cell | PawnType::Boolean | PawnType::Float => {
                format!("{}[{}] == ({})", name, loop_variable, value_expression)
            }
            PawnType::String => format!(
                "strcmp({}[{}], {}, true) == 0",
                name, loop_variable, value_expression
            ),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                return Err(backend_diagnostic(
                    "VISUAL_BACKEND_ARRAY_UNIQUE_COMPOSITE_UNSUPPORTED",
                    "Add Unique для составных элементов пока не поддерживается",
                ));
            }
        };

        let add = self.emit_add_value(name, value_expression)?;
        Ok(format!(
            "new bool:{}_found = false;\nfor (new {} = 0; {} < {}_count; {}++) {{\n    if ({}) {{\n        {}_found = true;\n        break;\n    }}\n}}\nif (!{}_found) {{\n    {}\n}}",
            name,
            loop_variable,
            loop_variable,
            name,
            loop_variable,
            comparison,
            name,
            name,
            add.replace('\n', "\n    ")
        ))
    }

    /// Генерирует удаление по индексу со сдвигом оставшихся элементов.
    pub fn emit_remove_at(
        self,
        name: &str,
        index_expression: &str,
        loop_variable: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_expression(index_expression, "индекса удаления")?;
        validate_pawn_identifier(loop_variable)?;
        if loop_variable == name {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_LOOP_VARIABLE_COLLISION",
                "Имя временной переменной не должно совпадать с именем массива",
            ));
        }

        let copy = self.emit_copy_element(
            name,
            loop_variable,
            name,
            &format!("{} + 1", loop_variable),
        )?;

        Ok(format!(
            "if (({index}) >= 0 && ({index}) < {name}_count) {{\n    for (new {loop_var} = ({index}); {loop_var} < {name}_count - 1; {loop_var}++) {{\n        {copy}\n    }}\n    {name}_count--;\n}}",
            index = index_expression,
            name = name,
            loop_var = loop_variable,
            copy = copy
        ))
    }
}

fn validate_expression(expression: &str, description: &str) -> Result<(), Diagnostic> {
    if expression.trim().is_empty() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_ARRAY_EXPRESSION",
            format!("Пустое выражение {}", description),
        ));
    }
    Ok(())
}

fn component_copy_loop(destination: &str, source: &str, component_count: usize) -> String {
    format!(
        "for (new __array_component = 0; __array_component < {count}; __array_component++) {{\n    {destination}[__array_component] = {source}[__array_component];\n}}",
        count = component_count,
        destination = destination,
        source = source
    )
}

#[cfg(test)]
mod tests {
    use super::{PawnArrayLayout, PAWN_ARRAY_MAX_CAPACITY};
    use crate::visual::compiler::ir::IrType;

    #[test]
    fn emits_scalar_and_composite_static_array_storage() {
        let cases = [
            (IrType::Integer, "new values[32];"),
            (IrType::Boolean, "new bool:values[32];"),
            (IrType::Float, "new Float:values[32];"),
            (IrType::String, "new values[32][144];"),
            (IrType::Vector3, "new Float:values[32][3];"),
            (IrType::Vector2, "new Float:values[32][2];"),
            (IrType::Rotator, "new Float:values[32][3];"),
            (IrType::Transform, "new Float:values[32][9];"),
        ];

        for (element_type, expected) in cases {
            let layout = PawnArrayLayout::new(element_type, 32).unwrap();
            assert_eq!(layout.emit_declaration("values").unwrap(), expected);
            assert_eq!(
                layout.emit_count_declaration("values").unwrap(),
                "new values_count = 0;"
            );
        }
    }

    #[test]
    fn validates_array_capacity_and_element_type() {
        assert!(PawnArrayLayout::new(IrType::Integer, 0).is_err());
        assert!(PawnArrayLayout::new(IrType::Integer, PAWN_ARRAY_MAX_CAPACITY + 1).is_err());
        assert!(PawnArrayLayout::new(IrType::Execution, 8).is_err());
        assert!(PawnArrayLayout::new(IrType::Integer, PAWN_ARRAY_MAX_CAPACITY).is_ok());
    }

    #[test]
    fn emits_bounds_guards_and_element_access() {
        let layout = PawnArrayLayout::new(IrType::Float, 64).unwrap();
        assert_eq!(
            layout.emit_index_guard("index").unwrap(),
            "((index) >= 0 && (index) < 64)"
        );
        assert_eq!(
            layout.emit_valid_index_guard("values", "index").unwrap(),
            "((index) >= 0 && (index) < values_count)"
        );
        assert_eq!(
            layout.emit_element_access("values", "index").unwrap(),
            "values[index]"
        );
        assert!(layout.emit_element_access("bad-name", "index").is_err());
        assert!(layout.emit_index_guard(" ").is_err());
    }

    #[test]
    fn emits_scalar_add_and_clear_with_capacity_guards() {
        let layout = PawnArrayLayout::new(IrType::Integer, 8).unwrap();
        assert_eq!(
            layout.emit_add_value("values", "health").unwrap(),
            "if (values_count < 8) {\n    values[values_count] = health;\n    values_count++;\n}"
        );
        assert_eq!(layout.emit_clear("values").unwrap(), "values_count = 0;");
    }

    #[test]
    fn copies_composite_values_component_by_component() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 16).unwrap();
        let generated = vector
            .emit_copy_element("positions", "target", "source", "origin")
            .unwrap();
        assert!(generated.contains("positions[target][__array_component]"));
        assert!(generated.contains("source[origin][__array_component]"));
        assert!(generated.contains("__array_component < 3"));

        let transform = PawnArrayLayout::new(IrType::Transform, 16).unwrap();
        assert!(transform
            .emit_copy_element("transforms", "0", "source", "1")
            .unwrap()
            .contains("__array_component < 9"));
    }

    #[test]
    fn emits_bounded_add_unique_and_remove_operations() {
        let layout = PawnArrayLayout::new(IrType::Integer, 16).unwrap();
        let add_unique = layout.emit_add_unique("values", "candidate", "array_index").unwrap();
        assert!(add_unique.contains("values_found"));
        assert!(add_unique.contains("values[array_index] == (candidate)"));
        assert!(add_unique.contains("values_count < 16"));

        let remove = layout.emit_remove_at("values", "remove_index", "shift_index").unwrap();
        assert!(remove.contains("if ((remove_index) >= 0 && (remove_index) < values_count)"));
        assert!(remove.contains("shift_index < values_count - 1"));
        assert!(remove.contains("values[shift_index] = values[shift_index + 1]"));
        assert!(remove.contains("values_count--;"));
    }

    #[test]
    fn rejects_unique_for_composite_types_and_invalid_expressions() {
        let vector = PawnArrayLayout::new(IrType::Vector3, 16).unwrap();
        assert!(vector.emit_add_unique("values", "candidate", "index").is_err());
        assert!(vector.emit_add_value("values", "candidate").is_err());

        let scalar = PawnArrayLayout::new(IrType::Integer, 16).unwrap();
        assert!(scalar.emit_add_value("values", " ").is_err());
        assert!(scalar.emit_remove_at("values", "index", "values").is_err());
    }
}
