//! Pawn Workspace.
//!
//! Единое состояние Pawn-проекта.
//!
//! Отвечает за:
//! - регистрацию документов;
//! - контроль версий документов;
//! - индексацию Symbol Table;
//! - индексацию Include Index;
//! - Workspace Symbols;
//! - Go to Definition;
//! - Find References;
//! - граф зависимостей;
//! - инвалидацию устаревших результатов анализа.
//!
//! Workspace не зависит от Tauri и Frontend.
//! PawnAnalysisSession остаётся самостоятельным компонентом анализа.

mod dependency_graph;
mod document;
mod project_indexer;
mod project_scanner;
mod project_watcher;
mod reference_index;
mod symbol;
mod symbol_index;

pub use dependency_graph::WorkspaceDependencyGraph;

pub use document::{WorkspaceDocument, WorkspaceDocumentKind};

pub use reference_index::{
    WorkspaceReference, WorkspaceReferenceIndex, WorkspaceReferenceLocation,
};

pub use symbol::{
    WorkspaceSymbol, WorkspaceSymbolId, WorkspaceSymbolKind, WorkspaceSymbolLocation,
};

pub use symbol_index::WorkspaceSymbolIndex;

pub use project_scanner::{
    scan_pawn_project, PawnProjectFile, PawnProjectScanError, PawnProjectScanIssue,
    PawnProjectScanIssueKind, PawnProjectScanOptions, PawnProjectScanResult,
};

pub use project_indexer::{PawnProjectIndexReport, PawnProjectIndexer};

pub use project_watcher::PawnProjectWatcher;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use crate::diagnostics::{SourcePosition, SourceRange};

use super::analysis::PawnAnalysisResult;
use super::include_index::{IndexedPawnMacro, IndexedPawnSymbol};
use super::symbols::Symbol;

use self::document::{normalize_uri, path_to_uri};
use self::reference_index::WorkspaceReference as IndexedReference;
use self::symbol::WorkspaceSymbol as IndexedSymbol;

/// Ошибки Workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    /// Попытка применить устаревшую версию документа.
    StaleDocumentVersion {
        uri: String,
        current: i64,
        incoming: i64,
    },

    /// Документ не зарегистрирован.
    DocumentNotFound { uri: String },
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleDocumentVersion {
                uri,
                current,
                incoming,
            } => write!(
                formatter,
                "Устаревшая версия документа {uri}: текущая {current}, получена {incoming}"
            ),

            Self::DocumentNotFound { uri } => {
                write!(formatter, "Документ не зарегистрирован в Workspace: {uri}")
            }
        }
    }
}

impl std::error::Error for WorkspaceError {}

/// Результат индексации одного Pawn-документа.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceUpdate {
    /// URI проиндексированного документа.
    pub uri: String,

    /// Количество документов, затронутых индексацией,
    /// включая внешние include-файлы.
    pub indexed_documents: usize,

    /// Количество индексированных символов.
    pub indexed_symbols: usize,

    /// Количество индексированных ссылок.
    pub indexed_references: usize,

    /// Количество найденных include-зависимостей.
    pub indexed_dependencies: usize,

    /// Новая ревизия Workspace.
    pub generation: u64,
}

/// Единый индекс Pawn Workspace.
#[derive(Debug, Clone, Default)]
pub struct PawnWorkspaceIndex {
    /// Зарегистрированные документы.
    documents: HashMap<String, WorkspaceDocument>,

    /// Общий индекс символов.
    symbols: WorkspaceSymbolIndex,

    /// Общий индекс ссылок.
    references: WorkspaceReferenceIndex,

    /// Граф зависимостей.
    dependencies: WorkspaceDependencyGraph,

    /// Include-файлы, добавленные при анализе каждого корневого документа.
    ///
    /// Нужны для удаления устаревших внешних символов,
    /// если документ перестал подключать соответствующий include.
    include_contributions: HashMap<String, HashSet<String>>,

    /// Ревизия Workspace.
    generation: u64,
}

impl PawnWorkspaceIndex {
    pub fn new() -> Self {
        Self::default()
    }

    // ========================================================================
    // DOCUMENT MANAGEMENT
    // ========================================================================

    /// Открывает Pawn-документ в Workspace.
    ///
    /// Если документ уже существует, его состояние индексации
    /// инвалидируется перед установкой нового текста.
    pub fn open_document(
        &mut self,
        uri: impl Into<String>,
        path: impl Into<std::path::PathBuf>,
        source: impl Into<String>,
        version: i64,
    ) -> Result<Vec<String>, WorkspaceError> {
        let uri = normalize_uri(&uri.into());

        self.ensure_version_not_older(&uri, version)?;

        let affected = self.invalidate_document(&uri);

        let document = WorkspaceDocument::new(
            uri.clone(),
            Some(path.into()),
            Some(Arc::<str>::from(source.into())),
            Some(version),
            true,
            true,
        );

        self.documents.insert(uri, document);

        Ok(affected)
    }

