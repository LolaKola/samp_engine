use super::backend_diagnostic;
use super::types::{validate_pawn_identifier, PawnType, PAWN_STRING_CAPACITY};
use super::super::ir::IrType;
use crate::diagnostics::Diagnostic;

/// Максимальная физическая ёмкость bounded Blueprint Map.
pub const PAWN_MAP_MAX_CAPACITY: usize = 4096;

/// Поддерживаемые типы ключа статического Pawn Map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawnMapKeyType {
    Boolean,
    Integer,
    Float,
    String,
}

impl PawnMapKeyType {
    /// Возвращает тип ключа по Visual IR.
    pub fn from_ir(data_type: IrType) -> Result<Self, Diagnostic> {
        match data_type {
            IrType::Boolean => Ok(Self::Boolean),
            IrType::Integer => Ok(Self::Integer),
            IrType::Float => Ok(Self::Float),
            IrType::String => Ok(Self::String),
            _ => Err(backend_diagnostic(
                "VISUAL_BACKEND_MAP_UNSUPPORTED_KEY_TYPE",
                format!("Тип {:?} не поддерживается как Map Key", data_type),
            )),
        }
    }

    fn pawn_type(self) -> PawnType {
        match self {
            Self::Boolean => PawnType::Boolean,
            Self::Integer => PawnType::Cell,
            Self::Float => PawnType::Float,
            Self::String => PawnType::String,
        }
    }
}

/// Физический layout ограниченного Map в Pawn.
///
/// Map хранится в двух независимых статических массивах Key/Value и отдельном
/// runtime count. Индексы от 0 до count - 1 образуют логическую часть Map.
/// Операции не должны обращаться к storage без проверки этого диапазона.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PawnMapLayout {
    key_type: PawnMapKeyType,
    value_type: PawnType,
    capacity: usize,
}

