//! Pawn Include Index.
//!
//! Индексирует внешние Pawn-файлы и их зависимости.
//!
//! Поддерживает:
//! - #include;
//! - #tryinclude;
//! - относительные и угловые пути;
//! - рекурсивное разрешение зависимостей;
//! - обнаружение циклических include;
//! - native / forward / function / variable / enum;
//! - параметры функций;
//! - #define;
//! - кэширование разобранных .inc-файлов;
//! - инвалидацию кэша;
//! - диагностику отсутствующих include.
//!
//! Модуль не зависит от Tauri и Frontend.
//!
//! Важно:
//! Include Index пока не реализует полноценный препроцессор Pawn.
//! Условные ветки #if/#else и раскрытие #define будут отдельным этапом.
//! Сейчас индексируются найденные include-директивы независимо
//! от условий препроцессора.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
    SourcePosition, SourceRange,
};

use super::ast::{Declaration, FunctionPrototype, Parameter};
use super::lexer::{lex, PreprocessorDirective, TokenKind};
use super::parser::parse_source;
use super::symbols::{build_symbol_table, SymbolKind, SymbolModifiers, SymbolTable};

// ============================================================================
// PUBLIC TYPES
// ============================================================================

/// Способ записи пути в include-директиве.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IncludePathStyle {
    /// #include <a_samp>
    Angle,

    /// #include "local"
    Quoted,

    /// #include local
    Bare,
}

/// Тип include-директивы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IncludeDirectiveKind {
    Include,
    TryInclude,
}

/// Найденная include-директива.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeDirective {
    pub target: String,
    pub kind: IncludeDirectiveKind,
    pub style: IncludePathStyle,
    pub range: SourceRange,
}

/// Состояние разрешения зависимости.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IncludeResolutionStatus {
    /// Файл успешно разрешён.
    Resolved,

    /// Файл не найден.
    Missing,

    /// Обнаружен цикл включений.
    Cycle,

    /// Превышена максимальная глубина.
    DepthLimit,

    /// Превышен максимальный размер индекса.
    FileLimit,
}

/// Связь между двумя Pawn-файлами.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeDependency {
    pub from: PathBuf,
    pub requested: String,
    pub to: Option<PathBuf>,
    pub kind: IncludeDirectiveKind,
    pub status: IncludeResolutionStatus,
    pub range: SourceRange,
}

/// Параметр индексированной функции.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPawnParameter {
    pub name: String,
    pub tag: Option<String>,
    pub dimensions: usize,
    pub is_const: bool,
    pub is_reference: bool,
    pub is_variadic: bool,
    pub has_default: bool,
}

impl From<&Parameter> for IndexedPawnParameter {
    fn from(parameter: &Parameter) -> Self {
        Self {
            name: parameter.name.clone(),
            tag: parameter.tag.clone(),
            dimensions: parameter.dimensions.len(),
            is_const: parameter.is_const,
            is_reference: parameter.is_reference,
            is_variadic: parameter.is_variadic,
            has_default: parameter.default_value.is_some(),
        }
    }
}

/// Pawn-символ, экспортируемый индексируемым файлом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPawnSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub tag: Option<String>,
    pub dimensions: usize,
    pub modifiers: SymbolModifiers,

    /// Параметры для Function / Native / Forward.
    pub parameters: Vec<IndexedPawnParameter>,

    /// true, если символ имеет определение, а не только prototype.
    pub is_definition: bool,

    /// Файл, в котором объявлен символ.
    pub source_file: PathBuf,

    /// Диапазон объявления.
    pub range: SourceRange,
}

/// Индексированная директива #define.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedPawnMacro {
    pub name: String,

    /// Параметры function-like macro.
    ///
    /// Например:
    /// #define IsValidPlayer(%0) (0 <= %0)
    ///
    /// В этом случае parameters = Some("%0").
    pub parameters: Option<String>,

    /// Тело макроса.
    pub value: String,

    pub source_file: PathBuf,
    pub range: SourceRange,
}

/// Индексированный Pawn-файл.
#[derive(Debug, Clone)]
pub struct IndexedPawnFile {
    pub path: PathBuf,
    pub is_root: bool,

    pub symbols: Vec<IndexedPawnSymbol>,
    pub macros: Vec<IndexedPawnMacro>,
    pub includes: Vec<IncludeDirective>,

    /// Диагностики построения Symbol Table.
    pub diagnostics: Vec<Diagnostic>,
}

/// Настройки Include Index.
#[derive(Debug, Clone)]
pub struct IncludeIndexOptions {
    /// Корень проекта.
    ///
    /// Используется для разрешения относительных include_dirs
    /// и ограничения поиска путей внутри доступной области.
    pub project_root: Option<PathBuf>,