    /// Обновляет текст уже зарегистрированного документа.
    ///
    /// Новая версия должна быть строго больше текущей.
    ///
    /// Возвращает документы, которые нужно повторно проанализировать.
    pub fn update_document(
        &mut self,
        uri: &str,
        source: impl Into<String>,
        version: i64,
    ) -> Result<Vec<String>, WorkspaceError> {
        let uri = normalize_uri(uri);

        let Some(document) = self.documents.get(&uri) else {
            return Err(WorkspaceError::DocumentNotFound { uri: uri.clone() });
        };

        if let Some(current) = document.version {
            if version <= current {
                return Err(WorkspaceError::StaleDocumentVersion {
                    uri,
                    current,
                    incoming: version,
                });
            }
        }

        let affected = self.invalidate_document(&uri);

        let document = self
            .documents
            .get_mut(&uri)
            .expect("Документ проверен перед обновлением");

        document.text = Some(Arc::<str>::from(source.into()));
        document.version = Some(version);
        document.is_open = true;
        document.is_indexed = false;

        Ok(affected)
    }

    /// Регистрирует документ, найденный на диске.
    ///
    /// Такой документ необязательно должен быть открыт в редакторе.
    pub fn register_disk_document(
        &mut self,
        uri: impl Into<String>,
        path: impl Into<std::path::PathBuf>,
    ) {
        let uri = normalize_uri(&uri.into());
        let path = path.into();

        if let Some(document) = self.documents.get_mut(&uri) {
            document.path = Some(path);
            document.is_explicit = true;
            return;
        }

        let document = WorkspaceDocument::new(uri.clone(), Some(path), None, None, false, true);

        self.documents.insert(uri, document);
    }

    /// Закрывает документ в редакторе.
    ///
    /// Сам документ и его индекс сохраняются.
    pub fn close_document(&mut self, uri: &str) -> bool {
        let uri = normalize_uri(uri);

        let Some(document) = self.documents.get_mut(&uri) else {
            return false;
        };

        document.is_open = false;

        true
    }

    /// Удаляет документ и его индекс.
    ///
    /// Возвращает документы, которые зависели от удалённого.
    pub fn remove_document(&mut self, uri: &str) -> Vec<String> {
        let uri = normalize_uri(uri);

        let mut affected = self.dependencies.dependents_of(&uri);

        affected.push(uri.clone());

        affected.sort();
        affected.dedup();

        for dependent in &affected {
            if dependent == &uri {
                continue;
            }

            self.references.remove_source_document(dependent);

            if let Some(document) = self.documents.get_mut(dependent) {
                document.is_indexed = false;
            }
        }

        self.references.remove_document(&uri);
        self.symbols.remove_document(&uri);
        self.dependencies.remove_snapshot(&uri);
        self.remove_include_contributions(&uri);

        // Удаляем URI из чужих include contributions.
        for contributions in self.include_contributions.values_mut() {
            contributions.remove(&uri);
        }

        self.documents.remove(&uri);

        self.generation += 1;

        affected
    }

    /// Получает документ по URI.
    pub fn document(&self, uri: &str) -> Option<&WorkspaceDocument> {
        let uri = normalize_uri(uri);

        self.documents.get(&uri)
    }

    /// Возвращает все документы Workspace.
    pub fn documents(&self) -> Vec<&WorkspaceDocument> {
        let mut result: Vec<_> = self.documents.values().collect();

        result.sort_by(|left, right| left.uri.cmp(&right.uri));

        result
    }

