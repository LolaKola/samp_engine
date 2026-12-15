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

    /// Копирует SourceOrigin исходной функции на клонированную Operation.
    ///
    /// Возвращает false, если у исходной операции нет SourceMap mapping:
    /// отсутствие ownership не маскируется выдуманным source location.
    pub fn insert_cloned_operation(
        &mut self,
        cloned_operation_id: OperationId,
        source_operation_id: &OperationId,
    ) -> bool {
        let Some(origin) = self.entries.get(source_operation_id).cloned() else {
            return false;
        };
        self.entries.insert(cloned_operation_id, origin);
        true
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


#[cfg(test)]
mod tests {
    use super::{SourceMap, SourceOrigin};
    use crate::visual::compiler::ir::OperationId;

    #[test]
    fn cloned_operation_inherits_exact_source_origin() {
        let source_id = OperationId {
            graph_id: "function:calculate".into(),
            node_id: "add_node".into(),
            ordinal: 0,
        };
        let cloned_id = OperationId {
            graph_id: "eventGraph".into(),
            node_id: "__se_inline_add_node_op_1".into(),
            ordinal: 0,
        };
        let origin = SourceOrigin {
            graph_id: "function:calculate".into(),
            node_id: "add_node".into(),
        };
        let mut source_map = SourceMap::new();
        source_map.insert(source_id.clone(), origin.clone());

        assert!(source_map.insert_cloned_operation(cloned_id.clone(), &source_id));
        assert_eq!(source_map.get(&cloned_id), Some(&origin));
        assert_eq!(source_map.get(&source_id), Some(&origin));
        assert_eq!(source_map.len(), 2);
    }

    #[test]
    fn cloned_operation_without_source_origin_is_not_fabricated() {
        let source_id = OperationId {
            graph_id: "function:calculate".into(),
            node_id: "missing_source".into(),
            ordinal: 0,
        };
        let cloned_id = OperationId {
            graph_id: "eventGraph".into(),
            node_id: "__se_inline_missing_op_0".into(),
            ordinal: 0,
        };
        let mut source_map = SourceMap::new();

        assert!(!source_map.insert_cloned_operation(cloned_id.clone(), &source_id));
        assert!(source_map.get(&cloned_id).is_none());
        assert!(source_map.is_empty());
    }
}
