//! Pawn Workspace Project Indexer.
//!
//! Координирует:
//! - рекурсивное сканирование проекта;
//! - чтение Pawn-файлов;
//! - fingerprint и incremental indexing;
//! - единый PawnAnalysisSession;
//! - Include Cache;
//! - Workspace Symbol/Reference/Dependency Index;
//! - сохранение результатов анализа для IntelliSense;
//! - синхронизацию открытых документов.
//!
//! Не зависит от Tauri и Frontend.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::diagnostics::{Diagnostic, SourcePosition};
use crate::pawn::lexer::Token;

use super::super::analysis::{PawnAnalysisOptions, PawnAnalysisResult, PawnAnalysisSession};

use super::super::include_index::IncludeIndexOptions;

use super::super::language_services::{PawnCompletionItem, PawnCompletionKind, PawnHoverInfo};

use super::document::{normalize_uri, path_to_uri, WorkspaceDocumentKind};

use super::project_scanner::{
    scan_pawn_project_with_cancel, PawnProjectFile, PawnProjectScanOptions,
};

use super::{PawnWorkspaceIndex, WorkspaceReferenceLocation, WorkspaceSymbolLocation};

/// Результат полного или инкрементального обновления проекта.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PawnProjectIndexReport {
    pub scanned_files: usize,
    pub indexed_files: usize,
    pub unchanged_files: usize,

    pub added_files: usize,
    pub changed_files: usize,
    pub removed_files: usize,

    pub failed_files: usize,

    pub total_bytes: u64,
    pub elapsed_ms: u64,

    pub workspace_generation: u64,

    pub truncated: bool,

    /// Человеко-читаемые ошибки чтения и анализа.
    pub issues: Vec<String>,
}

impl PawnProjectIndexReport {
    pub fn has_changes(&self) -> bool {
        self.added_files > 0
            || self.changed_files > 0
            || self.removed_files > 0
            || self.indexed_files > 0
    }
}

/// Отпечаток содержимого Pawn-файла.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileFingerprint {
    size: u64,
    modified: Option<std::time::SystemTime>,
    hash: u64,
}

impl FileFingerprint {
    fn from_bytes(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        let metadata = fs::metadata(path)
            .map_err(|error| format!("Не удалось получить metadata {}: {error}", path.display()))?;

        Ok(Self {
            size: bytes.len() as u64,
            modified: metadata.modified().ok(),
            hash: hash_bytes(bytes),
        })
    }
}

/// Подготовленный файл: сканер нашёл его, содержимое прочитано,
/// UTF-8 проверен, fingerprint вычислен.
struct PreparedPawnFile {
    file: PawnProjectFile,
    source: String,
    fingerprint: FileFingerprint,
}

/// Единый индексатор Pawn-проекта.
#[derive(Debug)]
pub struct PawnProjectIndexer {
    root: PathBuf,

    scan_options: PawnProjectScanOptions,

    session: PawnAnalysisSession,

    workspace: PawnWorkspaceIndex,

    /// Fingerprint успешно прочитанных файлов.
    fingerprints: HashMap<String, FileFingerprint>,

    /// Последние результаты анализа каждого корневого документа.
    analyses: HashMap<String, PawnAnalysisResult>,

    /// Время последней полной проверки содержимого файлов.
    last_full_hash: Instant,
}

