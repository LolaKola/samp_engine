//! Области видимости Pawn.

use std::collections::HashMap;

use crate::diagnostics::SourceRange;

use super::symbol::SymbolId;

/// Идентификатор области видимости.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeId(pub u32);

impl ScopeId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Тип области видимости.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeKind {
    Global,
    Function,
    Block,
    For,
    Switch,
}

/// Область видимости.
///
/// Каждый Scope знает родителя, дочерние области
/// и объявленные непосредственно в нём символы.
#[derive(Debug, Clone)]
pub struct Scope {
    pub id: ScopeId,
    pub parent: Option<ScopeId>,
    pub kind: ScopeKind,
    pub range: SourceRange,

    pub children: Vec<ScopeId>,

    /// Имя символа -> ID символа.
    ///
    /// Храним только непосредственные объявления этого Scope.
    pub symbols: HashMap<String, SymbolId>,
}

impl Scope {
    pub fn new(id: ScopeId, parent: Option<ScopeId>, kind: ScopeKind, range: SourceRange) -> Self {
        Self {
            id,
            parent,
            kind,
            range,
            children: Vec::new(),
            symbols: HashMap::new(),
        }
    }

    pub fn contains_local(&self, name: &str) -> bool {
        self.symbols.contains_key(name)
    }

    pub fn get_local(&self, name: &str) -> Option<SymbolId> {
        self.symbols.get(name).copied()
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    pub fn child_count(&self) -> usize {
        self.children.len()
    }
}
