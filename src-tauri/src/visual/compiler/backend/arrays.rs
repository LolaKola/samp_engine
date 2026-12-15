use super::super::ir::IrType;
use super::types::{validate_pawn_identifier, PawnType, PAWN_STRING_CAPACITY};
use super::backend_diagnostic;
use crate::diagnostics::Diagnostic;

/// Защитный предел статического массива в генерируемом Pawn.
pub const PAWN_ARRAY_MAX_CAPACITY: usize = 4096;

/// Описывает ABI статического Pawn-массива.
///
/// Pawn не предоставляет универсальные динамические массивы. Поэтому
/// каждый Blueprint Array получает фиксированную Capacity, проверяемую
/// до генерации исходного кода.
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

        Ok(Self { element_type, capacity })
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

    /// Генерирует проверку индекса без обращения к элементу массива.
    pub fn emit_index_guard(self, index_expression: &str) -> Result<String, Diagnostic> {
        if index_expression.trim().is_empty() {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_INDEX",
                "Выражение индекса массива не может быть пустым",
            ));
        }

        Ok(format!(
            "(({}) >= 0 && ({}) < {})",
            index_expression, index_expression, self.capacity
        ))
    }

    /// Генерирует выражение адреса элемента массива.
    ///
    /// Составные элементы возвращаются как базовый Pawn array element;
    /// операции копирования их компонентов выполняются отдельным lowering.
    pub fn emit_element_access(
        self,
        name: &str,
        index_expression: &str,
    ) -> Result<String, Diagnostic> {
        validate_pawn_identifier(name)?;

        if index_expression.trim().is_empty() {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_ARRAY_INDEX",
                "Выражение индекса массива не может быть пустым",
            ));
        }

        Ok(format!("{}[{}]", name, index_expression))
    }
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
    fn emits_bounds_guard_and_element_access() {
        let layout = PawnArrayLayout::new(IrType::Float, 64).unwrap();
        assert_eq!(
            layout.emit_index_guard("index").unwrap(),
            "((index) >= 0 && (index) < 64)"
        );
        assert_eq!(
            layout.emit_element_access("values", "index").unwrap(),
            "values[index]"
        );
        assert!(layout.emit_element_access("bad-name", "index").is_err());
        assert!(layout.emit_index_guard(" ").is_err());
    }
}
