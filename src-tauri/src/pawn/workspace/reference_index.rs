//! Workspace Reference Index.
//!
//! Индекс ссылок между Pawn-документами.

use std::collections::HashMap;

use crate::diagnostics::SourceRange;

use super::document::normalize_uri;

/// Ссылка на символ в Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceReference {
    /// Имя целевого символа.
    pub name: String,

    /// Документ, содержащий ссылку.
    pub source_uri: String,

    /// Место использования.
    pub range: SourceRange,

    /// Документ с целевым объявлением.
    pub target_uri: String,

    /// Точное место целевого объявления.
    pub target_range: SourceRange,
}

impl WorkspaceReference {
    pub fn new(
        name: impl Into<String>,
        source_uri: impl Into<String>,
        range: SourceRange,
        target_uri: impl Into<String>,
        target_range: SourceRange,
    ) -> Self {
        Self {
            name: name.into(),
            source_uri: normalize_uri(&source_uri.into()),
            range,
            target_uri: normalize_uri(&target_uri.into()),
            target_range,
        }
    }
}

/// Результат Find References.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceReferenceLocation {
    pub uri: String,
    pub range: SourceRange,
    pub is_declaration: bool,
    pub is_external: bool,
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceReferenceIndex {
    /// Ссылки, сгруппированные по исходному документу.
    by_source: HashMap<String, Vec<WorkspaceReference>>,

    /// Ссылки, сгруппированные по URI целевого документа.
    by_target: HashMap<String, Vec<WorkspaceReference>>,
}

impl WorkspaceReferenceIndex {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reference_count(&self) -> usize {
        self.by_source.values().map(Vec::len).sum()
    }

    /// Возвращает ссылку под курсором.
    pub fn reference_at(
        &self,
        source_uri: &str,
        position: crate::diagnostics::SourcePosition,
    ) -> Option<&WorkspaceReference> {
        let source_uri = normalize_uri(source_uri);

        self.by_source
            .get(&source_uri)?
            .iter()
            .find(|reference| reference.range.contains(position))
    }

    /// Возвращает все ссылки на точное объявление.
    pub fn references_to(
        &self,
        target_uri: &str,
        target_range: SourceRange,
    ) -> Vec<&WorkspaceReference> {
        let target_uri = normalize_uri(target_uri);

        let Some(references) = self.by_target.get(&target_uri) else {
            return Vec::new();
        };

        let mut result: Vec<_> = references
            .iter()
            .filter(|reference| reference.target_range == target_range)
            .collect();

        result.sort_by(|left, right| {
            left.source_uri
                .cmp(&right.source_uri)
                .then_with(|| left.range.start.cmp(&right.range.start))
        });

        result
    }

    /// Возвращает все ссылки из документа.
    pub fn references_in_document(&self, source_uri: &str) -> Vec<&WorkspaceReference> {
        let source_uri = normalize_uri(source_uri);

        let Some(references) = self.by_source.get(&source_uri) else {
            return Vec::new();
        };

        references.iter().collect()
    }

    /// Полностью заменяет ссылки одного исходного документа.
    pub(super) fn replace_source_document(
        &mut self,
        source_uri: &str,
        mut references: Vec<WorkspaceReference>,
    ) {
        let source_uri = normalize_uri(source_uri);

        self.remove_source_document(&source_uri);

        references.sort_by(|left, right| {
            left.range
                .start
                .cmp(&right.range.start)
                .then_with(|| left.name.cmp(&right.name))
        });

        references.dedup_by(|left, right| {
            left.source_uri == right.source_uri
                && left.range == right.range
                && left.target_uri == right.target_uri
                && left.target_range == right.target_range
        });

        for reference in &mut references {
            reference.source_uri = source_uri.clone();

            self.by_target
                .entry(reference.target_uri.clone())
                .or_default()
                .push(reference.clone());
        }

        self.by_source.insert(source_uri, references);
    }

    /// Удаляет все исходящие ссылки документа.
    pub fn remove_source_document(&mut self, source_uri: &str) -> usize {
        let source_uri = normalize_uri(source_uri);

        let Some(references) = self.by_source.remove(&source_uri) else {
            return 0;
        };

        let removed = references.len();

        for reference in references {
            self.remove_from_target_index(&reference);
        }

        removed
    }

    /// Удаляет ссылки документа как источника и как цели.
    pub fn remove_document(&mut self, uri: &str) -> usize {
        let uri = normalize_uri(uri);

        let mut removed = self.remove_source_document(&uri);

        if let Some(incoming) = self.by_target.remove(&uri) {
            removed += incoming.len();

            for reference in incoming {
                self.remove_from_source_index(&reference);
            }
        }

        removed
    }

    fn remove_from_target_index(&mut self, reference: &WorkspaceReference) {
        let target_uri = reference.target_uri.clone();

        let mut remove_key = false;

        if let Some(entries) = self.by_target.get_mut(&target_uri) {
            entries.retain(|entry| !same_reference(entry, reference));
            remove_key = entries.is_empty();
        }

        if remove_key {
            self.by_target.remove(&target_uri);
        }
    }

    fn remove_from_source_index(&mut self, reference: &WorkspaceReference) {
        let source_uri = reference.source_uri.clone();

        let mut remove_key = false;

        if let Some(entries) = self.by_source.get_mut(&source_uri) {
            entries.retain(|entry| !same_reference(entry, reference));
            remove_key = entries.is_empty();
        }

        if remove_key {
            self.by_source.remove(&source_uri);
        }
    }
}

fn same_reference(left: &WorkspaceReference, right: &WorkspaceReference) -> bool {
    left.source_uri == right.source_uri
        && left.range == right.range
        && left.target_uri == right.target_uri
        && left.target_range == right.target_range
}