    /// Каталоги поиска include.
    ///
    /// Например:
    /// - project/pawno/include;
    /// - project/include;
    /// - project/includes.
    pub include_dirs: Vec<PathBuf>,

    /// Максимальная глубина рекурсивного include.
    ///
    /// Корневой файл имеет глубину 0.
    pub max_depth: usize,

    /// Максимальное количество индексируемых файлов,
    /// включая корневой файл.
    pub max_files: usize,

    /// Включать ли синтаксические диагностики из .inc.
    ///
    /// По умолчанию false, поскольку стандартные Pawn include
    /// могут содержать конструкции препроцессора, которые
    /// ещё не поддерживаются текущим Parser.
    pub report_parse_diagnostics: bool,
}

impl Default for IncludeIndexOptions {
    fn default() -> Self {
        Self {
            project_root: None,
            include_dirs: Vec::new(),
            max_depth: 32,
            max_files: 512,
            report_parse_diagnostics: false,
        }
    }
}

/// Результат построения Include Index.
#[derive(Debug, Clone)]
pub struct IncludeIndexResult {
    pub root_path: PathBuf,

    /// Корневой файл находится первым.
    pub files: Vec<IndexedPawnFile>,

    pub dependencies: Vec<IncludeDependency>,

    pub diagnostics: Vec<Diagnostic>,
}

impl IncludeIndexResult {
    /// Возвращает количество успешно индексированных файлов.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Возвращает количество внешних файлов, без корневого.
    pub fn external_file_count(&self) -> usize {
        self.files.iter().filter(|file| !file.is_root).count()
    }

    /// Возвращает общее количество символов.
    pub fn symbol_count(&self) -> usize {
        self.files.iter().map(|file| file.symbols.len()).sum()
    }

    /// Возвращает количество символов из include-файлов.
    pub fn external_symbol_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| !file.is_root)
            .map(|file| file.symbols.len())
            .sum()
    }

    /// Ищет символы по имени во всех индексированных файлах.
    ///
    /// Может вернуть несколько результатов, если разные include
    /// объявили символы с одинаковыми именами.
    pub fn find_symbols<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = (&'a IndexedPawnFile, &'a IndexedPawnSymbol)> + 'a {
        self.files.iter().flat_map(move |file| {
            file.symbols
                .iter()
                .filter(move |symbol| symbol.name == name)
                .map(move |symbol| (file, symbol))
        })
    }

    /// Ищет только во внешних include-файлах.
    pub fn find_external_symbols<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = (&'a IndexedPawnFile, &'a IndexedPawnSymbol)> + 'a {
        self.files
            .iter()
            .filter(|file| !file.is_root)
            .flat_map(move |file| {
                file.symbols
                    .iter()
                    .filter(move |symbol| symbol.name == name)
                    .map(move |symbol| (file, symbol))
            })
    }

    /// Возвращает первое найденное объявление символа.
    pub fn lookup_symbol(&self, name: &str) -> Option<&IndexedPawnSymbol> {
        self.find_symbols(name).next().map(|(_, symbol)| symbol)
    }

    /// Возвращает первое внешнее объявление символа.
    pub fn lookup_external_symbol(&self, name: &str) -> Option<&IndexedPawnSymbol> {
        self.find_external_symbols(name)
            .next()
            .map(|(_, symbol)| symbol)
    }

    /// Ищет макрос по имени.
    ///
    /// При нескольких объявлениях возвращается последнее
    /// найденное объявление в порядке обхода файлов.
    pub fn lookup_macro(&self, name: &str) -> Option<&IndexedPawnMacro> {
        self.files
            .iter()
            .flat_map(|file| file.macros.iter())
            .filter(|macro_decl| macro_decl.name == name)
            .last()
    }

    /// Возвращает все макросы с таким именем.
    pub fn find_macros<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a IndexedPawnMacro> + 'a {
        self.files
            .iter()
            .flat_map(|file| file.macros.iter())
            .filter(move |macro_decl| macro_decl.name == name)
    }

    /// Проверяет, есть ли ошибки.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    /// Возвращает количество ошибок.
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
            .count()
    }

    /// Возвращает количество предупреждений.
    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
            .count()
    }

    /// Проверяет, был ли путь успешно проиндексирован.
    pub fn contains_file(&self, path: &Path) -> bool {
        let target = normalize_path(path);

        self.files
            .iter()
            .any(|file| normalize_path(&file.path) == target)
    }

    /// Возвращает зависимости, которые не удалось разрешить.
    pub fn unresolved_dependencies(&self) -> impl Iterator<Item = &IncludeDependency> {
        self.dependencies
            .iter()
            .filter(|dependency| dependency.status == IncludeResolutionStatus::Missing)
    }
}