    pub fn document_count(&self) -> usize {
        self.documents.len()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    // ========================================================================
    // ANALYSIS INTEGRATION
    // ========================================================================

    /// Индексирует результат Unified Pawn Analysis Pipeline.
    ///
    /// Индексируются:
    /// - локальные символы текущего документа;
    /// - символы внешних include-файлов;
    /// - макросы;
    /// - локальные ссылки;
    /// - внешние ссылки из Semantic Analyzer;
    /// - зависимости из Include Index.
    ///
    /// Метод не запускает анализ самостоятельно.
    /// Его задача — принять готовый PawnAnalysisResult и обновить Workspace.
    pub fn index_analysis(
        &mut self,
        analysis: &PawnAnalysisResult,
        version: i64,
    ) -> Result<WorkspaceUpdate, WorkspaceError> {
        let root_uri = normalize_uri(&analysis.uri);
        let root_path = analysis.includes.root_path.clone();

        self.ensure_version_not_older(&root_uri, version)?;

        // --------------------------------------------------------------------
        // 1. Регистрируем корневой документ.
        // --------------------------------------------------------------------

        if let Some(document) = self.documents.get_mut(&root_uri) {
            document.path = Some(root_path.clone());
            document.is_explicit = true;
            document.is_indexed = true;

            if document.version.map_or(true, |current| version >= current) {
                document.version = Some(version);
            }
        } else {
            let mut document = WorkspaceDocument::new(
                root_uri.clone(),
                Some(root_path.clone()),
                None,
                Some(version),
                false,
                true,
            );

            document.is_indexed = true;

            self.documents.insert(root_uri.clone(), document);
        }

        // --------------------------------------------------------------------
        // 2. Индексируем локальные символы документа.
        // --------------------------------------------------------------------

        let mut local_symbols: Vec<IndexedSymbol> = analysis
            .symbols
            .table
            .symbols()
            .iter()
            .map(|symbol| local_workspace_symbol(analysis, symbol, &root_uri))
            .collect();

        // Макросы корневого документа не входят в обычную SymbolTable,
        // но уже присутствуют в Include Index.
        if let Some(root_file) = analysis.includes.files.iter().find(|file| file.is_root) {
            for macro_decl in &root_file.macros {
                local_symbols.push(indexed_macro_symbol(macro_decl, &root_uri));
            }
        }

        // Считаем символы после добавления макросов.
        let mut indexed_symbol_count = local_symbols.len();

        // Передаём владение в индекс только после формирования
        // полного списка локальных символов.
        self.symbols.replace_document(&root_uri, local_symbols);

        // --------------------------------------------------------------------
        // 3. Индексируем символы внешних include-файлов.
        // --------------------------------------------------------------------

        let mut new_include_contributions = HashSet::new();

        for file in &analysis.includes.files {
            if file.is_root {
                continue;
            }

            let include_uri = normalize_uri(&path_to_uri(&file.path));

            if include_uri == root_uri {
                continue;
            }

            new_include_contributions.insert(include_uri.clone());

            self.ensure_indexed_document(include_uri.clone(), file.path.clone());

            let mut external_symbols = Vec::new();

            for symbol in &file.symbols {
                external_symbols.push(indexed_workspace_symbol(symbol, &include_uri));
            }

            for macro_decl in &file.macros {
                external_symbols.push(indexed_macro_symbol(macro_decl, &include_uri));
            }

            indexed_symbol_count += external_symbols.len();

            self.symbols
                .replace_document(&include_uri, external_symbols);
        }

        // --------------------------------------------------------------------
        // 4. Удаляем символы include-файлов, которые больше не подключены.
        // --------------------------------------------------------------------

        let previous_contributions = self
            .include_contributions
            .insert(root_uri.clone(), new_include_contributions.clone())
            .unwrap_or_default();

        for stale_uri in previous_contributions.difference(&new_include_contributions) {
            self.cleanup_unreferenced_include(stale_uri);
        }

        // --------------------------------------------------------------------
        // 5. Индексируем локальные и внешние ссылки.
        // --------------------------------------------------------------------

        let mut workspace_references = Vec::new();

        // Локальные ссылки.
        for reference in analysis.symbols.table.references() {
            let Some(symbol_id) = reference.resolved else {
                continue;
            };

            let Some(symbol) = analysis.symbols.table.symbol(symbol_id) else {
                continue;
            };

            let target_range = local_symbol_selection_range(analysis, symbol);

            workspace_references.push(IndexedReference::new(
                reference.name.clone(),
                root_uri.clone(),
                reference.range,
                root_uri.clone(),
                target_range,
            ));
        }

        // Внешние ссылки, разрешённые Semantic Analyzer.
        for resolution in &analysis.semantic.external_resolutions {
            let target_uri = normalize_uri(&resolution.definition_uri);

            workspace_references.push(IndexedReference::new(
                resolution.name.clone(),
                root_uri.clone(),
                resolution.reference_range,
                target_uri,
                resolution.definition_range,
            ));
        }

        // --------------------------------------------------------------------
        // Ссылки на #define.
        // --------------------------------------------------------------------
        //
        // Макросы не имеют обычного SymbolId и не попадают
        // в SemanticAnalysisResult.external_resolutions.
        //
        // Поэтому разрешаем их непосредственно через Include Index.
        //
        // Имя макроса в самой директиве #define является объявлением,
        // а не использованием. Пропускаем только первый Identifier
        // после директивы, чтобы не потерять реальные использования
        // макроса в теле директивы.
        for token in &analysis.lex.tokens {
            if token.kind != super::lexer::TokenKind::Identifier {
                continue;
            }

            let Some(macro_decl) = analysis.includes.lookup_macro(&token.lexeme) else {
                continue;
            };

            let target_uri = normalize_uri(&path_to_uri(&macro_decl.source_file));

            // Проверяем только объявления макросов корневого файла.
            // Декларации из внешних include здесь отсутствуют в lexer tokens.
            if target_uri == root_uri {
                let is_macro_declaration = analysis.lex.tokens.iter().any(|directive| {
                    if directive.kind
                        != super::lexer::TokenKind::Directive(
                            super::lexer::PreprocessorDirective::Define,
                        )
                    {
                        return false;
                    }

                    if directive.range.start.line != token.range.start.line
                        || directive.byte_range.end > token.byte_range.start
                    {
                        return false;
                    }

                    // Перед текущим токеном после #define не должно быть
                    // другого Identifier на этой же строке.
                    !analysis.lex.tokens.iter().any(|previous| {
                        previous.kind == super::lexer::TokenKind::Identifier
                            && previous.range.start.line == token.range.start.line
                            && previous.byte_range.start >= directive.byte_range.end
                            && previous.byte_range.start < token.byte_range.start
                    })
                });

                if is_macro_declaration {
                    continue;
                }
            }

            workspace_references.push(IndexedReference::new(
                macro_decl.name.clone(),
                root_uri.clone(),
                token.range,
                target_uri,
                macro_decl.range,
            ));
        }

        let indexed_reference_count = workspace_references.len();

        self.references
            .replace_source_document(&root_uri, workspace_references);

        // --------------------------------------------------------------------
        // 6. Обновляем граф зависимостей.
        // --------------------------------------------------------------------

        self.dependencies
            .set_snapshot(&root_uri, &analysis.includes.dependencies);

        // --------------------------------------------------------------------
        // 7. Финализация.
        // --------------------------------------------------------------------

        self.generation += 1;

        Ok(WorkspaceUpdate {
            uri: root_uri,
            indexed_documents: new_include_contributions.len() + 1,
            indexed_symbols: indexed_symbol_count,
            indexed_references: indexed_reference_count,
            indexed_dependencies: analysis.includes.dependencies.len(),
            generation: self.generation,
        })
    }

    // ========================================================================
    // SYMBOL SEARCH
    // ========================================================================

    /// Поиск символов по Workspace.
    pub fn search_symbols(&self, query: &str, limit: usize) -> Vec<&WorkspaceSymbol> {
        self.symbols.search(query, limit)
    }

    /// Ищет символы только в Pawn .inc-файлах.
    ///
    /// Возвращает страницу результатов и общее количество символов.
    pub fn search_include_symbols(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<&WorkspaceSymbol>, usize) {
        self.symbols.search_include_page(query, offset, limit)
    }

    /// Возвращает только вызываемые функции из Pawn Includes.
    ///
    /// Native, Function и Forward отбираются внутри Symbol Index
    /// до применения offset и limit.
    pub fn search_include_callable_symbols(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<&WorkspaceSymbol>, usize) {
        self.symbols
            .search_include_callable_page(query, offset, limit)
    }

    /// Возвращает символы документа.
    pub fn document_symbols(&self, uri: &str) -> Vec<&WorkspaceSymbol> {
        self.symbols.symbols_in_document(uri)
    }

    /// Возвращает символ под курсором.
    pub fn symbol_at(&self, uri: &str, position: SourcePosition) -> Option<&WorkspaceSymbol> {
        self.symbols.symbol_at(uri, position)
    }

    pub fn symbol_index(&self) -> &WorkspaceSymbolIndex {
        &self.symbols
    }

    // ========================================================================
    // GO TO DEFINITION
    // ========================================================================

    /// Находит определение символа в любом документе Workspace.
    pub fn definition_at(
        &self,
        uri: &str,
        position: SourcePosition,
    ) -> Option<WorkspaceSymbolLocation> {
        let uri = normalize_uri(uri);

        // Сначала проверяем ссылку.
        if let Some(reference) = self.references.reference_at(&uri, position) {
            return Some(WorkspaceSymbolLocation {
                name: reference.name.clone(),
                uri: reference.target_uri.clone(),
                range: reference.target_range,
            });
        }

        // Если курсор находится непосредственно на объявлении,
        // возвращаем само объявление.
        self.symbols
            .symbol_at(&uri, position)
            .map(WorkspaceSymbol::location)
    }

    // ========================================================================
    // FIND REFERENCES
    // ========================================================================

    /// Ищет все ссылки на символ во всём Workspace.
    ///
    /// Работает как при вызове на объявлении, так и при вызове
    /// на любом месте использования символа.
    pub fn references_at(
        &self,
        uri: &str,
        position: SourcePosition,
        include_declaration: bool,
    ) -> Vec<WorkspaceReferenceLocation> {
        let uri = normalize_uri(uri);

        let target = if let Some(reference) = self.references.reference_at(&uri, position) {
            Some((
                reference.name.clone(),
                reference.target_uri.clone(),
                reference.target_range,
            ))
        } else {
            self.symbols.symbol_at(&uri, position).map(|symbol| {
                (
                    symbol.name.clone(),
                    symbol.uri.clone(),
                    symbol.selection_range,
                )
            })
        };

        let Some((_, target_uri, target_range)) = target else {
            return Vec::new();
        };

        let mut result: Vec<_> = self
            .references
            .references_to(&target_uri, target_range)
            .into_iter()
            .map(|reference| WorkspaceReferenceLocation {
                uri: reference.source_uri.clone(),
                range: reference.range,
                is_declaration: false,
                is_external: reference.source_uri != target_uri,
            })
            .collect();

        if include_declaration {
            result.push(WorkspaceReferenceLocation {
                uri: target_uri.clone(),
                range: target_range,
                is_declaration: true,
                is_external: target_uri != uri,
            });
        }

        result.sort_by(|left, right| {
            left.uri
                .cmp(&right.uri)
                .then_with(|| left.range.start.cmp(&right.range.start))
        });

        result.dedup_by(|left, right| left.uri == right.uri && left.range == right.range);

        result
    }

    pub fn reference_index(&self) -> &WorkspaceReferenceIndex {
        &self.references
    }

    // ========================================================================
    // DEPENDENCIES
    // ========================================================================

    /// Возвращает прямые зависимости документа.
    pub fn dependencies_of(&self, uri: &str) -> Vec<String> {
        self.dependencies.dependencies_of(uri)
    }

    /// Возвращает документы, которые зависят от указанного URI.
    pub fn dependents_of(&self, uri: &str) -> Vec<String> {
        self.dependencies.dependents_of(uri)
    }

    /// Возвращает изменённый документ и все документы,
    /// которые требуется повторно проанализировать.
    pub fn affected_documents(&self, uri: &str) -> Vec<String> {
        let uri = normalize_uri(uri);

        let mut result = self.dependencies.dependents_of(&uri);

        result.push(uri);

        result.sort();
        result.dedup();

        result
    }

    pub fn dependency_graph(&self) -> &WorkspaceDependencyGraph {
        &self.dependencies
    }

    // ========================================================================
    // INVALIDATION
    // ========================================================================

    /// Инвалидирует документ и результаты анализа, зависящие от него.
    ///
    /// При изменении .inc:
    /// - удаляются старые символы этого include;
    /// - удаляются ссылки на него;
    /// - зависимые документы помечаются как требующие анализа;
    /// - их собственные символы остаются в индексе до повторного анализа.
    pub fn invalidate_document(&mut self, uri: &str) -> Vec<String> {
        let uri = normalize_uri(uri);

        let mut affected = self.dependencies.dependents_of(&uri);

        affected.push(uri.clone());

        affected.sort();
        affected.dedup();

        for dependent in &affected {
            if dependent == &uri {
                continue;
            }

            self.references.remove_source_document(dependent);

            if let Some(document) = self.documents.get_mut(dependent) {
                document.is_indexed = false;
            }
        }

        self.references.remove_document(&uri);
        self.symbols.remove_document(&uri);
        self.dependencies.remove_snapshot(&uri);
        self.remove_include_contributions(&uri);

        if let Some(document) = self.documents.get_mut(&uri) {
            document.is_indexed = false;
        }

        self.generation += 1;

        affected
    }

    // ========================================================================
    // INTERNAL HELPERS
    // ========================================================================

    fn ensure_version_not_older(&self, uri: &str, incoming: i64) -> Result<(), WorkspaceError> {
        if let Some(current) = self
            .documents
            .get(uri)
            .and_then(|document| document.version)
        {
            if incoming < current {
                return Err(WorkspaceError::StaleDocumentVersion {
                    uri: uri.to_string(),
                    current,
                    incoming,
                });
            }
        }

        Ok(())
    }

    fn ensure_indexed_document(&mut self, uri: String, path: std::path::PathBuf) {
        if let Some(document) = self.documents.get_mut(&uri) {
            if document.path.is_none() {
                document.path = Some(path);
                document.kind = document
                    .path
                    .as_deref()
                    .map(WorkspaceDocumentKind::from_path)
                    .unwrap_or(WorkspaceDocumentKind::Other);
            }

            document.is_indexed = true;

            return;
        }

        let mut document = WorkspaceDocument::indexed(uri.clone(), path);

        document.is_indexed = true;

        self.documents.insert(uri, document);
    }

    fn remove_include_contributions(&mut self, owner_uri: &str) {
        let owner_uri = normalize_uri(owner_uri);

        let Some(previous) = self.include_contributions.remove(&owner_uri) else {
            return;
        };

        for include_uri in previous {
            self.cleanup_unreferenced_include(&include_uri);
        }
    }

    fn cleanup_unreferenced_include(&mut self, include_uri: &str) {
        let include_uri = normalize_uri(include_uri);

        let is_still_used = self
            .include_contributions
            .values()
            .any(|contributions| contributions.contains(&include_uri));

        if is_still_used {
            return;
        }

        let is_explicit = self
            .documents
            .get(&include_uri)
            .is_some_and(|document| document.is_explicit);

        if is_explicit {
            return;
        }

        self.symbols.remove_document(&include_uri);
        self.references.remove_document(&include_uri);
        self.dependencies.remove_snapshot(&include_uri);
        self.documents.remove(&include_uri);
    }
}

// ============================================================================
// SYMBOL CONVERSION
// ============================================================================

fn local_workspace_symbol(
    analysis: &PawnAnalysisResult,
    symbol: &Symbol,
    uri: &str,
) -> WorkspaceSymbol {
    let declaration_range = symbol
        .declaration_range()
        .unwrap_or_else(|| SourceRange::empty(SourcePosition::zero()));

    let range = symbol.definition.unwrap_or(declaration_range);

    let selection_range = local_symbol_selection_range(analysis, symbol);

    let mut details = vec![format!("{:?}", symbol.kind)];

    if let Some(tag) = &symbol.tag {
        details.push(format!("tag: {tag}"));
    }

    if symbol.dimensions > 0 {
        details.push(format!("dimensions: {}", symbol.dimensions));
    }

    WorkspaceSymbol::new(
        symbol.name.clone(),
        WorkspaceSymbolKind::Pawn(symbol.kind),
        uri.to_string(),
        range,
        selection_range,
        symbol.tag.clone(),
        symbol.dimensions,
        symbol.modifiers,
        Vec::new(),
        Some(details.join(" · ")),
        symbol.definition.is_some(),
        false,
    )
}

/// Определяет точный диапазон идентификатора объявления.
///
/// SymbolTable хранит диапазоны AST-деклараций.
/// Для функций такой диапазон может включать тело функции.
/// Поэтому ищем первый Identifier с именем символа,
/// расположенный внутри диапазона его объявления.
fn local_symbol_selection_range(analysis: &PawnAnalysisResult, symbol: &Symbol) -> SourceRange {
    let declaration_ranges = symbol.declarations.iter().copied().chain(symbol.definition);

    let mut candidates: Vec<_> = analysis
        .lex
        .tokens
        .iter()
        .filter(|token| {
            token.kind == super::lexer::TokenKind::Identifier
                && token.lexeme == symbol.name
                && declaration_ranges
                    .clone()
                    .any(|range| range.contains(token.range.start))
        })
        .map(|token| token.range)
        .collect();

    candidates.sort_by(|left, right| left.start.cmp(&right.start));

    candidates
        .into_iter()
        .next()
        .or_else(|| symbol.declaration_range())
        .or(symbol.definition)
        .unwrap_or_else(|| SourceRange::empty(SourcePosition::zero()))
}

fn indexed_workspace_symbol(symbol: &IndexedPawnSymbol, uri: &str) -> WorkspaceSymbol {
    let signature = if symbol.parameters.is_empty() {
        String::new()
    } else {
        let parameters = symbol
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");

        format!("({parameters})")
    };

    let mut details = vec![format!("{:?}", symbol.kind)];

    if let Some(tag) = &symbol.tag {
        details.push(format!("tag: {tag}"));
    }

    if !signature.is_empty() {
        details.push(signature);
    }

    WorkspaceSymbol::new(
        symbol.name.clone(),
        WorkspaceSymbolKind::Pawn(symbol.kind),
        uri.to_string(),
        symbol.range,
        symbol.range,
        symbol.tag.clone(),
        symbol.dimensions,
        symbol.modifiers,
        symbol.parameters.clone(),
        Some(details.join(" · ")),
        symbol.is_definition,
        true,
    )
}

fn indexed_macro_symbol(macro_decl: &IndexedPawnMacro, uri: &str) -> WorkspaceSymbol {
    let parameters = macro_decl
        .parameters
        .as_ref()
        .map(|parameters| format!("({parameters})"))
        .unwrap_or_default();

    let detail = format!(
        "#define {}{} {}",
        macro_decl.name, parameters, macro_decl.value
    );

    WorkspaceSymbol::new(
        macro_decl.name.clone(),
        WorkspaceSymbolKind::Macro,
        uri.to_string(),
        macro_decl.range,
        macro_decl.range,
        None,
        0,
        Default::default(),
        Vec::new(),
        Some(detail),
        true,
        true,
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::diagnostics::SourcePosition;

    use crate::pawn::{
        IncludeIndexOptions, PawnAnalysisOptions, PawnAnalysisResult, PawnAnalysisSession,
        SemanticAnalysisOptions,
    };

    use super::{
        document::{normalize_uri, path_to_uri},
        PawnWorkspaceIndex, WorkspaceError,
    };

    struct TestProject {
        root: PathBuf,
    }

    impl TestProject {
        fn new() -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);

            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();

            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let root = std::env::temp_dir().join(format!(
                "samp_engine_workspace_{}_{}_{}",
                std::process::id(),
                timestamp,
                id
            ));

            fs::create_dir_all(root.join("include")).unwrap();

            // В Windows TEMP может использовать 8.3 alias; храним тот же
            // canonical root, который production индексатор использует для URI.
            let root = fs::canonicalize(&root)
                .expect("Временный Pawn Workspace root должен канонизироваться");

            Self { root }
        }

        fn root_file(&self) -> PathBuf {
            self.root.join("main.pwn")
        }

        fn include_dir(&self) -> PathBuf {
            self.root.join("include")
        }

        fn include_file(&self) -> PathBuf {
            self.include_dir().join("api.inc")
        }

        fn common_include_file(&self) -> PathBuf {
            self.include_dir().join("common.inc")
        }

        fn uri(&self) -> String {
            self.root_file().to_string_lossy().to_string()
        }

        fn write_include(&self, source: &str) {
            fs::write(self.include_file(), source).unwrap();
        }

        fn write_common_include(&self, source: &str) {
            fs::write(self.common_include_file(), source).unwrap();
        }

        fn options(&self) -> PawnAnalysisOptions {
            PawnAnalysisOptions {
                include_index: IncludeIndexOptions {
                    project_root: Some(self.root.clone()),
                    include_dirs: vec![self.include_dir()],
                    ..IncludeIndexOptions::default()
                },
                semantic: SemanticAnalysisOptions {
                    report_unresolved_symbols: true,
                },
            }
        }

        fn analyze(&self, source: &str) -> PawnAnalysisResult {
            let mut session = PawnAnalysisSession::new(self.options());

            session.analyze(source, self.uri(), self.root_file())
        }

        fn open_workspace_document(
            &self,
            workspace: &mut PawnWorkspaceIndex,
            source: &str,
            version: i64,
        ) {
            workspace
                .open_document(self.uri(), self.root_file(), source, version)
                .unwrap();
        }

        fn index(&self, workspace: &mut PawnWorkspaceIndex, source: &str, version: i64) {
            let analysis = self.analyze(source);

            workspace.index_analysis(&analysis, version).unwrap();
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn position(line: u32, character: u32) -> SourcePosition {
        SourcePosition::new(line, character)
    }

    fn uri_for(path: &std::path::Path) -> String {
        normalize_uri(&path_to_uri(path))
    }

    // ========================================================================
    // DOCUMENTS
    // ========================================================================

    #[test]
    fn opens_and_updates_workspace_document() {
        let project = TestProject::new();

        let mut workspace = PawnWorkspaceIndex::new();

        workspace
            .open_document(project.uri(), project.root_file(), "new firstValue;", 1)
            .unwrap();

        let document = workspace.document(&project.uri()).unwrap();

        assert!(document.is_open);
        assert!(document.is_explicit);
        assert_eq!(document.version, Some(1));
        assert!(document.has_text());

        workspace
            .update_document(&project.uri(), "new secondValue;", 2)
            .unwrap();

        let document = workspace.document(&project.uri()).unwrap();

        assert_eq!(document.version, Some(2));
        assert!(document.is_open);

        assert_eq!(document.text.as_deref(), Some("new secondValue;"));
    }

    #[test]
    fn rejects_stale_document_updates() {
        let project = TestProject::new();

        let mut workspace = PawnWorkspaceIndex::new();

        workspace
            .open_document(project.uri(), project.root_file(), "new health;", 5)
            .unwrap();

        let result = workspace.update_document(&project.uri(), "new staleHealth;", 4);

        assert!(matches!(
            result,
            Err(WorkspaceError::StaleDocumentVersion {
                current: 5,
                incoming: 4,
                ..
            })
        ));

        let document = workspace.document(&project.uri()).unwrap();

        assert_eq!(document.version, Some(5));
        assert_eq!(document.text.as_deref(), Some("new health;"));
    }

    #[test]
    fn closes_document_without_removing_it() {
        let project = TestProject::new();

        let mut workspace = PawnWorkspaceIndex::new();

        workspace
            .open_document(project.uri(), project.root_file(), "new health;", 1)
            .unwrap();

        assert!(workspace.close_document(&project.uri()));

        let document = workspace.document(&project.uri()).unwrap();

        assert!(!document.is_open);
        assert!(document.has_text());
    }

    // ========================================================================
    // SYMBOL INDEX
    // ========================================================================

    #[test]
    fn indexes_local_document_symbols() {
        let project = TestProject::new();

        let source = r#"
            new globalHealth = 100;

            public OnGameModeInit()
            {
                return globalHealth;
            }
        "#;

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);

        let analysis = project.analyze(source);

        let update = workspace.index_analysis(&analysis, 1).unwrap();

        assert_eq!(update.uri, normalize_uri(&project.uri()));
        assert!(update.indexed_symbols >= 2);

        let results = workspace.search_symbols("globalHealth", 10);

        assert!(results.iter().any(|symbol| {
            symbol.name == "globalHealth" && symbol.uri == normalize_uri(&project.uri())
        }));

        let function = workspace.search_symbols("OnGameModeInit", 10);

        assert!(function
            .iter()
            .any(|symbol| { symbol.name == "OnGameModeInit" }));

        assert_eq!(workspace.document_count(), 1);
    }

    #[test]
    fn indexes_external_include_symbols() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native GivePlayerMoney(playerid, money);

            #define MAX_PLAYERS 100
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                GivePlayerMoney(0, 100);
                return MAX_PLAYERS;
            }
        "#;

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);

        project.index(&mut workspace, source, 1);

        let native = workspace.search_symbols("GivePlayerMoney", 10);

        assert!(native
            .iter()
            .any(|symbol| { symbol.name == "GivePlayerMoney" && symbol.is_external }));

        let macro_symbol = workspace.search_symbols("MAX_PLAYERS", 10);

        assert!(macro_symbol.iter().any(|symbol| {
            symbol.name == "MAX_PLAYERS" && symbol.is_macro() && symbol.is_external
        }));

        let include_uri = normalize_uri(&path_to_uri(&project.include_file()));

        assert!(workspace.document(&include_uri).is_some());
    }

    #[test]
    fn workspace_search_prioritizes_exact_matches() {
        let project = TestProject::new();

        let source = r#"
            new health;
            new healthPoints;
            new playerHealth;
        "#;

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let results = workspace.search_symbols("health", 10);

        assert_eq!(results.first().unwrap().name, "health");
    }

    // ========================================================================
    // GO TO DEFINITION
    // ========================================================================

    #[test]
    fn resolves_external_definition_across_documents() {
        let project = TestProject::new();

        project.write_include("native GivePlayerMoney(playerid, money);\n");

        let source = concat!(
            "#include <api>\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    GivePlayerMoney(0, 100);\n",
            "    return 1;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let definition = workspace
            .definition_at(&project.uri(), position(3, 8))
            .unwrap();

        assert_eq!(definition.name, "GivePlayerMoney");
        assert!(definition.uri.ends_with("api.inc"));
    }

    #[test]
    fn resolves_local_definition_in_workspace() {
        let project = TestProject::new();

        let source = concat!(
            "new playerHealth = 100;\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    playerHealth = 50;\n",
            "    return 1;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let definition = workspace
            .definition_at(&project.uri(), position(3, 6))
            .unwrap();

        assert_eq!(definition.name, "playerHealth");
        assert_eq!(definition.uri, normalize_uri(&project.uri()));
    }

    // ========================================================================
    // FIND REFERENCES
    // ========================================================================

    #[test]
    fn finds_external_references_across_documents() {
        let project = TestProject::new();

        project.write_include("native GivePlayerMoney(playerid, money);\n");

        let source = concat!(
            "#include <api>\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    GivePlayerMoney(0, 100);\n",
            "    GivePlayerMoney(1, 200);\n",
            "    return 1;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let references = workspace.references_at(&project.uri(), position(3, 8), true);

        assert_eq!(references.len(), 3);

        assert_eq!(
            references
                .iter()
                .filter(|reference| !reference.is_declaration)
                .count(),
            2
        );

        assert!(references.iter().any(|reference| reference.is_declaration));

        assert!(references
            .iter()
            .any(|reference| reference.uri.ends_with("api.inc")));
    }

    #[test]
    fn finds_local_references_inside_document() {
        let project = TestProject::new();

        let source = concat!(
            "new health = 100;\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    health = 50;\n",
            "    health++;\n",
            "    return health;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let references = workspace.references_at(&project.uri(), position(3, 6), true);

        assert_eq!(references.len(), 4);

        assert!(references
            .iter()
            .all(|reference| reference.uri == normalize_uri(&project.uri())));
    }

    // ========================================================================
    // INCREMENTAL INDEXING
    // ========================================================================

    #[test]
    fn replaces_old_symbols_after_document_update() {
        let project = TestProject::new();

        let first_source = "new oldWorkspaceValue;\n";
        let second_source = "new newWorkspaceValue;\n";

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, first_source, 1);
        project.index(&mut workspace, first_source, 1);

        assert!(!workspace.search_symbols("oldWorkspaceValue", 10).is_empty());

        workspace
            .update_document(&project.uri(), second_source, 2)
            .unwrap();

        project.index(&mut workspace, second_source, 2);

        assert!(workspace.search_symbols("oldWorkspaceValue", 10).is_empty());

        assert!(!workspace.search_symbols("newWorkspaceValue", 10).is_empty());
    }

    #[test]
    fn dependency_graph_tracks_transitive_dependencies() {
        let project = TestProject::new();

        project.write_include("#include <common>\nnative ApiFunction();\n");

        project.write_common_include("native CommonFunction();\n");

        let source = concat!(
            "#include <api>\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    ApiFunction();\n",
            "    CommonFunction();\n",
            "    return 1;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let root_uri = normalize_uri(&project.uri());
        let api_uri = uri_for(&project.include_file());
        let common_uri = uri_for(&project.common_include_file());

        let direct_dependencies = workspace.dependencies_of(&root_uri);

        assert!(direct_dependencies.contains(&api_uri));

        let common_dependents = workspace.dependents_of(&common_uri);

        assert!(common_dependents.contains(&api_uri));
        assert!(common_dependents.contains(&root_uri));
    }

    #[test]
    fn invalidating_include_marks_dependent_documents_stale() {
        let project = TestProject::new();

        project.write_include("#include <common>\nnative ApiFunction();\n");

        project.write_common_include("native CommonFunction();\n");

        let source = "#include <api>\n";

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let root_uri = normalize_uri(&project.uri());
        let api_uri = uri_for(&project.include_file());

        assert!(workspace.document(&root_uri).unwrap().is_indexed);

        let affected = workspace.invalidate_document(&api_uri);

        assert!(affected.contains(&root_uri));
        assert!(!workspace.document(&root_uri).unwrap().is_indexed);
    }

    #[test]
    fn removing_document_removes_its_symbols() {
        let project = TestProject::new();

        let source = "new removableWorkspaceValue;\n";

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        assert!(!workspace
            .search_symbols("removableWorkspaceValue", 10)
            .is_empty());

        workspace.remove_document(&project.uri());

        assert!(workspace
            .search_symbols("removableWorkspaceValue", 10)
            .is_empty());
        assert!(workspace.document(&project.uri()).is_none());
    }

    #[test]
    fn resolves_macro_definition_across_workspace() {
        let project = TestProject::new();

        let source = concat!(
            "#define MAX_PLAYERS 100\n",
            "public OnGameModeInit()\n",
            "{\n",
            "    return MAX_PLAYERS;\n",
            "}\n",
        );

        let mut workspace = PawnWorkspaceIndex::new();

        project.open_workspace_document(&mut workspace, source, 1);
        project.index(&mut workspace, source, 1);

        let definition = workspace
            .definition_at(&project.uri(), position(3, 13))
            .unwrap();

        assert_eq!(definition.name, "MAX_PLAYERS");
        assert_eq!(definition.uri, normalize_uri(&project.uri()));

        let references = workspace.references_at(&project.uri(), position(3, 13), true);

        assert_eq!(references.len(), 2);

        assert!(references
            .iter()
            .any(|reference| { reference.is_declaration }));
    }
}
