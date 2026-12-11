use serde::{Deserialize, Serialize};

/// Позиция внутри исходного документа.
///
/// Координаты:
/// - line — номер строки, начиная с 0;
/// - character — смещение внутри строки в UTF-16 code units,
///   начиная с 0.
///
/// Такая модель совместима с позициями Language Server Protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SourcePosition {
    pub line: u32,
    pub character: u32,
}

impl SourcePosition {
    pub const fn new(line: u32, character: u32) -> Self {
        Self { line, character }
    }

    /// Начальная позиция документа.
    pub const fn zero() -> Self {
        Self {
            line: 0,
            character: 0,
        }
    }
}

/// Диапазон внутри исходного документа.
///
/// Семантика совпадает с LSP:
/// - start включён;
/// - end не включён.
///
/// Поэтому диапазон от (0, 0) до (0, 5) охватывает первые
/// пять UTF-16 code units первой строки.
///
/// Пустые диапазоны разрешены. Они полезны для диагностики
/// ошибок в конкретной позиции курсора.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRange {
    pub start: SourcePosition,
    pub end: SourcePosition,
}

impl SourceRange {
    /// Создаёт диапазон и проверяет порядок его границ.
    pub fn new(start: SourcePosition, end: SourcePosition) -> Result<Self, &'static str> {
        if start > end {
            return Err("Начало диапазона не может находиться после его конца");
        }

        Ok(Self { start, end })
    }

    /// Создаёт пустой диапазон в указанной позиции.
    pub const fn empty(position: SourcePosition) -> Self {
        Self {
            start: position,
            end: position,
        }
    }

    /// Проверяет, является ли диапазон пустым.
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Проверяет, находится ли позиция внутри диапазона.
    ///
    /// Используется полуоткрытый интервал [start, end).
    pub fn contains(&self, position: SourcePosition) -> bool {
        position >= self.start && position < self.end
    }
}

/// Привязка диагностики к исходному документу.
///
/// `uri` может содержать:
/// - file:///... — обычный файл;
/// - URI виртуального документа;
/// - URI документа, предоставленного будущим Workspace.
///
/// Мы не привязываемся к std::path::Path, поскольку URI
/// является более универсальным форматом для LSP.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceLocation {
    pub uri: String,
    pub range: SourceRange,
}

impl SourceLocation {
    pub fn new(uri: impl Into<String>, range: SourceRange) -> Result<Self, &'static str> {
        let uri = uri.into();

        if uri.trim().is_empty() {
            return Err("URI исходного документа не может быть пустым");
        }

        Ok(Self { uri, range })
    }
}

#[cfg(test)]
mod tests {
    use super::{SourceLocation, SourcePosition, SourceRange};

    #[test]
    fn creates_valid_range() {
        let start = SourcePosition::new(0, 2);
        let end = SourcePosition::new(0, 10);

        let range = SourceRange::new(start, end).unwrap();

        assert_eq!(range.start, start);
        assert_eq!(range.end, end);
        assert!(!range.is_empty());
    }

    #[test]
    fn rejects_inverted_range() {
        let start = SourcePosition::new(2, 0);
        let end = SourcePosition::new(1, 10);

        assert!(SourceRange::new(start, end).is_err());
    }

    #[test]
    fn allows_empty_range() {
        let position = SourcePosition::new(5, 12);
        let range = SourceRange::empty(position);

        assert!(range.is_empty());
        assert_eq!(range.start, position);
        assert_eq!(range.end, position);
    }

    #[test]
    fn contains_uses_half_open_interval() {
        let range = SourceRange::new(SourcePosition::new(0, 2), SourcePosition::new(0, 5)).unwrap();

        assert!(range.contains(SourcePosition::new(0, 2)));
        assert!(range.contains(SourcePosition::new(0, 3)));
        assert!(range.contains(SourcePosition::new(0, 4)));

        // Конец диапазона не включается.
        assert!(!range.contains(SourcePosition::new(0, 5)));

        // Позиция перед началом также не включается.
        assert!(!range.contains(SourcePosition::new(0, 1)));
    }

    #[test]
    fn compares_positions_across_lines() {
        let first = SourcePosition::new(0, 100);
        let second = SourcePosition::new(1, 0);

        assert!(first < second);
    }

    #[test]
    fn creates_source_location() {
        let range = SourceRange::new(SourcePosition::new(0, 0), SourcePosition::new(0, 5)).unwrap();

        let location = SourceLocation::new("file:///project/main.pwn", range).unwrap();

        assert_eq!(location.uri, "file:///project/main.pwn");
        assert_eq!(location.range, range);
    }

    #[test]
    fn rejects_empty_source_uri() {
        let range = SourceRange::empty(SourcePosition::zero());

        assert!(SourceLocation::new("", range).is_err());
        assert!(SourceLocation::new("   ", range).is_err());
    }

    #[test]
    fn serializes_and_deserializes_source_range() {
        let range =
            SourceRange::new(SourcePosition::new(3, 5), SourcePosition::new(3, 12)).unwrap();

        let serialized = serde_json::to_string(&range).unwrap();

        let deserialized: SourceRange = serde_json::from_str(&serialized).unwrap();

        assert_eq!(range, deserialized);
    }

    #[test]
    fn serializes_and_deserializes_source_location() {
        let range = SourceRange::new(SourcePosition::new(1, 2), SourcePosition::new(4, 8)).unwrap();

        let location = SourceLocation::new("file:///gamemodes/main.pwn", range).unwrap();

        let serialized = serde_json::to_string(&location).unwrap();

        let deserialized: SourceLocation = serde_json::from_str(&serialized).unwrap();

        assert_eq!(location, deserialized);
    }
}
