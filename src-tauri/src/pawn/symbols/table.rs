//! Хранилище символов Pawn.

use super::{
    scope::{Scope, ScopeId},
    symbol::{Symbol, SymbolId, SymbolReference},
};

/// Полная таблица символов одного документа.
#[derive(Debug, Clone)]
pub struct SymbolTable {
    pub(crate) symbols: Vec<Symbol>,
    pub(crate) scopes: Vec<Scope>,
    pub(crate) references: Vec<SymbolReference>,

    pub(crate) root_scope: ScopeId,
}

impl SymbolTable {
    pub(crate) fn new(root: Scope) -> Self {
        let root_scope = root.id;

        Self {
            symbols: Vec::new(),
            scopes: vec![root],
            references: Vec::new(),
            root_scope,
        }
    }

    pub fn root_scope(&self) -> ScopeId {
        self.root_scope
    }

    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    pub fn references(&self) -> &[SymbolReference] {
        &self.references
    }

    pub fn symbol(&self, id: SymbolId) -> Option<&Symbol> {
        self.symbols.get(id.index())
    }

    pub fn scope(&self, id: ScopeId) -> Option<&Scope> {
        self.scopes.get(id.index())
    }

    /// Возвращает символ, объявленный непосредственно в Scope.
    pub fn lookup_local(&self, scope_id: ScopeId, name: &str) -> Option<&Symbol> {
        let scope = self.scope(scope_id)?;
        let symbol_id = scope.get_local(name)?;

        self.symbol(symbol_id)
    }

    /// Ищет символ в текущем Scope и его родителях.
    ///
    /// Локальное объявление перекрывает глобальное.
    pub fn lookup(&self, mut scope_id: ScopeId, name: &str) -> Option<&Symbol> {
        loop {
            let scope = self.scope(scope_id)?;

            if let Some(symbol_id) = scope.get_local(name) {
                return self.symbol(symbol_id);
            }

            match scope.parent {
                Some(parent) => scope_id = parent,
                None => return None,
            }
        }
    }

    /// Ищет символ только в глобальной области.
    pub fn lookup_global(&self, name: &str) -> Option<&Symbol> {
        self.lookup_local(self.root_scope, name)
    }

    /// Возвращает все символы указанной категории.
    pub fn symbols_by_kind(
        &self,
        kind: super::symbol::SymbolKind,
    ) -> impl Iterator<Item = &Symbol> {
        self.symbols
            .iter()
            .filter(move |symbol| symbol.kind == kind)
    }

    /// Возвращает все ссылки на указанный символ.
    pub fn references_to(&self, symbol_id: SymbolId) -> impl Iterator<Item = &SymbolReference> {
        self.references
            .iter()
            .filter(move |reference| reference.resolved == Some(symbol_id))
    }

    /// Возвращает неразрешённые ссылки.
    pub fn unresolved_references(&self) -> impl Iterator<Item = &SymbolReference> {
        self.references
            .iter()
            .filter(|reference| reference.resolved.is_none())
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    pub fn scope_count(&self) -> usize {
        self.scopes.len()
    }

    pub fn reference_count(&self) -> usize {
        self.references.len()
    }

    pub fn global_symbol_count(&self) -> usize {
        self.scope(self.root_scope)
            .map(Scope::symbol_count)
            .unwrap_or(0)
    }
}
