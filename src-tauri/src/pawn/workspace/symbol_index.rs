//! Workspace Symbol Index.
//!
//! Единый индекс символов всех Pawn-документов Workspace.

use std::collections::{HashMap, HashSet};

use crate::diagnostics::SourcePosition;

use super::document::normalize_uri;
use crate::pawn::symbols::SymbolKind;

use super::symbol::{
    WorkspaceSymbol,
    WorkspaceSymbolId,
    WorkspaceSymbolKind,
};

#[derive(Debug, Clone, Default)]
pub struct WorkspaceSymbolIndex {
    symbols: HashMap<WorkspaceSymbolId, WorkspaceSymbol>,
    by_name: HashMap<String, HashSet<WorkspaceSymbolId>>,
    by_uri: HashMap<String, HashSet<WorkspaceSymbolId>>,
    next_id: u64,
}

impl WorkspaceSymbolIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Количество символов Workspace.
    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// Проверяет, есть ли символ с указанным ID.
    pub fn get(&self, id: WorkspaceSymbolId) -> Option<&WorkspaceSymbol> {
        self.symbols.get(&id)
    }

    /// Возвращает все символы документа.
    pub fn symbols_in_document(&self, uri: &str) -> Vec<&WorkspaceSymbol> {
        let uri = normalize_uri(uri);

        let Some(ids) = self.by_uri.get(&uri) else {
            return Vec::new();
        };

        let mut result: Vec<_> = ids.iter().filter_map(|id| self.symbols.get(id)).collect();

        result.sort_by(|left, right| {
            left.selection_range
                .start
                .cmp(&right.selection_range.start)
                .then_with(|| left.name.cmp(&right.name))
        });

        result
    }

    /// Возвращает все символы с точным совпадением имени.
    ///
    /// Одинаковые имена в разных документах разрешены.
    pub fn find_by_name(&self, name: &str) -> Vec<&WorkspaceSymbol> {
        let Some(ids) = self.by_name.get(name) else {
            return Vec::new();
        };

        let mut result: Vec<_> = ids.iter().filter_map(|id| self.symbols.get(id)).collect();

        result.sort_by(|left, right| {
            left.uri
                .cmp(&right.uri)
                .then_with(|| left.selection_range.start.cmp(&right.selection_range.start))
        });

        result
    }

    /// Ищет символы по имени.
    ///
    /// Приоритет:
    /// 1. Полное совпадение.
    /// 2. Совпадение префикса.
    /// 3. Совпадение подстроки.
    ///
    /// Пустой query возвращает все символы.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&WorkspaceSymbol> {
        if limit == 0 {
            return Vec::new();
        }

        let query = query.trim().to_ascii_lowercase();

        let mut result: Vec<_> = self
            .symbols
            .values()
            .filter(|symbol| query.is_empty() || symbol.name.to_ascii_lowercase().contains(&query))
            .collect();

        result.sort_by(|left, right| {
            let left_score = search_score(&left.name, &query);
            let right_score = search_score(&right.name, &query);

            left_score
                .cmp(&right_score)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.uri.cmp(&right.uri))
                .then_with(|| left.selection_range.start.cmp(&right.selection_range.start))
        });

        result.truncate(limit);

        result
    }

    /// Возвращает страницу символов из .inc-файлов.
    ///
    /// В отличие от общего поиска:
    /// - включает как внешние Include, так и самостоятельные .inc;
    /// - ищет по имени, пути и detail/signature;
    /// - возвращает общее количество результатов;
    /// - не ограничивает весь набор первыми 1000 символами.
    pub fn search_include_page(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<&WorkspaceSymbol>, usize) {
        if limit == 0 {
            return (Vec::new(), 0);
        }

        let query = query.trim().to_ascii_lowercase();

        let mut result: Vec<&WorkspaceSymbol> = self
            .symbols
            .values()
            .filter(|symbol| is_pawn_include_uri(&symbol.uri))
            .filter(|symbol| {
                if query.is_empty() {
                    return true;
                }

                let name = symbol.name.to_ascii_lowercase();
                let uri = symbol.uri.to_ascii_lowercase();

                let detail = symbol
                    .detail
                    .as_deref()
                    .unwrap_or_default()
                    .to_ascii_lowercase();

                name.contains(&query)
                    || uri.contains(&query)
                    || detail.contains(&query)
            })
            .collect();

        result.sort_by(|left, right| {
            let left_score = search_score(&left.name, &query);
            let right_score = search_score(&right.name, &query);

            left_score
                .cmp(&right_score)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.uri.cmp(&right.uri))
                .then_with(|| {
                    left.selection_range
                        .start
                        .cmp(&right.selection_range.start)
                })
        });

        let total = result.len();

        let page = result
            .into_iter()
            .skip(offset.min(total))
            .take(limit)
            .collect();

        (page, total)
    }

    /// Возвращает страницу только вызываемых символов из .inc.
    ///
    /// Фильтрация типа выполняется до пагинации.
    ///
    /// Это принципиально важно:
    /// если сначала взять первые 250 общих символов, а потом
    /// отфильтровать Native и Function на Frontend, нужные функции
    /// могут остаться на следующих страницах.
    ///
    /// Поддерживаются:
    /// - Native;
    /// - Function;
    /// - Forward.
    pub fn search_include_callable_page(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<&WorkspaceSymbol>, usize) {
        if limit == 0 {
            return (Vec::new(), 0);
        }

        let query = query.trim().to_ascii_lowercase();

        let mut result: Vec<&WorkspaceSymbol> = self
            .symbols
            .values()
            // Оставляем только Pawn Include-файлы.
            .filter(|symbol| is_pawn_include_uri(&symbol.uri))
            // Оставляем только вызываемые объявления.
            .filter(|symbol| {
                matches!(
                    symbol.kind,
                    WorkspaceSymbolKind::Pawn(
                        SymbolKind::Native
                            | SymbolKind::Function
                            | SymbolKind::Forward
                    )
                )
            })
            // Поиск выполняется до пагинации.
            .filter(|symbol| {
                if query.is_empty() {
                    return true;
                }

                let name = symbol.name.to_ascii_lowercase();
                let uri = symbol.uri.to_ascii_lowercase();

                let detail = symbol
                    .detail
                    .as_deref()
                    .unwrap_or_default()
                    .to_ascii_lowercase();

                let tag = symbol
                    .tag
                    .as_deref()
                    .unwrap_or_default()
                    .to_ascii_lowercase();

                let parameter_match = symbol
                    .parameters
                    .iter()
                    .any(|parameter| {
                        parameter
                            .name
                            .to_ascii_lowercase()
                            .contains(&query)
                    });

                name.contains(&query)
                    || uri.contains(&query)
                    || detail.contains(&query)
                    || tag.contains(&query)
                    || parameter_match
            })
            .collect();

        // Сохраняем единый порядок результатов.
        result.sort_by(|left, right| {
            let left_score = search_score(&left.name, &query);
            let right_score = search_score(&right.name, &query);

            left_score
                .cmp(&right_score)
                .then_with(|| left.name.cmp(&right.name))
                .then_with(|| left.uri.cmp(&right.uri))
                .then_with(|| {
                    left.selection_range
                        .start
                        .cmp(&right.selection_range.start)
                })
        });

        let total = result.len();

        let page = result
            .into_iter()
            .skip(offset.min(total))
            .take(limit)
            .collect();

        (page, total)
    }

    /// Ищет символ непосредственно под курсором.
    ///
    /// Используется selection_range, а не полный range объявления.
    /// Это предотвращает ситуацию, когда тело функции считается
    /// областью имени функции.
    pub fn symbol_at(&self, uri: &str, position: SourcePosition) -> Option<&WorkspaceSymbol> {
        let uri = normalize_uri(uri);

        self.symbols_in_document(&uri)
            .into_iter()
            .find(|symbol| symbol.selection_range.contains(position))
    }

    /// Полностью заменяет символы одного документа.
    ///
    /// Старые символы этого документа удаляются.
    /// Символы остальных документов не затрагиваются.
    pub(super) fn replace_document(&mut self, uri: &str, mut symbols: Vec<WorkspaceSymbol>) {
        let uri = normalize_uri(uri);

        self.remove_document(&uri);

        for symbol in &mut symbols {
            self.next_id += 1;

            let id = WorkspaceSymbolId(self.next_id);

            symbol.id = id;
            symbol.uri = uri.clone();

            self.by_name
                .entry(symbol.name.clone())
                .or_default()
                .insert(id);

            self.by_uri.entry(uri.clone()).or_default().insert(id);

            self.symbols.insert(id, symbol.clone());
        }
    }

    /// Удаляет все символы конкретного документа.
    pub fn remove_document(&mut self, uri: &str) -> usize {
        let uri = normalize_uri(uri);

        let Some(ids) = self.by_uri.remove(&uri) else {
            return 0;
        };

        let mut removed = 0;

        for id in ids {
            let Some(symbol) = self.symbols.remove(&id) else {
                continue;
            };

            removed += 1;

            let mut remove_name = false;

            if let Some(name_ids) = self.by_name.get_mut(&symbol.name) {
                name_ids.remove(&id);
                remove_name = name_ids.is_empty();
            }

            if remove_name {
                self.by_name.remove(&symbol.name);
            }
        }

        removed
    }

    /// Возвращает все уникальные имена.
    pub fn unique_name_count(&self) -> usize {
        self.by_name.len()
    }

    /// Проверяет, пуст ли индекс.
    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }
}

/// Проверяет расширение URI, не завися от is_external.
///
/// Самостоятельные документы .inc тоже должны попадать
/// в библиотеку Includes.
fn is_pawn_include_uri(uri: &str) -> bool {
    let path = uri
        .split(['?', '#'])
        .next()
        .unwrap_or(uri);

    let file_name = path
        .rsplit(|character| character == '/' || character == '\\')
        .next()
        .unwrap_or(path);

    file_name
        .to_ascii_lowercase()
        .ends_with(".inc")
}

fn search_score(name: &str, query: &str) -> u8 {
    if query.is_empty() {
        return 0;
    }

    let name = name.to_ascii_lowercase();

    if name == query {
        0
    } else if name.starts_with(query) {
        1
    } else if name.contains(query) {
        2
    } else {
        3
    }
}