// ============================================================================
// CACHE
// ============================================================================

#[derive(Debug, Clone)]
struct FileFingerprint {
    modified: Option<SystemTime>,
    length: u64,
}

impl FileFingerprint {
    fn from_path(path: &Path) -> Result<Self, String> {
        let metadata = fs::metadata(path)
            .map_err(|error| format!("Не удалось получить metadata {}: {error}", path.display()))?;

        Ok(Self {
            modified: metadata.modified().ok(),
            length: metadata.len(),
        })
    }

    fn matches(&self, other: &Self) -> bool {
        self.length == other.length && self.modified == other.modified
    }
}

#[derive(Debug, Clone)]
struct CachedPawnFile {
    fingerprint: FileFingerprint,
    indexed_file: IndexedPawnFile,
}

/// Кэш разобранных include-файлов.
///
/// Корневой документ не помещается в этот кэш, потому что
/// редактор может передавать несохранённый текст.
#[derive(Debug, Default)]
pub struct IncludeIndexCache {
    entries: HashMap<PathBuf, CachedPawnFile>,
}

impl IncludeIndexCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Количество файлов в кэше.
    pub fn cached_file_count(&self) -> usize {
        self.entries.len()
    }

    /// Полностью очищает кэш.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Удаляет один файл из кэша.
    pub fn invalidate(&mut self, path: impl AsRef<Path>) {
        let path = normalize_path(path.as_ref());

        self.entries.remove(&path);
    }

    /// Проверяет, находится ли файл в кэше.
    pub fn contains(&self, path: impl AsRef<Path>) -> bool {
        let path = normalize_path(path.as_ref());

        self.entries.contains_key(&path)
    }
}

// ============================================================================
// PUBLIC ENTRY POINT
// ============================================================================

/// Строит Include Index для Pawn-документа.
///
/// `root_source` может содержать несохранённые изменения редактора.
///
/// `root_path` используется для определения директории корневого файла.
///
/// `options.include_dirs` задаёт дополнительные каталоги поиска.
///
/// `cache` сохраняет разобранные include-файлы между вызовами.
pub fn build_include_index(
    root_source: &str,
    root_path: impl AsRef<Path>,
    options: IncludeIndexOptions,
    cache: &mut IncludeIndexCache,
) -> IncludeIndexResult {
    let root_path = normalize_path(root_path.as_ref());

    let mut builder = IncludeIndexBuilder::new(root_path.clone(), options, cache);

    builder.build(root_source);

    builder.result
}

// ============================================================================
// BUILDER
// ============================================================================

struct IncludeIndexBuilder<'a> {
    root_path: PathBuf,
    project_root: PathBuf,

    include_dirs: Vec<PathBuf>,

    options: IncludeIndexOptions,

    cache: &'a mut IncludeIndexCache,

    result: IncludeIndexResult,

    visited: HashSet<PathBuf>,
    visiting: HashSet<PathBuf>,
}

impl<'a> IncludeIndexBuilder<'a> {
    fn new(
        root_path: PathBuf,
        options: IncludeIndexOptions,
        cache: &'a mut IncludeIndexCache,
    ) -> Self {
        let root_parent = root_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        let project_root = options
            .project_root
            .as_ref()
            .map(|path| normalize_path(path))
            .unwrap_or_else(|| normalize_path(&root_parent));

        let include_dirs = options
            .include_dirs
            .iter()
            .map(|path| {
                if path.is_absolute() {
                    normalize_path(path)
                } else {
                    normalize_path(&project_root.join(path))
                }
            })
            .collect();

        Self {
            root_path: root_path.clone(),
            project_root,
            include_dirs,
            options,
            cache,
            result: IncludeIndexResult {
                root_path,
                files: Vec::new(),
                dependencies: Vec::new(),
                diagnostics: Vec::new(),
            },
            visited: HashSet::new(),
            visiting: HashSet::new(),
        }
    }

    fn build(&mut self, root_source: &str) {
        let root_key = normalize_path(&self.root_path);

        self.visited.insert(root_key.clone());
        self.visiting.insert(root_key.clone());

        let root_file = parse_indexed_file(
            root_source,
            &self.root_path,
            true,
            self.options.report_parse_diagnostics,
        );

        self.process_file(root_file, 0);

        self.visiting.remove(&root_key);
    }

    // ========================================================================
    // FILE PROCESSING
    // ========================================================================

