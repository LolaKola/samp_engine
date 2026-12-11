//! Модель символов Pawn Language Engine.

use crate::diagnostics::SourceRange;

/// Стабильный идентификатор символа внутри одного SymbolTable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(pub u32);

impl SymbolId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Категория символа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Variable,
    Constant,
    Function,
    Native,
    Forward,
    Parameter,
    Enum,
    EnumMember,
    Label,
}

/// Модификаторы, имеющие значение для Semantic Analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SymbolModifiers {
    pub is_public: bool,
    pub is_static: bool,
    pub is_stock: bool,
    pub is_const: bool,
    pub is_reference: bool,
    pub is_variadic: bool,
}

/// Описание символа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub id: SymbolId,
    pub name: String,
    pub kind: SymbolKind,

    /// Pawn tag, например Float или Player.
    pub tag: Option<String>,

    /// Модификаторы объявления.
    pub modifiers: SymbolModifiers,

    /// Количество измерений массива.
    ///
    /// Значение 0 означает обычную переменную.
    /// Значение 1 — одномерный массив.
    pub dimensions: usize,

    /// Scope, в котором объявлен символ.
    pub scope_id: super::scope::ScopeId,

    /// Все места объявления символа.
    ///
    /// Например, forward и последующее определение функции.
    pub declarations: Vec<SourceRange>,

    /// Место определения, если оно существует.
    pub definition: Option<SourceRange>,
}

impl Symbol {
    pub fn new(
        id: SymbolId,
        name: impl Into<String>,
        kind: SymbolKind,
        scope_id: super::scope::ScopeId,
        range: SourceRange,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            tag: None,
            modifiers: SymbolModifiers::default(),
            dimensions: 0,
            scope_id,
            declarations: vec![range],
            definition: None,
        }
    }

    /// Возвращает первое место объявления.
    pub fn declaration_range(&self) -> Option<SourceRange> {
        self.declarations.first().copied()
    }

    /// Проверяет, является ли символ массивом.
    pub fn is_array(&self) -> bool {
        self.dimensions > 0
    }

    /// Проверяет, может ли новое объявление объединяться
    /// с уже существующим символом функции.
    pub fn accepts_function_declaration(&self, incoming: SymbolKind) -> bool {
        matches!(
            (self.kind, incoming),
            (SymbolKind::Forward, SymbolKind::Function)
                | (SymbolKind::Function, SymbolKind::Forward)
        )
    }

    /// Добавляет ещё одно объявление символа.
    pub fn add_declaration(&mut self, range: SourceRange) {
        if !self.declarations.contains(&range) {
            self.declarations.push(range);
        }
    }
}

/// Ссылка на символ в исходном коде.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolReference {
    pub name: String,
    pub range: SourceRange,
    pub scope_id: super::scope::ScopeId,

    /// None означает, что символ пока не найден.
    ///
    /// Это не обязательно ошибка: символ может быть native
    /// из include-файла, который ещё не проиндексирован.
    pub resolved: Option<SymbolId>,
}

impl SymbolReference {
    pub fn new(
        name: impl Into<String>,
        range: SourceRange,
        scope_id: super::scope::ScopeId,
    ) -> Self {
        Self {
            name: name.into(),
            range,
            scope_id,
            resolved: None,
        }
    }

    pub fn is_resolved(&self) -> bool {
        self.resolved.is_some()
    }
}