impl PawnMapLayout {
    /// Создаёт layout и заранее отклоняет неподдерживаемые типы/ёмкости.
    pub fn new(
        key_type: PawnMapKeyType,
        value_type: IrType,
        capacity: usize,
    ) -> Result<Self, Diagnostic> {
        if capacity == 0 || capacity > PAWN_MAP_MAX_CAPACITY {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_MAP_INVALID_CAPACITY",
                format!("Map Capacity должна находиться в диапазоне 1..={}", PAWN_MAP_MAX_CAPACITY),
            ));
        }

        let value_type = PawnType::from_ir(value_type).ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_MAP_UNSUPPORTED_VALUE_TYPE",
                "Map Value не может иметь тип Execution",
            )
        })?;

        if !matches!(value_type, PawnType::Cell | PawnType::Boolean | PawnType::Float | PawnType::String) {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_MAP_UNSUPPORTED_VALUE_TYPE",
                "Map Value пока поддерживает только Boolean, Integer, Float и String",
            ));
        }

        Ok(Self { key_type, value_type, capacity })
    }

    /// Генерирует Key/Value storage и счётчик Map.
    pub fn emit_declaration(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        let key_name = format!("{}_keys", name);
        let value_name = format!("{}_values", name);
        let count_name = format!("{}_count", name);
        validate_pawn_identifier(&key_name)?;
        validate_pawn_identifier(&value_name)?;
        validate_pawn_identifier(&count_name)?;

        let key_declaration = Self::emit_array_declaration(
            self.key_type.pawn_type(),
            &key_name,
            self.capacity,
        );
        let value_declaration = Self::emit_array_declaration(
            self.value_type,
            &value_name,
            self.capacity,
        );

        Ok(format!(
            "{}\n{}\nnew {} = 0;",
            key_declaration, value_declaration, count_name
        ))
    }

    /// Генерирует безопасную проверку индекса по логической длине Map.
    pub fn emit_valid_index_guard(self, name: &str, index: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        validate_pawn_identifier(index)?;
        Ok(format!(
            "(({}) >= 0 && ({}) < {}_count && {}_count <= {})",
            index, index, name, name, self.capacity
        ))
    }

    /// Генерирует проверку наличия свободной физической ячейки.
    pub fn emit_has_capacity_guard(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("({}_count >= 0 && {}_count < {})", name, name, self.capacity))
    }

    /// Генерирует сравнение ключей с учётом Pawn representation.
    ///
    /// String сравнивается strcmp в case-sensitive режиме; остальные ключи
    /// сравниваются как Pawn cells (включая Float cell representation).
    pub fn emit_key_equals(self, left: &str, right: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(left)?;
        validate_pawn_identifier(right)?;
        Ok(match self.key_type {
            PawnMapKeyType::String => format!("(strcmp({}, {}, false) == 0)", left, right),
            PawnMapKeyType::Boolean | PawnMapKeyType::Integer | PawnMapKeyType::Float => {
                format!("({} == {})", left, right)
            }
        })
    }

    /// Возвращает выражение логической длины Map.
    pub fn emit_length_expression(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("{}_count", name))
    }

    /// Генерирует поиск ключа; scratch-переменные принадлежат вызывающему Node.
    pub fn emit_find_index_statement(
        self, name: &str, key: &str, index: &str, found: &str, scan: &str,
    ) -> Result<String, Diagnostic> {
        for identifier in [name, key, index, found, scan] {
            validate_pawn_identifier(identifier)?;
        }
        let comparison = match self.key_type {
            PawnMapKeyType::String => format!("(strcmp({}_keys[{}], {}, false) == 0)", name, scan, key),
            _ => format!("({}_keys[{}] == {})", name, scan, key),
        };
        Ok(format!(
            "{index} = -1;\n{found} = false;\nfor ({scan} = 0; {scan} < {name}_count && {name}_count <= {capacity}; {scan}++) {{\n    if ({comparison}) {{\n        {index} = {scan};\n        {found} = true;\n        break;\n    }}\n}}",
            capacity = self.capacity
        ))
    }

    /// Генерирует Upsert с bounded capacity и безопасным копированием строк.
    pub fn emit_upsert_statement(
        self, name: &str, key: &str, value: &str, index: &str, found: &str, scan: &str,
    ) -> Result<String, Diagnostic> {
        for identifier in [name, key, value, index, found, scan] {
            validate_pawn_identifier(identifier)?;
        }
        let comparison = match self.key_type {
            PawnMapKeyType::String => format!("(strcmp({name}_keys[{scan}], {key}, false) == 0)"),
            _ => format!("({name}_keys[{scan}] == {key})"),
        };
        let key_write = match self.key_type {
            PawnMapKeyType::String => format!("format({name}_keys[{index}], sizeof {name}_keys[], \"%s\", {key});"),
            _ => format!("{name}_keys[{index}] = {key};"),
        };
        let value_write = match self.value_type {
            PawnType::String => format!("format({name}_values[{index}], sizeof {name}_values[], \"%s\", {value});"),
            PawnType::Cell | PawnType::Boolean | PawnType::Float => format!("{name}_values[{index}] = {value};"),
            _ => return Err(backend_diagnostic("VISUAL_BACKEND_MAP_UNSUPPORTED_VALUE_TYPE", "Map Upsert не поддерживает составные значения")),
        };
        Ok(format!(
            "{index} = -1;\n{found} = false;\nfor ({scan} = 0; {scan} < {name}_count && {name}_count <= {capacity}; {scan}++) {{\n    if ({comparison}) {{\n        {index} = {scan};\n        {found} = true;\n        break;\n    }}\n}}\nif ({found}) {{\n    {value_write}\n}} else if ({name}_count >= 0 && {name}_count < {capacity}) {{\n    {index} = {name}_count;\n    {key_write}\n    {value_write}\n    {name}_count++;\n}}",
            capacity = self.capacity
        ))
    }

    /// Генерирует O(1) удаление с заменой удалённой пары последней парой.
    /// Порядок элементов после Remove не гарантируется.
    pub fn emit_remove_at_statement(
        self, name: &str, index: &str, last: &str,
    ) -> Result<String, Diagnostic> {
        for identifier in [name, index, last] {
            validate_pawn_identifier(identifier)?;
        }
        let key_copy = match self.key_type {
            PawnMapKeyType::String => format!("format({name}_keys[{index}], sizeof {name}_keys[], \"%s\", {name}_keys[{last}]);"),
            _ => format!("{name}_keys[{index}] = {name}_keys[{last}];"),
        };
        let value_copy = match self.value_type {
            PawnType::String => format!("format({name}_values[{index}], sizeof {name}_values[], \"%s\", {name}_values[{last}]);"),
            PawnType::Cell | PawnType::Boolean | PawnType::Float => format!("{name}_values[{index}] = {name}_values[{last}];"),
            _ => return Err(backend_diagnostic("VISUAL_BACKEND_MAP_UNSUPPORTED_VALUE_TYPE", "Map Remove не поддерживает составные значения")),
        };
        Ok(format!(
            "if ({index} >= 0 && {index} < {name}_count && {name}_count <= {capacity}) {{\n    {last} = {name}_count - 1;\n    if ({index} != {last}) {{\n        {key_copy}\n        {value_copy}\n    }}\n    {name}_count--;\n}}",
            capacity = self.capacity
        ))
    }

    /// Очищает Map за O(1), сбрасывая логическую длину.
    pub fn emit_clear_statement(self, name: &str) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;
        Ok(format!("{name}_count = 0;"))
    }

    /// Генерирует объявление Pawn массива с правильным tag/строковой размерностью.
    fn emit_array_declaration(element_type: PawnType, name: &str, capacity: usize) -> String {
        match element_type {
            PawnType::Cell => format!("new {}[{}];", name, capacity),
            PawnType::Boolean => format!("new bool:{}[{}];", name, capacity),
            PawnType::Float => format!("new Float:{}[{}];", name, capacity),
            PawnType::String => format!("new {}[{}][{}];", name, capacity, PAWN_STRING_CAPACITY),
            PawnType::Vector3 | PawnType::Vector2 | PawnType::Rotator | PawnType::Transform => {
                // Составные значения отклоняются в new(), эта ветка недостижима.
                format!("new {}[{}];", name, capacity)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PawnMapKeyType, PawnMapLayout, PAWN_MAP_MAX_CAPACITY};
    use crate::visual::compiler::ir::IrType;

    #[test]
    fn emits_integer_to_string_map_storage() {
        let layout = PawnMapLayout::new(PawnMapKeyType::Integer, IrType::String, 32)
            .expect("поддерживаемый Map должен получить layout");
        let source = layout.emit_declaration("player_names")
            .expect("Pawn storage должен генерироваться");

        assert!(source.contains("new player_names_keys[32];"));
        assert!(source.contains("new player_names_values[32][144];"));
        assert!(source.contains("new player_names_count = 0;"));
    }

    #[test]
    fn emits_typed_boolean_and_float_storage() {
        let boolean = PawnMapLayout::new(PawnMapKeyType::Boolean, IrType::Boolean, 8)
            .expect("Boolean Map должен поддерживаться")
            .emit_declaration("flags")
            .expect("Boolean storage должен генерироваться");
        assert!(boolean.contains("new bool:flags_keys[8];"));
        assert!(boolean.contains("new bool:flags_values[8];"));

        let float = PawnMapLayout::new(PawnMapKeyType::Float, IrType::Float, 8)
            .expect("Float Map должен поддерживаться")
            .emit_declaration("scores")
            .expect("Float storage должен генерироваться");
        assert!(float.contains("new Float:scores_keys[8];"));
        assert!(float.contains("new Float:scores_values[8];"));
    }

    #[test]
    fn emits_string_key_comparison_with_strcmp() {
        let layout = PawnMapLayout::new(PawnMapKeyType::String, IrType::Integer, 16)
            .expect("String key должен поддерживаться");
        assert_eq!(
            layout.emit_key_equals("map_keys", "search_key").expect("валидные identifiers"),
            "(strcmp(map_keys, search_key, false) == 0)"
        );
    }

    #[test]
    fn emits_numeric_key_comparison() {
        let layout = PawnMapLayout::new(PawnMapKeyType::Float, IrType::Integer, 16)
            .expect("Float key должен поддерживаться");
        assert_eq!(
            layout.emit_key_equals("stored_key", "query_key").expect("валидные identifiers"),
            "(stored_key == query_key)"
        );
    }

    #[test]
    fn emits_runtime_bounds_guards() {
        let layout = PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Integer, 4)
            .expect("Map layout должен создаваться");
        assert_eq!(
            layout.emit_valid_index_guard("items", "index").expect("валидные identifiers"),
            "((index) >= 0 && (index) < items_count && items_count <= 4)"
        );
        assert_eq!(
            layout.emit_has_capacity_guard("items").expect("валидный identifier"),
            "(items_count >= 0 && items_count < 4)"
        );
        assert_eq!(
            layout.emit_length_expression("items").expect("валидный identifier"),
            "items_count"
        );
    }

    #[test]
    fn emits_bounded_map_find_upsert_remove_and_clear() {
        let layout = PawnMapLayout::new(PawnMapKeyType::String, IrType::String, 12)
            .expect("String Map должен поддерживаться");
        let find = layout.emit_find_index_statement("labels", "query", "index", "found", "scan")
            .expect("Find должен генерироваться");
        assert!(find.contains("strcmp(labels_keys[scan], query, false) == 0"));
        let upsert = layout.emit_upsert_statement("labels", "query", "text", "index", "found", "scan")
            .expect("Upsert должен генерироваться");
        assert!(upsert.contains("format(labels_keys[index], sizeof labels_keys[], \"%s\", query);"));
        assert!(upsert.contains("format(labels_values[index], sizeof labels_values[], \"%s\", text);"));
        assert!(upsert.contains("labels_count < 12"));
        let remove = layout.emit_remove_at_statement("labels", "index", "last")
            .expect("Remove должен генерироваться");
        assert!(remove.contains("labels_count--"));
        assert_eq!(layout.emit_clear_statement("labels").expect("Clear"), "labels_count = 0;");
    }

    #[test]
    fn map_operations_reject_invalid_identifiers() {
        let layout = PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Integer, 8)
            .expect("Map layout должен создаваться");
        assert!(layout.emit_find_index_statement("items", "bad-key", "index", "found", "scan").is_err());
        assert!(layout.emit_upsert_statement("items", "key", "value", "index", "found", "bad-scan").is_err());
        assert!(layout.emit_remove_at_statement("items", "index", "bad-last").is_err());
    }

    #[test]
    fn rejects_zero_and_oversized_capacity() {
        assert!(PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Integer, 0).is_err());
        assert!(PawnMapLayout::new(
            PawnMapKeyType::Integer,
            IrType::Integer,
            PAWN_MAP_MAX_CAPACITY + 1
        ).is_err());
    }

    #[test]
    fn rejects_composite_map_value_types() {
        assert!(PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Vector3, 8).is_err());
        assert!(PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Transform, 8).is_err());
    }

    #[test]
    fn rejects_invalid_pawn_storage_names() {
        let layout = PawnMapLayout::new(PawnMapKeyType::Integer, IrType::Integer, 8)
            .expect("Map layout должен создаваться");
        assert!(layout.emit_declaration("bad-name").is_err());
        assert!(layout.emit_length_expression("bad-name").is_err());
    }
}