    fn process_file(&mut self, file: IndexedPawnFile, depth: usize) {
        self.result.diagnostics.extend(file.diagnostics.iter().cloned());

        let directives = file.includes.clone();

        let source_path = file.path.clone();

        self.result.files.push(file);

        for directive in directives {
            self.process_include(&source_path, directive, depth);
        }
    }

    fn process_include(
        &mut self,
        source_file: &Path,
        directive: IncludeDirective,
        depth: usize,
    ) {
        let Some(resolved_path) = self.resolve_include_path(source_file, &directive) else {
            self.result.dependencies.push(IncludeDependency {
                from: source_file.to_path_buf(),
                requested: directive.target.clone(),
                to: None,
                kind: directive.kind,
                status: IncludeResolutionStatus::Missing,
                range: directive.range,
            });

            if directive.kind == IncludeDirectiveKind::Include {
                self.report(
                    DiagnosticSeverity::Error,
                    "PAWN_INCLUDE_NOT_FOUND",
                    format!(
                        "Не удалось найти include-файл `{}`",
                        directive.target
                    ),
                    source_file,
                    directive.range,
                );
            }

            return;
        };

        let key = normalize_path(&resolved_path);

        if self.visiting.contains(&key) {
            self.result.dependencies.push(IncludeDependency {
                from: source_file.to_path_buf(),
                requested: directive.target.clone(),
                to: Some(resolved_path.clone()),
                kind: directive.kind,
                status: IncludeResolutionStatus::Cycle,
                range: directive.range,
            });

            self.report(
                DiagnosticSeverity::Warning,
                "PAWN_INCLUDE_CYCLE",
                format!(
                    "Обнаружен циклический include `{}`",
                    directive.target
                ),
                source_file,
                directive.range,
            );

            return;
        }

        // Один и тот же файл может подключаться из нескольких мест.
        // Индексируем его один раз, но сохраняем каждую зависимость.
        if self.visited.contains(&key) {
            self.result.dependencies.push(IncludeDependency {
                from: source_file.to_path_buf(),
                requested: directive.target,
                to: Some(resolved_path),
                kind: directive.kind,
                status: IncludeResolutionStatus::Resolved,
                range: directive.range,
            });

            return;
        }

        if depth >= self.options.max_depth {
            self.result.dependencies.push(IncludeDependency {
                from: source_file.to_path_buf(),
                requested: directive.target.clone(),
                to: Some(resolved_path),
                kind: directive.kind,
                status: IncludeResolutionStatus::DepthLimit,
                range: directive.range,
            });

            self.report(
                DiagnosticSeverity::Warning,
                "PAWN_INCLUDE_DEPTH_LIMIT",
                format!(
                    "Превышена максимальная глубина include: {}",
                    self.options.max_depth
                ),
                source_file,
                directive.range,
            );

            return;
        }

        let max_files = self.options.max_files.max(1);

        if self.result.files.len() >= max_files {
            self.result.dependencies.push(IncludeDependency {
                from: source_file.to_path_buf(),
                requested: directive.target.clone(),
                to: Some(resolved_path),
                kind: directive.kind,
                status: IncludeResolutionStatus::FileLimit,
                range: directive.range,
            });

            self.report(
                DiagnosticSeverity::Warning,
                "PAWN_INCLUDE_FILE_LIMIT",
                format!(
                    "Превышен лимит индексируемых файлов: {max_files}"
                ),
                source_file,
                directive.range,
            );

            return;
        }

        self.result.dependencies.push(IncludeDependency {
            from: source_file.to_path_buf(),
            requested: directive.target,
            to: Some(resolved_path.clone()),
            kind: directive.kind,
            status: IncludeResolutionStatus::Resolved,
            range: directive.range,
        });

        self.visited.insert(key.clone());
        self.visiting.insert(key.clone());

        match self.load_cached_file(&resolved_path) {
            Ok(indexed_file) => {
                self.process_file(indexed_file, depth + 1);
            }

            Err(error) => {
                self.report(
                    DiagnosticSeverity::Error,
                    "PAWN_INCLUDE_READ_ERROR",
                    error,
                    source_file,
                    directive.range,
                );
            }
        }

        self.visiting.remove(&key);
    }

    // ========================================================================
    // PATH RESOLUTION
    // ========================================================================

