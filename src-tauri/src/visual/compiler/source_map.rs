use std::collections::BTreeMap;

use super::ir::OperationId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceOrigin {
    pub graph_id: String,
    pub node_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    entries: BTreeMap<OperationId, SourceOrigin>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, operation_id: OperationId, origin: SourceOrigin) {
        self.entries.insert(operation_id, origin);
    }

    pub fn get(&self, operation_id: &OperationId) -> Option<&SourceOrigin> {
        self.entries.get(operation_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&OperationId, &SourceOrigin)> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Оставляет только записи операций, которые пережили оптимизацию IR.
    ///
    /// SourceMap исходного Lowering не мутируется: pipeline применяет этот
    /// метод только к отдельной копии карты для оптимизированного IR.
    pub fn retain_operations(&mut self, operation_ids: &[OperationId]) {
        self.entries
            .retain(|operation_id, _| operation_ids.contains(operation_id));
    }
}