impl PawnProjectIndexer {
    /// Создаёт индексатор с безопасными настройками по умолчанию.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        Self::with_options(
            root,
            PawnProjectScanOptions::default(),
            PawnAnalysisOptions::default(),
        )
    }

    /// Создаёт индексатор с дополнительными каталогами include.
    ///
    /// Используется при инициализации Workspace из ProjectManifest.
    /// Стандартные пути проекта по-прежнему добавляются в with_options().
    pub fn with_include_dirs(
        root: impl AsRef<Path>,
        include_dirs: Vec<PathBuf>,
    ) -> Result<Self, String> {
        let analysis_options = PawnAnalysisOptions {
            include_index: IncludeIndexOptions {
                include_dirs,
                ..IncludeIndexOptions::default()
            },
            ..PawnAnalysisOptions::default()
        };

        Self::with_options(root, PawnProjectScanOptions::default(), analysis_options)
    }

    /// Создаёт индексатор с пользовательскими настройками.
    pub fn with_options(
        root: impl AsRef<Path>,
        scan_options: PawnProjectScanOptions,
        mut analysis_options: PawnAnalysisOptions,
    ) -> Result<Self, String> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|error| format!("Не удалось определить корень Pawn-проекта: {error}"))?;

        if !root.is_dir() {
            return Err(format!(
                "Корень Pawn-проекта не является директорией: {}",
                root.display()
            ));
        }

        analysis_options.include_index.project_root = Some(root.clone());

        // Стандартные расположения include.
        //
        // Существующие пользовательские include_dirs сохраняются.
        for directory in [
            root.join("pawno/include"),
            root.join("include"),
            root.join("includes"),
        ] {
            if directory.is_dir()
                && !analysis_options
                    .include_index
                    .include_dirs
                    .contains(&directory)
            {
                analysis_options.include_index.include_dirs.push(directory);
            }
        }

        Ok(Self {
            root,
            scan_options,
            session: PawnAnalysisSession::new(analysis_options),
            workspace: PawnWorkspaceIndex::new(),
            fingerprints: HashMap::new(),
            analyses: HashMap::new(),
            last_full_hash: Instant::now(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn workspace(&self) -> &PawnWorkspaceIndex {
        &self.workspace
    }

    pub fn workspace_mut(&mut self) -> &mut PawnWorkspaceIndex {
        &mut self.workspace
    }

    pub fn indexed_analysis_count(&self) -> usize {
        self.analyses.len()
    }

    pub fn cached_include_file_count(&self) -> usize {
        self.session.cached_include_file_count()
    }

    /// Полное сканирование с инкрементальным обновлением индекса.
    pub fn index_project(&mut self) -> Result<PawnProjectIndexReport, String> {
        self.index_project_with_cancel(|| false)
    }

    /// Индексирует Workspace, проверяя отмену между файловыми операциями.
    pub fn index_project_with_cancel<F>(
        &mut self,
        is_cancelled: F,
    ) -> Result<PawnProjectIndexReport, String>
    where
        F: Fn() -> bool,
    {
        self.index_project_with_progress(is_cancelled, |_, _, _| {})
    }

    /// Индексирует Workspace и передаёт прогресс чтения/переиндексации.
    pub fn index_project_with_progress<F, P>(
        &mut self,
        is_cancelled: F,
        on_progress: P,
    ) -> Result<PawnProjectIndexReport, String>
    where
        F: Fn() -> bool,
        P: Fn(&str, usize, usize),
    {
        let started = Instant::now();

        let scan =
            scan_pawn_project_with_cancel(&self.root, self.scan_options.clone(), &is_cancelled)
                .map_err(|error| error.to_string())?;

        let mut report = PawnProjectIndexReport {
            scanned_files: scan.file_count(),
            total_bytes: scan.total_size_bytes(),
            truncated: scan.truncated,
            ..PawnProjectIndexReport::default()
        };

        for issue in &scan.issues {
            report
                .issues
                .push(format!("{}: {}", issue.path.display(), issue.message));
        }

        // Для каждого файла читаем содержимое и вычисляем fingerprint.
        //
        // Это позволяет обнаружить изменение, даже если размер файла
        // и время изменения файловой системы совпали.
        let mut prepared = HashMap::<String, PreparedPawnFile>::new();

        let mut seen_uris = HashSet::new();

        // Полную проверку хешей запускаем периодически.
        // В обычном режиме достаточно metadata.
        let verify_hashes = self.last_full_hash.elapsed() >= Duration::from_secs(30);

        if verify_hashes {
            self.last_full_hash = Instant::now();
        }

        for (file_index, file) in scan.files.iter().enumerate() {
            if is_cancelled() {
                return Err("Индексация Pawn Workspace отменена".to_string());
            }

            let processed_files = file_index + 1;
            if processed_files % 128 == 0 || processed_files == scan.files.len() {
                on_progress("reading", processed_files, scan.files.len());
            }

            seen_uris.insert(file.uri.clone());

            let metadata = match fs::metadata(&file.path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    report.failed_files += 1;
                    report.issues.push(format!(
                        "Не удалось получить metadata {}: {error}",
                        file.path.display()
                    ));
                    continue;
                }
            };

            let modified = metadata.modified().ok();
            let size = metadata.len();

            // В обычном цикле неизменённые файлы не читаем.
            if !verify_hashes
                && self
                    .fingerprints
                    .get(&file.uri)
                    .is_some_and(|previous| previous.size == size && previous.modified == modified)
            {
                report.unchanged_files += 1;
                continue;
            }

            let bytes = match fs::read(&file.path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    report.failed_files += 1;
                    report.issues.push(format!(
                        "Не удалось прочитать {}: {error}",
                        file.path.display()
                    ));
                    continue;
                }
            };

            let fingerprint = match FileFingerprint::from_bytes(&file.path, &bytes) {
                Ok(fingerprint) => fingerprint,
                Err(error) => {
                    report.failed_files += 1;
                    report.issues.push(error);
                    continue;
                }
            };

            let source = match String::from_utf8(bytes) {
                Ok(source) => source,
                Err(error) => {
                    report.failed_files += 1;
                    report.issues.push(format!(
                        "Файл {} содержит некорректный UTF-8: {error}",
                        file.path.display()
                    ));
                    continue;
                }
            };

            prepared.insert(
                file.uri.clone(),
                PreparedPawnFile {
                    file: file.clone(),
                    source,
                    fingerprint,
                },
            );
        }

        // ------------------------------------------------------------
        // 1. Определяем added / changed / unchanged.
        // ------------------------------------------------------------

        let mut added = Vec::<String>::new();
        let mut changed = Vec::<String>::new();

        let mut next_fingerprints = self.fingerprints.clone();

        for (uri, item) in &prepared {
            match self.fingerprints.get(uri) {
                None => {
                    added.push(uri.clone());
                    next_fingerprints.insert(uri.clone(), item.fingerprint.clone());
                }

                Some(previous) if previous == &item.fingerprint => {
                    report.unchanged_files += 1;
                }

                Some(_) => {
                    changed.push(uri.clone());
                    next_fingerprints.insert(uri.clone(), item.fingerprint.clone());
                }
            }
        }

        report.added_files = added.len();
        report.changed_files = changed.len();

        // ------------------------------------------------------------
        // 2. Определяем удалённые документы.
        // ------------------------------------------------------------
        //
        // Если сканирование ограничено или содержит проблемы доступа,
        // нельзя считать отсутствующие файлы удалёнными.
        //
        // Иначе недоступная директория могла бы очистить половину Workspace.

        let can_apply_removals = !scan.truncated && scan.issues.is_empty();

        let removed: Vec<String> = if can_apply_removals {
            self.fingerprints
                .keys()
                .filter(|uri| !seen_uris.contains(*uri))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        report.removed_files = removed.len();

        // ------------------------------------------------------------
        // 3. Формируем список документов для переиндексации.
        // ------------------------------------------------------------

        let mut reindex = HashSet::<String>::new();

        for uri in added.iter().chain(changed.iter()) {
            reindex.insert(uri.clone());

            for dependent in self.workspace.dependents_of(uri) {
                reindex.insert(dependent);
            }
        }

        // Изменение или удаление include-файла инвалидирует его cache.
        for uri in added.iter().chain(changed.iter()).chain(removed.iter()) {
            if let Some(document) = self.workspace.document(uri) {
                if let Some(path) = document.path.as_deref() {
                    self.session.invalidate_include(path);
                }
            }

            // Если файл новый, старый dependency graph ещё не знает
            // о нём: предыдущий анализ мог сообщать PAWN_INCLUDE_NOT_FOUND.
            //
            // Поэтому при добавлении .inc перепроверяем корневые .pwn.
            if added.contains(uri) {
                if let Some(item) = prepared.get(uri) {
                    if item.file.kind == WorkspaceDocumentKind::PawnInclude {
                        for candidate in prepared.values() {
                            if candidate.file.kind == WorkspaceDocumentKind::PawnSource {
                                reindex.insert(candidate.file.uri.clone());
                            }
                        }
                    }
                }
            }
        }

        // ------------------------------------------------------------
        // 4. Обрабатываем удалённые документы.
        // ------------------------------------------------------------

        for uri in &removed {
            let is_open = self
                .workspace
                .document(uri)
                .is_some_and(|document| document.is_open);

            // Открытый документ не удаляем из Workspace даже при удалении
            // файла на диске: текст редактора остаётся авторитетным.
            if is_open {
                report.issues.push(format!(
                    "Файл удалён с диска, но оставлен в Workspace, так как он открыт: {uri}"
                ));
                continue;
            }

            let affected = self.workspace.remove_document(uri);

            for affected_uri in affected {
                if affected_uri != *uri {
                    reindex.insert(affected_uri);
                }
            }

            self.analyses.remove(uri);
            next_fingerprints.remove(uri);
        }

        // ------------------------------------------------------------
        // 5. Повторно индексируем только затронутые документы.
        // ------------------------------------------------------------

        let mut reindex: Vec<String> = reindex.into_iter().collect();

        reindex.sort();

        let reindex_total = reindex.len();

        for (reindex_index, uri) in reindex.into_iter().enumerate() {
            if is_cancelled() {
                return Err("Индексация Pawn Workspace отменена".to_string());
            }

            let processed_documents = reindex_index + 1;
            if processed_documents % 8 == 0 || processed_documents == reindex_total {
                on_progress("indexing", processed_documents, reindex_total);
            }

            if let Some(item) = prepared.get(&uri) {
                let open_document = self.workspace.document(&uri);

                let (source, version) = match open_document {
                    Some(document) if document.is_open => {
                        let source = document
                            .text
                            .as_deref()
                            .map(str::to_owned)
                            .unwrap_or_else(|| item.source.clone());

                        (source, document.version.unwrap_or(0))
                    }

                    Some(document) => (item.source.clone(), document.version.unwrap_or(0)),

                    None => (item.source.clone(), 0),
                };

                match self.index_source(&item.file.path, source, version) {
                    Ok(()) => report.indexed_files += 1,

                    Err(error) => {
                        report.failed_files += 1;
                        report.issues.push(format!("{uri}: {error}"));

                        if let Some(previous) = self.fingerprints.get(&uri) {
                            next_fingerprints.insert(uri.clone(), previous.clone());
                        } else {
                            next_fingerprints.remove(&uri);
                        }
                    }
                }

                continue;
            }

            // Документ может быть неизменённым на диске, но нуждаться
            // в повторном анализе из-за изменения его include-зависимости.
            let previous_generation = self.workspace.generation();

            match self.reindex_uris(std::slice::from_ref(&uri)) {
                Ok(()) => {
                    if self.workspace.generation() != previous_generation {
                        report.indexed_files += 1;
                    }
                }

                Err(error) => {
                    report.failed_files += 1;
                    report.issues.push(format!("{uri}: {error}"));
                }
            }
        }

        self.fingerprints = next_fingerprints;

        report.workspace_generation = self.workspace.generation();

        report.elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;

        Ok(report)
    }

    /// Синхронизирует содержимое документа редактора с Workspace.
    ///
    /// Вызывается при didOpen/didChange.
    ///
    /// Версия должна монотонно увеличиваться для одного URI.
    pub fn sync_open_document(
        &mut self,
        path: impl AsRef<Path>,
        source: String,
        version: i64,
    ) -> Result<String, String> {
        let path = self.validate_project_file(path.as_ref())?;
        let uri = normalize_uri(&path_to_uri(&path));

        let existing = self.workspace.document(&uri).cloned();

        match existing {
            Some(document) if document.is_open => {
                let current_version = document.version.unwrap_or(0);

                if version < current_version {
                    return Err(format!(
                        "Устаревшая версия Pawn-документа: текущая {current_version}, получена {version}"
                    ));
                }

                if version == current_version {
                    if document.text.as_deref() == Some(source.as_str()) {
                        return Ok(uri);
                    }

                    return Err("Текст документа изменился без увеличения версии".into());
                }

                self.workspace
                    .update_document(&uri, source.clone(), version)
                    .map_err(|error| error.to_string())?;
            }

            _ => {
                self.workspace
                    .open_document(uri.clone(), path.clone(), source.clone(), version)
                    .map_err(|error| error.to_string())?;
            }
        }

        self.index_source(&path, source, version)?;

        // Изменение include-файла должно обновить все его зависимости.
        self.refresh_include_overrides();

        let dependents = self.workspace.dependents_of(&uri);

        self.reindex_uris(&dependents)?;

        Ok(uri)
    }

    /// Закрывает документ редактора.
    ///
    /// Несохранённые изменения больше не используются.
    /// После закрытия повторно загружается версия с диска.
    pub fn close_open_document(&mut self, uri: &str) -> Result<(), String> {
        let uri = normalize_uri(uri);

        let path = self
            .workspace
            .document(&uri)
            .and_then(|document| document.path.clone());

        let affected = self.workspace.affected_documents(&uri);

        self.workspace.close_document(&uri);

        self.refresh_include_overrides();

        if let Some(path) = path {
            if path.is_file() {
                let source = fs::read_to_string(&path).map_err(|error| {
                    format!("Не удалось перечитать {}: {error}", path.display())
                })?;

                let version = self
                    .workspace
                    .document(&uri)
                    .and_then(|document| document.version)
                    .unwrap_or(0);

                self.index_source(&path, source, version)?;
            }
        }

        let dependents: Vec<_> = affected
            .into_iter()
            .filter(|affected_uri| affected_uri != &uri)
            .collect();

        self.reindex_uris(&dependents)?;

        Ok(())
    }

    /// Completion по текущему документу и всему Workspace.
    ///
    /// Приоритет:
    /// 1. Локальные и глобальные символы текущего документа.
    /// 2. Символы подключённых include.
    /// 3. Символы остальных документов проекта.
    pub fn completions_at(
        &self,
        uri: &str,
        position: SourcePosition,
        prefix: Option<&str>,
    ) -> Vec<PawnCompletionItem> {
        let uri = normalize_uri(uri);

        let mut result = self
            .analyses
            .get(&uri)
            .map(|analysis| analysis.completions_at(position, prefix))
            .unwrap_or_default();

        let mut names: HashSet<String> = result.iter().map(|item| item.label.clone()).collect();

        let query = prefix.unwrap_or("");

        // Глобальные символы Workspace.
        for symbol in self.workspace.search_symbols(query, 256) {
            if !symbol.name.starts_with(query) && !query.is_empty() {
                continue;
            }

            if !names.insert(symbol.name.clone()) {
                continue;
            }

            result.push(PawnCompletionItem {
                label: symbol.name.clone(),
                kind: if symbol.is_macro() {
                    PawnCompletionKind::Macro
                } else {
                    PawnCompletionKind::Variable
                },
                detail: symbol.detail.clone(),
                insert_text: symbol.name.clone(),
                is_external: symbol.is_external || symbol.uri != uri,
            });
        }

        result.sort_by(|left, right| {
            left.label
                .cmp(&right.label)
                .then_with(|| left.is_external.cmp(&right.is_external))
        });

        result
    }

    /// Возвращает диагностики конкретного Pawn-документа.
    ///
    /// Диагностики других файлов, подключённых через include,
    /// не попадают в Problems текущего документа.
    pub fn diagnostics_at(&self, uri: &str) -> Vec<Diagnostic> {
        let uri = normalize_uri(uri);

        self.analyses
            .get(&uri)
            .map(|analysis| analysis.diagnostics_for_uri(&uri).cloned().collect())
            .unwrap_or_default()
    }

    /// Возвращает токены Lexer для подсветки исходного кода.
    ///
    /// Координаты токенов используют UTF-16 SourceRange.
    /// Это позволяет Frontend корректно отображать подсветку
    /// даже при наличии Unicode-символов в комментариях и строках.
    pub fn syntax_tokens_at(&self, uri: &str) -> Vec<Token> {
        let uri = normalize_uri(uri);

        self.analyses
            .get(&uri)
            .map(|analysis| analysis.lex.tokens.clone())
            .unwrap_or_default()
    }

    /// Hover для текущего документа.
    pub fn hover_at(&self, uri: &str, position: SourcePosition) -> Option<PawnHoverInfo> {
        let uri = normalize_uri(uri);

        self.analyses
            .get(&uri)
            .and_then(|analysis| analysis.hover_at(position))
    }

    /// Go to Definition по всему Workspace.
    pub fn definition_at(
        &self,
        uri: &str,
        position: SourcePosition,
    ) -> Option<WorkspaceSymbolLocation> {
        self.workspace.definition_at(uri, position)
    }

    /// Find References по всему Workspace.
    pub fn references_at(
        &self,
        uri: &str,
        position: SourcePosition,
        include_declaration: bool,
    ) -> Vec<WorkspaceReferenceLocation> {
        self.workspace
            .references_at(uri, position, include_declaration)
    }

    /// Поиск символов по всему проекту.
    pub fn search_symbols(&self, query: &str, limit: usize) -> Vec<super::WorkspaceSymbol> {
        self.workspace
            .search_symbols(query, limit)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Возвращает страницу символов Include Index.
    ///
    /// Workspace уже содержит рекурсивно подключённые .inc,
    /// поэтому повторно запускать Include Parser не требуется.
    pub fn search_include_symbols(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<super::WorkspaceSymbol>, usize) {
        let (symbols, total) = self.workspace.search_include_symbols(query, offset, limit);

        (symbols.into_iter().cloned().collect(), total)
    }

    /// Возвращает страницу вызываемых Pawn-функций из .inc.
    ///
    /// Индексация не запускается повторно:
    /// используем уже построенный Workspace Symbol Index.
    pub fn search_include_callable_symbols(
        &self,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> (Vec<super::WorkspaceSymbol>, usize) {
        let (symbols, total) = self
            .workspace
            .search_include_callable_symbols(query, offset, limit);

        (symbols.into_iter().cloned().collect(), total)
    }

    // ========================================================================
    // INTERNAL
    // ========================================================================

    fn validate_project_file(&self, path: &Path) -> Result<PathBuf, String> {
        let canonical = path
            .canonicalize()
            .map_err(|error| format!("Некорректный путь Pawn-файла: {error}"))?;

        if !canonical.starts_with(&self.root) {
            return Err("Pawn-файл находится за пределами активного проекта".into());
        }

        if !canonical.is_file() {
            return Err("Pawn-путь не является файлом".into());
        }

        match WorkspaceDocumentKind::from_path(&canonical) {
            WorkspaceDocumentKind::PawnSource | WorkspaceDocumentKind::PawnInclude => Ok(canonical),

            WorkspaceDocumentKind::Other => Err("Поддерживаются только файлы .pwn и .inc".into()),
        }
    }

    fn index_source(&mut self, path: &Path, source: String, version: i64) -> Result<(), String> {
        let uri = normalize_uri(&path_to_uri(path));

        if self.workspace.document(&uri).is_none() {
            self.workspace
                .register_disk_document(uri.clone(), path.to_path_buf());
        }

        self.refresh_include_overrides();

        let analysis = self.session.analyze(&source, uri.clone(), path);

        self.workspace
            .index_analysis(&analysis, version)
            .map_err(|error| error.to_string())?;

        self.analyses.insert(uri, analysis);

        Ok(())
    }

    /// Перечитывает overlay открытых .inc из Workspace.
    fn refresh_include_overrides(&mut self) {
        let overrides = self
            .workspace
            .documents()
            .into_iter()
            .filter(|document| {
                document.is_open && document.kind == WorkspaceDocumentKind::PawnInclude
            })
            .filter_map(|document| {
                let path = document.path.clone()?;
                let text = document.text.as_deref()?.to_owned();

                Some((path, text))
            })
            .collect();

        self.session.set_include_overrides(overrides);
    }

    /// Переиндексирует заданные URI по актуальным источникам.
    ///
    /// Для открытого документа берётся текст редактора.
    /// Для закрытого — файл с диска.
    fn reindex_uris(&mut self, uris: &[String]) -> Result<(), String> {
        let mut sorted = uris.to_vec();

        sorted.sort();
        sorted.dedup();

        for uri in sorted {
            let Some(document) = self.workspace.document(&uri) else {
                continue;
            };

            let Some(path) = document.path.clone() else {
                continue;
            };

            let version = document.version.unwrap_or(0);

            let source = if document.is_open {
                document
                    .text
                    .as_deref()
                    .map(str::to_owned)
                    .map(Ok)
                    .unwrap_or_else(|| fs::read_to_string(&path))
            } else {
                fs::read_to_string(&path)
            };

            let source = match source {
                Ok(source) => source,
                Err(error) => {
                    // Один недоступный документ не должен останавливать
                    // переиндексацию остальных.
                    let _ = error;
                    continue;
                }
            };

            self.index_source(&path, source, version)?;
        }

        Ok(())
    }
}

/// FNV-1a 64-bit.
///
/// Достаточно для обнаружения изменений содержимого в локальном
/// индексе. Это не криптографическая контрольная сумма.
fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;

    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }

    hash
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::diagnostics::SourcePosition;
    use crate::pawn::lexer::TokenKind;

    use super::PawnProjectIndexer;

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
                "samp_engine_project_indexer_{}_{}_{}",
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

        fn main_file(&self) -> PathBuf {
            self.root.join("main.pwn")
        }

        fn include_file(&self) -> PathBuf {
            self.root.join("include/api.inc")
        }

        fn write_main(&self, source: &str) {
            fs::write(self.main_file(), source).unwrap();
        }

        fn write_include(&self, source: &str) {
            fs::write(self.include_file(), source).unwrap();
        }

        fn indexer(&self) -> PawnProjectIndexer {
            PawnProjectIndexer::new(&self.root).unwrap()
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

    const MAIN_SOURCE: &str = concat!(
        "#include <api>\n",
        "public OnGameModeInit()\n",
        "{\n",
        "    return 1;\n",
        "}\n",
    );

    #[test]
    fn indexes_pwn_and_include_files() {
        let project = TestProject::new();

        project.write_main(MAIN_SOURCE);
        project.write_include("native GivePlayerMoney(playerid, money);\n");

        let mut indexer = project.indexer();

        let report = indexer.index_project().unwrap();

        assert_eq!(report.scanned_files, 2);
        assert_eq!(report.indexed_files, 2);
        assert_eq!(report.added_files, 2);
        assert_eq!(report.failed_files, 0);

        let symbols = indexer.search_symbols("GivePlayerMoney", 10);

        assert!(symbols
            .iter()
            .any(|symbol| { symbol.name == "GivePlayerMoney" }));
    }

    #[test]
    fn unchanged_files_are_not_reindexed() {
        let project = TestProject::new();

        project.write_main(MAIN_SOURCE);
        project.write_include("native GivePlayerMoney(playerid, money);\n");

        let mut indexer = project.indexer();

        let first = indexer.index_project().unwrap();

        assert_eq!(first.indexed_files, 2);

        let second = indexer.index_project().unwrap();

        assert_eq!(second.scanned_files, 2);
        assert_eq!(second.indexed_files, 0);
        assert_eq!(second.unchanged_files, 2);
        assert_eq!(second.changed_files, 0);
        assert_eq!(second.removed_files, 0);
    }

    #[test]
    fn changed_include_reindexes_dependent_pawn_documents() {
        let project = TestProject::new();

        project.write_main(MAIN_SOURCE);
        project.write_include("native OldIncludeFunction();\n");

        let mut indexer = project.indexer();

        indexer.index_project().unwrap();

        assert!(!indexer.search_symbols("OldIncludeFunction", 10).is_empty());

        project.write_include("native NewIncludeFunctionWithLongerName();\n");

        let report = indexer.index_project().unwrap();

        assert_eq!(report.changed_files, 1);
        assert!(report.indexed_files >= 2);

        let new_symbols = indexer.search_symbols("NewIncludeFunctionWithLongerName", 10);

        assert!(new_symbols
            .iter()
            .any(|symbol| { symbol.name == "NewIncludeFunctionWithLongerName" }));

        assert!(indexer.search_symbols("OldIncludeFunction", 10).is_empty());
    }

    #[test]
    fn unsaved_open_include_is_used_by_dependent_documents() {
        let project = TestProject::new();

        project.write_main(MAIN_SOURCE);
        project.write_include("native DiskOnlyFunction();\n");

        let mut indexer = project.indexer();

        indexer.index_project().unwrap();

        let include_path = project.include_file();

        indexer
            .sync_open_document(
                &include_path,
                "native BufferOnlyFunction();\n".to_string(),
                1,
            )
            .unwrap();

        let main_uri = super::super::document::path_to_uri(&project.main_file());

        let completions = indexer.completions_at(&main_uri, position(3, 4), Some("BufferOnly"));

        assert!(completions
            .iter()
            .any(|item| { item.label == "BufferOnlyFunction" }));

        assert!(completions
            .iter()
            .all(|item| { item.label != "DiskOnlyFunction" }));
    }

    #[test]
    fn disk_changes_do_not_overwrite_open_document_text() {
        let project = TestProject::new();

        project.write_main("new diskInitialValue;\n");
        project.write_include("");

        let mut indexer = project.indexer();

        indexer.index_project().unwrap();

        indexer
            .sync_open_document(
                project.main_file(),
                "new unsavedEditorValue;\n".to_string(),
                1,
            )
            .unwrap();

        // Внешний редактор или другая программа изменила файл на диске.
        project.write_main("new externalDiskValue;\n");

        let report = indexer.index_project().unwrap();

        assert_eq!(report.changed_files, 1);

        let main_uri = super::super::document::path_to_uri(&project.main_file());

        let completions = indexer.completions_at(&main_uri, position(0, 4), Some("unsaved"));

        assert!(completions
            .iter()
            .any(|item| { item.label == "unsavedEditorValue" }));

        let external = indexer.completions_at(&main_uri, position(0, 4), Some("externalDisk"));

        assert!(external.is_empty());
    }

    #[test]
    fn closing_document_reloads_disk_content() {
        let project = TestProject::new();

        project.write_main("new initialValue;\n");
        project.write_include("");

        let mut indexer = project.indexer();

        indexer.index_project().unwrap();

        indexer
            .sync_open_document(project.main_file(), "new unsavedValue;\n".to_string(), 1)
            .unwrap();

        project.write_main("new savedDiskValue;\n");

        let main_uri = super::super::document::path_to_uri(&project.main_file());

        indexer.close_open_document(&main_uri).unwrap();

        let completions = indexer.completions_at(&main_uri, position(0, 4), Some("savedDisk"));

        assert!(completions
            .iter()
            .any(|item| { item.label == "savedDiskValue" }));
    }

    #[test]
    fn resolves_includes_from_additional_configured_directories() {
        let project = TestProject::new();

        let custom_include_dir = project.root.join("custom_includes");

        fs::create_dir_all(&custom_include_dir).unwrap();

        fs::write(
            custom_include_dir.join("custom_api.inc"),
            "native CustomConfiguredFunction(playerid);\n",
        )
        .unwrap();

        project.write_main(
            "#include <custom_api>\n\
             public OnGameModeInit()\n\
             {\n\
                 CustomConfiguredFunction(0);\n\
                 return 1;\n\
             }\n",
        );

        let mut indexer =
            PawnProjectIndexer::with_include_dirs(&project.root, vec![custom_include_dir]).unwrap();

        let report = indexer.index_project().unwrap();

        assert_eq!(report.failed_files, 0);

        let symbols = indexer.search_symbols("CustomConfiguredFunction", 10);

        assert!(symbols
            .iter()
            .any(|symbol| { symbol.name == "CustomConfiguredFunction" }));
    }

    #[test]
    fn exposes_diagnostics_and_syntax_tokens_for_open_document() {
        let project = TestProject::new();

        let source = concat!(
            "public OnGameModeInit()\n",
            "{\n",
            "    return missingDiagnosticSymbol;\n",
            "}\n",
        );

        project.write_main(source);
        project.write_include("");

        let mut indexer = project.indexer();

        indexer
            .sync_open_document(project.main_file(), source.to_string(), 1)
            .unwrap();

        let uri = super::super::document::normalize_uri(&super::super::document::path_to_uri(
            &project.main_file(),
        ));

        // Проверяем, что Semantic Analyzer передал диагностику
        // об использовании необъявленного символа.
        let diagnostics = indexer.diagnostics_at(&uri);

        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_UNDEFINED_SYMBOL" }),
            "Диагностика необъявленного символа должна присутствовать"
        );

        // Документальный Problems не должен получать диагностики
        // посторонних файлов Workspace.
        assert!(diagnostics.iter().all(|diagnostic| {
            diagnostic
                .location
                .as_ref()
                .is_some_and(|location| location.uri == uri)
        }));

        // Проверяем, что Lexer-токены доступны через Workspace.
        let tokens = indexer.syntax_tokens_at(&uri);

        assert!(
            tokens.iter().any(|token| {
                token.lexeme == "public" && matches!(token.kind, TokenKind::Keyword(_))
            }),
            "Ключевые слова должны сохранять тип токена"
        );

        assert!(
            tokens.iter().any(|token| {
                token.lexeme == "missingDiagnosticSymbol"
                    && matches!(token.kind, TokenKind::Identifier)
            }),
            "Идентификаторы должны сохранять тип токена"
        );
    }
}