    fn resolve_include_path(
        &self,
        source_file: &Path,
        directive: &IncludeDirective,
    ) -> Option<PathBuf> {
        let target = directive.target.replace('\\', "/");
        let requested = PathBuf::from(target);

        let mut bases = Vec::new();

        let source_parent = source_file
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        match directive.style {
            IncludePathStyle::Quoted | IncludePathStyle::Bare => {
                bases.push(source_parent.clone());
                bases.extend(self.include_dirs.iter().cloned());
            }

            IncludePathStyle::Angle => {
                bases.extend(self.include_dirs.iter().cloned());
                bases.push(source_parent.clone());
            }
        }

        let mut allowed_roots = vec![
            self.project_root.clone(),
            source_parent,
        ];

        allowed_roots.extend(self.include_dirs.iter().cloned());

        if requested.is_absolute() {
            let mut candidates = Vec::new();

            if requested.extension().is_none() {
                candidates.push(requested.with_extension("inc"));
            }

            candidates.push(requested);

            return candidates
                .iter()
                .find_map(|candidate| {
                    self.validate_candidate(candidate, &allowed_roots)
                });
        }

        let mut seen_candidates = HashSet::new();

        for base in bases {
            let candidate = base.join(&requested);

            let mut candidates = Vec::new();

            if candidate.extension().is_none() {
                candidates.push(candidate.with_extension("inc"));
            }

            candidates.push(candidate);

            for candidate in candidates {
                let key = normalize_path(&candidate);

                if !seen_candidates.insert(key) {
                    continue;
                }

                if let Some(resolved) =
                    self.validate_candidate(&candidate, &allowed_roots)
                {
                    return Some(resolved);
                }
            }
        }

        None
    }

    fn validate_candidate(
        &self,
        candidate: &Path,
        allowed_roots: &[PathBuf],
    ) -> Option<PathBuf> {
        let canonical = fs::canonicalize(candidate).ok()?;

        if !canonical.is_file() {
            return None;
        }

        let is_allowed = allowed_roots.iter().any(|root| {
            let root = normalize_path(root);

            canonical.starts_with(root)
        });

        if !is_allowed {
            return None;
        }

        Some(canonical)
    }

    // ========================================================================
    // CACHE
    // ========================================================================

    fn load_cached_file(&mut self, path: &Path) -> Result<IndexedPawnFile, String> {
        let key = normalize_path(path);

        let fingerprint = FileFingerprint::from_path(&key)?;

        if let Some(cached) = self.cache.entries.get(&key) {
            if cached.fingerprint.matches(&fingerprint) {
                return Ok(cached.indexed_file.clone());
            }
        }

        let source = fs::read_to_string(&key)
            .map_err(|error| format!("Не удалось прочитать {}: {error}", key.display()))?;

        let indexed_file = parse_indexed_file(
            &source,
            &key,
            false,
            self.options.report_parse_diagnostics,
        );

        self.cache.entries.insert(
            key,
            CachedPawnFile {
                fingerprint,
                indexed_file: indexed_file.clone(),
            },
        );

        Ok(indexed_file)
    }

    // ========================================================================
    // DIAGNOSTICS
    // ========================================================================

    fn report(
        &mut self,
        severity: DiagnosticSeverity,
        code: &'static str,
        message: impl Into<String>,
        source_file: &Path,
        range: SourceRange,
    ) {
        let diagnostic = Diagnostic::new(
            severity,
            DiagnosticSource::Pawn,
            DiagnosticCode::new(code)
                .expect("Include Index diagnostic code must be valid"),
            message,
        );

        let uri = source_file.to_string_lossy().to_string();

        let diagnostic = match SourceLocation::new(uri, range) {
            Ok(location) => diagnostic.with_location(location),
            Err(_) => diagnostic,
        };

        self.result.diagnostics.push(diagnostic);
    }
}

// ============================================================================
// FILE PARSING
// ============================================================================

fn parse_indexed_file(
    source: &str,
    path: &Path,
    is_root: bool,
    report_parse_diagnostics: bool,
) -> IndexedPawnFile {
    let source_path = path.to_path_buf();
    let uri = source_path.to_string_lossy().to_string();

    let lex_result = lex(source, uri.clone());

    let includes = parse_include_directives(source, &lex_result.tokens);
    let macros = parse_macro_definitions(source, &lex_result.tokens, &source_path);

    let parsed = parse_source(source, uri.clone());

    let symbol_result = build_symbol_table(&parsed.program, uri.clone());

    let mut diagnostics = symbol_result.diagnostics;

    if report_parse_diagnostics {
        diagnostics.extend(parsed.diagnostics);
    }

    let function_parameters = collect_function_parameters(&parsed.program);

    let symbols = symbol_result
        .table
        .symbols()
        .iter()
        .filter(|symbol| symbol.scope_id == symbol_result.table.root_scope())
        .map(|symbol| {
            let parameters = function_parameters
                .get(&symbol.name)
                .cloned()
                .unwrap_or_default();

            IndexedPawnSymbol {
                name: symbol.name.clone(),
                kind: symbol.kind,
                tag: symbol.tag.clone(),
                dimensions: symbol.dimensions,
                modifiers: symbol.modifiers,
                parameters,
                is_definition: symbol.definition.is_some(),
                source_file: source_path.clone(),
                range: symbol
                    .declaration_range()
                    .unwrap_or_else(|| SourceRange::empty(SourcePosition::zero())),
            }
        })
        .collect();

    IndexedPawnFile {
        path: source_path,
        is_root,
        symbols,
        macros,
        includes,
        diagnostics,
    }
}

