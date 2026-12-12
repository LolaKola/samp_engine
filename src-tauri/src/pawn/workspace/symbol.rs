//! Workspace Symbol.
//!
//! Представляет символ независимо от конкретной SymbolTable.

use crate::diagnostics::SourceRange;

use super::document::normalize_uri;

use crate::pawn::include_index::IndexedPawnParameter;
use crate::pawn::symbols::{SymbolKind, SymbolModifiers};

/// Стабильный идентификатор символа внутри Workspace Index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorkspaceSymbolId(pub u64);

/// Категория символа Workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceSymbolKind {
    /// Обычный Pawn-символ.
    Pawn(SymbolKind),

    /// Директива #define.
    Macro,
}

/// Символ, зарегистрированный в Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSymbol {
    pub id: WorkspaceSymbolId,

    /// Имя символа.
    pub name: String,

    /// Категория символа.
    pub kind: WorkspaceSymbolKind,

    /// URI документа, в котором находится символ.
    pub uri: String,

    /// Полный диапазон объявления.
    pub range: SourceRange,

    /// Точный диапазон имени символа, если он известен.
    pub selection_range: SourceRange,

    /// Pawn tag.
    pub tag: Option<String>,

    /// Размерность массива.
    pub dimensions: usize,

    /// Модификаторы.
    pub modifiers: SymbolModifiers,

    /// Параметры функции или native.
    pub parameters: Vec<IndexedPawnParameter>,

    /// Дополнительная информация.
    pub detail: Option<String>,

    /// Имеет ли символ определение.
    pub is_definition: bool,

    /// Получен ли символ из внешнего include-файла.
    pub is_external: bool,
}

impl WorkspaceSymbol {
    pub(crate) fn new(
        name: impl Into<String>,
        kind: WorkspaceSymbolKind,
        uri: impl Into<String>,
        range: SourceRange,
        selection_range: SourceRange,
        tag: Option<String>,
        dimensions: usize,
        modifiers: SymbolModifiers,
        parameters: Vec<IndexedPawnParameter>,
        detail: Option<String>,
        is_definition: bool,
        is_external: bool,
    ) -> Self {
        Self {
            id: WorkspaceSymbolId(0),
            name: name.into(),
            kind,
            uri: normalize_uri(&uri.into()),
            range,
            selection_range,
            tag,
            dimensions,
            modifiers,
            parameters,
            detail,
            is_definition,
            is_external,
        }
    }

    pub fn location(&self) -> WorkspaceSymbolLocation {
        WorkspaceSymbolLocation {
            name: self.name.clone(),
            uri: self.uri.clone(),
            range: self.selection_range,
        }
    }

    pub fn is_macro(&self) -> bool {
        self.kind == WorkspaceSymbolKind::Macro
    }
}

/// Адрес символа в Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSymbolLocation {
    pub name: String,
    pub uri: String,
    pub range: SourceRange,
}
