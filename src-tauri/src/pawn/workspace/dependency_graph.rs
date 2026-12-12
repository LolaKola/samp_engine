//! Workspace Dependency Graph.
//!
//! Отслеживает зависимости между Pawn-документами.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::pawn::include_index::{IncludeDependency, IncludeResolutionStatus};

use super::document::{normalize_uri, path_to_uri};

#[derive(Debug, Clone, Default)]
pub struct WorkspaceDependencyGraph {
    /// Снимки зависимостей, принадлежащие конкретному анализируемому документу.
    ///
    /// Ключ — URI документа, для которого запускался анализ.
    snapshots: HashMap<String, Vec<(String, String)>>,

    /// source -> dependencies.
    outgoing: HashMap<String, HashSet<String>>,

    /// dependency -> dependents.
    incoming: HashMap<String, HashSet<String>>,
}

impl WorkspaceDependencyGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Заменяет снимок зависимостей документа.
    ///
    /// Сохраняются только успешно разрешённые include-зависимости.
    pub fn set_snapshot(&mut self, owner_uri: &str, dependencies: &[IncludeDependency]) {
        let owner_uri = normalize_uri(owner_uri);

        let mut edges = HashSet::new();

        for dependency in dependencies {
            if dependency.status != IncludeResolutionStatus::Resolved {
                continue;
            }

            let Some(target) = dependency.to.as_deref() else {
                continue;
            };

            let source_uri = normalize_uri(&path_to_uri(&dependency.from));
            let target_uri = normalize_uri(&path_to_uri(target));

            edges.insert((source_uri, target_uri));
        }

        let mut edges: Vec<_> = edges.into_iter().collect();

        edges.sort();

        self.snapshots.insert(owner_uri, edges);

        self.rebuild();
    }

    /// Удаляет снимок зависимостей.
    pub fn remove_snapshot(&mut self, owner_uri: &str) {
        let owner_uri = normalize_uri(owner_uri);

        if self.snapshots.remove(&owner_uri).is_some() {
            self.rebuild();
        }
    }

    /// Возвращает прямые зависимости документа.
    pub fn dependencies_of(&self, uri: &str) -> Vec<String> {
        let uri = normalize_uri(uri);

        let mut result: Vec<_> = self
            .outgoing
            .get(&uri)
            .into_iter()
            .flat_map(|dependencies| dependencies.iter().cloned())
            .collect();

        result.sort();

        result
    }

    /// Возвращает все документы, которые прямо или косвенно
    /// зависят от указанного URI.
    ///
    /// Сам исходный документ в результат не включается.
    pub fn dependents_of(&self, uri: &str) -> Vec<String> {
        let uri = normalize_uri(uri);

        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        queue.push_back(uri.clone());

        while let Some(current) = queue.pop_front() {
            let Some(parents) = self.incoming.get(&current) else {
                continue;
            };

            for parent in parents {
                if parent == &uri {
                    continue;
                }

                if visited.insert(parent.clone()) {
                    queue.push_back(parent.clone());
                }
            }
        }

        let mut result: Vec<_> = visited.into_iter().collect();

        result.sort();

        result
    }

    /// Возвращает общее количество уникальных рёбер.
    pub fn edge_count(&self) -> usize {
        self.outgoing.values().map(HashSet::len).sum()
    }

    /// Возвращает количество зарегистрированных узлов.
    pub fn node_count(&self) -> usize {
        let mut nodes = HashSet::new();

        for (source, dependencies) in &self.outgoing {
            nodes.insert(source.clone());

            nodes.extend(dependencies.iter().cloned());
        }

        nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.edge_count() == 0
    }

    fn rebuild(&mut self) {
        self.outgoing.clear();
        self.incoming.clear();

        for edges in self.snapshots.values() {
            for (source, target) in edges {
                self.outgoing
                    .entry(source.clone())
                    .or_default()
                    .insert(target.clone());

                self.incoming
                    .entry(target.clone())
                    .or_default()
                    .insert(source.clone());
            }
        }
    }
}