fn collect_function_parameters(
    program: &super::ast::Program,
) -> HashMap<String, Vec<IndexedPawnParameter>> {
    let mut result = HashMap::new();

    for declaration in &program.declarations {
        match declaration {
            Declaration::Function(function) => {
                result.insert(
                    function.prototype.name.clone(),
                    function
                        .prototype
                        .parameters
                        .iter()
                        .map(IndexedPawnParameter::from)
                        .collect(),
                );
            }

            Declaration::Prototype(prototype) => {
                result
                    .entry(prototype.prototype.name.clone())
                    .or_insert_with(|| {
                        prototype
                            .prototype
                            .parameters
                            .iter()
                            .map(IndexedPawnParameter::from)
                            .collect()
                    });
            }

            Declaration::Variable(_) | Declaration::Enum(_) => {}
        }
    }

    result
}

// ============================================================================
// INCLUDE DIRECTIVE PARSING
// ============================================================================

fn parse_include_directives(
    source: &str,
    tokens: &[super::lexer::Token],
) -> Vec<IncludeDirective> {
    let mut includes = Vec::new();

    for token in tokens {
        let kind = match token.kind {
            TokenKind::Directive(PreprocessorDirective::Include) => {
                IncludeDirectiveKind::Include
            }

            TokenKind::Directive(PreprocessorDirective::TryInclude) => {
                IncludeDirectiveKind::TryInclude
            }

            _ => continue,
        };

        let remainder = source
            .get(token.byte_range.end..)
            .unwrap_or_default();

        let line = remainder
            .split(|character| character == '\n' || character == '\r')
            .next()
            .unwrap_or_default()
            .trim();

        if let Some((target, style)) = parse_include_target(line) {
            includes.push(IncludeDirective {
                target,
                kind,
                style,
                range: token.range,
            });
        }
    }

    includes
}

fn parse_include_target(value: &str) -> Option<(String, IncludePathStyle)> {
    let value = value.trim();

    if value.is_empty() {
        return None;
    }

    if let Some(rest) = value.strip_prefix('<') {
        let end = rest.find('>')?;
        let target = rest[..end].trim();

        if target.is_empty() {
            return None;
        }

        return Some((target.to_string(), IncludePathStyle::Angle));
    }

    if let Some(rest) = value.strip_prefix('"') {
        let end = rest.find('"')?;
        let target = rest[..end].trim();

        if target.is_empty() {
            return None;
        }

        return Some((target.to_string(), IncludePathStyle::Quoted));
    }

    if let Some(rest) = value.strip_prefix('\'') {
        let end = rest.find('\'')?;
        let target = rest[..end].trim();

        if target.is_empty() {
            return None;
        }

        return Some((target.to_string(), IncludePathStyle::Quoted));
    }

    let target = value
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_end_matches(';');

    if target.is_empty() {
        return None;
    }

    Some((target.to_string(), IncludePathStyle::Bare))
}

// ============================================================================
// MACRO PARSING
// ============================================================================

fn parse_macro_definitions(
    source: &str,
    tokens: &[super::lexer::Token],
    source_file: &Path,
) -> Vec<IndexedPawnMacro> {
    let mut macros = Vec::new();

    for token in tokens {
        if token.kind != TokenKind::Directive(PreprocessorDirective::Define) {
            continue;
        }

        let remainder = source
            .get(token.byte_range.end..)
            .unwrap_or_default();

        let line = remainder
            .split(|character| character == '\n' || character == '\r')
            .next()
            .unwrap_or_default()
            .trim();

        if let Some(macro_decl) = parse_macro_line(line, source_file, token.range) {
            macros.push(macro_decl);
        }
    }

    macros
}

fn parse_macro_line(
    line: &str,
    source_file: &Path,
    range: SourceRange,
) -> Option<IndexedPawnMacro> {
    let line = line.trim();

    if line.is_empty() {
        return None;
    }

    let name_end = line
        .char_indices()
        .find(|(_, character)| character.is_whitespace() || *character == '(')
        .map(|(index, _)| index)
        .unwrap_or(line.len());

    let name = line[..name_end].trim();

    if name.is_empty() {
        return None;
    }

    let mut tail = &line[name_end..];
    let mut parameters = None;

    if tail.starts_with('(') {
        let closing = tail.find(')')?;

        parameters = Some(tail[1..closing].trim().to_string());

        tail = &tail[closing + 1..];
    }

    Some(IndexedPawnMacro {
        name: name.to_string(),
        parameters,
        value: tail.trim().to_string(),
        source_file: source_file.to_path_buf(),
        range,
    })
}

// ============================================================================
// PATH HELPERS
// ============================================================================

fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }

    if path.is_absolute() {
        return path.to_path_buf();
    }

    std::env::current_dir()
        .map(|current| current.join(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{
        build_include_index, IncludeIndexCache, IncludeIndexOptions,
        IncludeResolutionStatus,
    };

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn create_temp_project() -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);

        let path = std::env::temp_dir().join(format!(
            "samp_engine_include_index_{}_{}",
            std::process::id(),
            id
        ));

        fs::create_dir_all(&path).unwrap();

        path
    }

    fn options(project_root: &PathBuf) -> IncludeIndexOptions {
        IncludeIndexOptions {
            project_root: Some(project_root.clone()),
            include_dirs: vec![
                project_root.join("pawno/include"),
                project_root.join("include"),
            ],
            ..IncludeIndexOptions::default()
        }
    }

    fn index(
        source: &str,
        root: &PathBuf,
        cache: &mut IncludeIndexCache,
    ) -> super::IncludeIndexResult {
        build_include_index(
            source,
            root,
            options(root.parent().unwrap_or(root)),
            cache,
        )
    }

    #[test]
    fn resolves_quoted_include_relative_to_source_file() {
        let root = create_temp_project();

        let main_dir = root.join("gamemodes");
        fs::create_dir_all(&main_dir).unwrap();

        fs::write(
            main_dir.join("local.inc"),
            "native GivePlayerMoney(playerid, money);\n",
        )
        .unwrap();

        let main_path = main_dir.join("main.pwn");
        let source = "#include \"local.inc\"\n";

        let mut cache = IncludeIndexCache::new();

        let result = index(source, &main_path, &mut cache);

        assert_eq!(result.file_count(), 2);
        assert!(result.lookup_external_symbol("GivePlayerMoney").is_some());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn resolves_angle_include_using_include_directories() {
        let root = create_temp_project();

        let include_dir = root.join("pawno/include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("a_samp.inc"),
            "native SendClientMessage(playerid, color, const message[]);\n",
        )
        .unwrap();

        let main_path = root.join("gamemodes/main.pwn");
        fs::create_dir_all(main_path.parent().unwrap()).unwrap();

        let source = "#include <a_samp>\n";

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            source,
            &main_path,
            options(&root),
            &mut cache,
        );

        assert_eq!(result.external_file_count(), 1);
        assert!(result.lookup_external_symbol("SendClientMessage").is_some());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn automatically_adds_inc_extension() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("common.inc"),
            "native CommonFunction();\n",
        )
        .unwrap();

        let main_path = root.join("main.pwn");

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <common>\n",
            &main_path,
            options(&root),
            &mut cache,
        );

        assert!(result.lookup_external_symbol("CommonFunction").is_some());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recursively_indexes_nested_includes() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("first.inc"),
            "#include <second>\nnative FirstFunction();\n",
        )
        .unwrap();

        fs::write(
            include_dir.join("second.inc"),
            "native SecondFunction();\n",
        )
        .unwrap();

        let main_path = root.join("main.pwn");

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <first>\n",
            &main_path,
            options(&root),
            &mut cache,
        );

        assert_eq!(result.file_count(), 3);
        assert!(result.lookup_external_symbol("FirstFunction").is_some());
        assert!(result.lookup_external_symbol("SecondFunction").is_some());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexes_function_parameters_and_tags() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("functions.inc"),
            "native Float:GetPlayerSpeed(playerid);\n\
             native SetPlayerSpeed(playerid, Float:speed);\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <functions>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        let get_speed = result
            .lookup_external_symbol("GetPlayerSpeed")
            .unwrap();

        assert_eq!(get_speed.kind, super::SymbolKind::Native);
        assert_eq!(get_speed.tag.as_deref(), Some("Float"));
        assert_eq!(get_speed.parameters.len(), 1);

        let set_speed = result
            .lookup_external_symbol("SetPlayerSpeed")
            .unwrap();

        assert_eq!(set_speed.parameters.len(), 2);
        assert_eq!(set_speed.parameters[1].tag.as_deref(), Some("Float"));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexes_define_macros() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("constants.inc"),
            "#define MAX_PLAYERS 100\n\
             #define IsValidPlayer(%0) (0 <= %0)\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <constants>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        let max_players = result.lookup_macro("MAX_PLAYERS").unwrap();

        assert_eq!(max_players.value, "100");
        assert!(max_players.parameters.is_none());

        let is_valid = result.lookup_macro("IsValidPlayer").unwrap();

        assert_eq!(is_valid.parameters.as_deref(), Some("%0"));
        assert_eq!(is_valid.value, "(0 <= %0)");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reports_missing_include() {
        let root = create_temp_project();
        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <missing_file>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "PAWN_INCLUDE_NOT_FOUND"));

        assert_eq!(
            result.dependencies[0].status,
            IncludeResolutionStatus::Missing
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tryinclude_does_not_report_missing_file_as_error() {
        let root = create_temp_project();
        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#tryinclude <optional_file>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(!result.has_errors());

        assert_eq!(
            result.dependencies[0].status,
            IncludeResolutionStatus::Missing
        );

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn indexes_repeated_include_only_once() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("common.inc"),
            "native CommonFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <common>\n#include <common>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert_eq!(result.file_count(), 2);
        assert_eq!(result.dependencies.len(), 2);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detects_include_cycles() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("first.inc"),
            "#include <second>\nnative FirstFunction();\n",
        )
        .unwrap();

        fs::write(
            include_dir.join("second.inc"),
            "#include <first>\nnative SecondFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <first>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "PAWN_INCLUDE_CYCLE"));

        assert!(result
            .dependencies
            .iter()
            .any(|dependency| dependency.status == IncludeResolutionStatus::Cycle));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_stores_indexed_include_files() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        let include_file = include_dir.join("cached.inc");

        fs::write(
            &include_file,
            "native CachedFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let first = build_include_index(
            "#include <cached>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(first.lookup_external_symbol("CachedFunction").is_some());
        assert_eq!(cache.cached_file_count(), 1);
        assert!(cache.contains(&include_file));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalidates_single_cached_file() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        let include_file = include_dir.join("cached.inc");

        fs::write(
            &include_file,
            "native OldFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let first = build_include_index(
            "#include <cached>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(first.lookup_external_symbol("OldFunction").is_some());

        cache.invalidate(&include_file);

        fs::write(
            &include_file,
            "native NewFunctionWithLongerName();\n",
        )
        .unwrap();

        let second = build_include_index(
            "#include <cached>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(second
            .lookup_external_symbol("NewFunctionWithLongerName")
            .is_some());

        assert!(second.lookup_external_symbol("OldFunction").is_none());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_detects_file_size_changes() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        let include_file = include_dir.join("cached.inc");

        fs::write(
            &include_file,
            "native Old();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let _first = build_include_index(
            "#include <cached>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        fs::write(
            &include_file,
            "native NewFunctionWithLongerName();\n",
        )
        .unwrap();

        let second = build_include_index(
            "#include <cached>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert!(second
            .lookup_external_symbol("NewFunctionWithLongerName")
            .is_some());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clear_removes_all_cached_files() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("common.inc"),
            "native CommonFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let _result = build_include_index(
            "#include <common>\n",
            root.join("main.pwn"),
            options(&root),
            &mut cache,
        );

        assert_eq!(cache.cached_file_count(), 1);

        cache.clear();

        assert_eq!(cache.cached_file_count(), 0);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn respects_maximum_include_depth() {
        let root = create_temp_project();

        let include_dir = root.join("include");
        fs::create_dir_all(&include_dir).unwrap();

        fs::write(
            include_dir.join("first.inc"),
            "#include <second>\nnative FirstFunction();\n",
        )
        .unwrap();

        fs::write(
            include_dir.join("second.inc"),
            "native SecondFunction();\n",
        )
        .unwrap();

        let mut cache = IncludeIndexCache::new();

        let result = build_include_index(
            "#include <first>\n",
            root.join("main.pwn"),
            IncludeIndexOptions {
                project_root: Some(root.clone()),
                include_dirs: vec![include_dir],
                max_depth: 1,
                ..IncludeIndexOptions::default()
            },
            &mut cache,
        );

        assert_eq!(result.file_count(), 2);

        assert!(result
            .dependencies
            .iter()
            .any(|dependency| dependency.status == IncludeResolutionStatus::DepthLimit));

        fs::remove_dir_all(root).unwrap();
    }
}