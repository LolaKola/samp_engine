// ============================================================================
// PAWN ANALYSIS PIPELINE
// ============================================================================
//
// Единая точка входа для анализа Pawn-документов.
//
// Pipeline объединяет:
// - Lexer;
// - Parser;
// - AST;
// - Symbol Table;
// - Include Index;
// - Semantic Analyzer;
// - Diagnostics.
//
// Модуль не зависит от Tauri и Frontend.
//
// Подготовлен для последующего использования в:
// - Pawn IDE;
// - IntelliSense;
// - Language Server;
// - Go to Definition;
// - Find References;
// - Hover;
// - Code Diagnostics;
// - Workspace Analysis.

use std::path::Path;

use crate::diagnostics::{Diagnostic, DiagnosticSeverity};

use super::include_index::{
    build_include_index, IncludeIndexCache, IncludeIndexOptions, IncludeIndexResult,
};

use super::lexer::{lex, LexResult};

use super::parser::{parse, ParseResult};

use super::semantic::{
    analyze_semantics_with_include_index_and_options, SemanticAnalysisOptions,
    SemanticAnalysisResult,
};

use super::symbols::{build_symbol_table, SymbolTable, SymbolTableBuildResult};

// ============================================================================
// OPTIONS
// ============================================================================

/// Настройки полного анализа Pawn-документа.
#[derive(Debug, Clone)]
pub struct PawnAnalysisOptions {
    /// Настройки поиска и индексирования include-файлов.
    pub include_index: IncludeIndexOptions,

    /// Настройки Semantic Analyzer.
    pub semantic: SemanticAnalysisOptions,
}

impl Default for PawnAnalysisOptions {
    fn default() -> Self {
        Self {
            include_index: IncludeIndexOptions::default(),

            // Pipeline располагает Include Index, поэтому неизвестные
            // идентификаторы можно проверять в строгом режиме.
            semantic: SemanticAnalysisOptions {
                report_unresolved_symbols: true,
            },
        }
    }
}

// ============================================================================
// ANALYSIS RESULT
// ============================================================================

/// Полный результат анализа Pawn-документа.
///
/// Каждый этап доступен отдельно, но все диагностики также
/// собраны в едином поле diagnostics.
#[derive(Debug, Clone)]
pub struct PawnAnalysisResult {
    /// URI анализируемого документа.
    pub uri: String,

    /// Результат лексического анализа.
    pub lex: LexResult,

    /// Результат синтаксического анализа и AST.
    pub parse: ParseResult,

    /// Результат построения Symbol Table.
    pub symbols: SymbolTableBuildResult,

    /// Результат построения Include Index.
    pub includes: IncludeIndexResult,

    /// Результат Semantic Analyzer.
    pub semantic: SemanticAnalysisResult,

    /// Общий список диагностик всех этапов.
    ///
    /// Повторяющиеся диагностики удаляются.
    ///
    /// Например, Include Index повторно строит Symbol Table
    /// корневого файла. Диагностики этого прохода не должны
    /// дублировать диагностики основного Symbol Table.
    pub diagnostics: Vec<Diagnostic>,
}

impl PawnAnalysisResult {
    /// Возвращает AST текущего документа.
    pub fn program(&self) -> &super::ast::Program {
        &self.parse.program
    }

    /// Возвращает локальную таблицу символов.
    pub fn symbol_table(&self) -> &SymbolTable {
        &self.symbols.table
    }

    /// Возвращает Include Index.
    pub fn include_index(&self) -> &IncludeIndexResult {
        &self.includes
    }

    /// Возвращает Semantic Analysis.
    pub fn semantic_result(&self) -> &SemanticAnalysisResult {
        &self.semantic
    }

    /// Проверяет, содержит ли полный анализ ошибки.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    /// Количество ошибок.
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
            .count()
    }

    /// Количество предупреждений.
    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
            .count()
    }

    /// Количество информационных сообщений.
    pub fn information_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Information)
            .count()
    }

    /// Количество подсказок.
    pub fn hint_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Hint)
            .count()
    }

    /// Общее количество диагностик.
    pub fn diagnostic_count(&self) -> usize {
        self.diagnostics.len()
    }

    /// Возвращает диагностики конкретного документа.
    ///
    /// Полезно при работе с несколькими открытыми файлами
    /// и Workspace Analysis.
    pub fn diagnostics_for_uri<'a>(
        &'a self,
        uri: &'a str,
    ) -> impl Iterator<Item = &'a Diagnostic> + 'a {
        self.diagnostics.iter().filter(move |diagnostic| {
            diagnostic
                .location
                .as_ref()
                .is_some_and(|location| location.uri == uri)
        })
    }

    /// Проверяет, есть ли ошибки лексического анализа.
    pub fn has_lex_errors(&self) -> bool {
        self.lex.has_errors()
    }

    /// Проверяет, есть ли ошибки Parser.
    pub fn has_parse_errors(&self) -> bool {
        self.parse.has_errors()
    }

    /// Проверяет, есть ли ошибки построения Symbol Table.
    pub fn has_symbol_errors(&self) -> bool {
        self.symbols.has_errors()
    }

    /// Проверяет, есть ли ошибки Include Index.
    pub fn has_include_errors(&self) -> bool {
        self.includes.has_errors()
    }

    /// Проверяет, есть ли семантические ошибки.
    pub fn has_semantic_errors(&self) -> bool {
        self.semantic.has_errors()
    }

    /// Возвращает статистику полного анализа.
    pub fn stats(&self) -> PawnAnalysisStats {
        PawnAnalysisStats {
            token_count: self.lex.token_count(),
            declaration_count: self.parse.declaration_count(),
            symbol_count: self.symbols.table.symbol_count(),
            scope_count: self.symbols.table.scope_count(),
            reference_count: self.symbols.table.reference_count(),
            include_file_count: self.includes.file_count(),
            external_include_file_count: self.includes.external_file_count(),
            external_symbol_count: self.includes.external_symbol_count(),
            external_resolution_count: self.semantic.external_resolutions.len(),
            diagnostic_count: self.diagnostic_count(),
            error_count: self.error_count(),
            warning_count: self.warning_count(),
        }
    }
}

// ============================================================================
// STATS
// ============================================================================

/// Статистика полного анализа Pawn-документа.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PawnAnalysisStats {
    /// Количество токенов без EOF.
    pub token_count: usize,

    /// Количество верхнеуровневых AST-деклараций.
    pub declaration_count: usize,

    /// Количество локальных символов.
    pub symbol_count: usize,

    /// Количество Scope.
    pub scope_count: usize,

    /// Количество ссылок в локальном Symbol Table.
    pub reference_count: usize,

    /// Общее количество индексированных файлов, включая root.
    pub include_file_count: usize,

    /// Количество внешних include-файлов.
    pub external_include_file_count: usize,

    /// Количество символов из внешних include-файлов.
    pub external_symbol_count: usize,

    /// Количество ссылок, разрешённых через Include Index.
    pub external_resolution_count: usize,

    /// Количество всех диагностик.
    pub diagnostic_count: usize,

    /// Количество ошибок.
    pub error_count: usize,

    /// Количество предупреждений.
    pub warning_count: usize,
}

// ============================================================================
// PUBLIC API
// ============================================================================

/// Выполняет полный анализ Pawn-документа.
///
/// Последовательность:
///
/// 1. Lexer.
/// 2. Parser.
/// 3. Symbol Table.
/// 4. Include Index.
/// 5. Semantic Analyzer.
/// 6. Объединение Diagnostics.
///
/// `source` может содержать несохранённый текст редактора.
///
/// `uri` используется Lexer, Parser, Symbol Table и Semantic Analyzer.
///
/// `root_path` используется Include Index для поиска зависимостей.
///
/// `cache` позволяет повторно использовать результаты индексации
/// внешних include-файлов между запусками анализа.
pub fn analyze_pawn_document(
    source: &str,
    uri: impl Into<String>,
    root_path: impl AsRef<Path>,
    options: PawnAnalysisOptions,
    cache: &mut IncludeIndexCache,
) -> PawnAnalysisResult {
    let uri = normalize_uri(uri.into());

    // ------------------------------------------------------------------------
    // 1. LEXER
    // ------------------------------------------------------------------------

    let lex_result = lex(source, uri.clone());

    // ------------------------------------------------------------------------
    // 2. PARSER
    // ------------------------------------------------------------------------
    //
    // Используем уже полученные токены.
    //
    // Не вызываем parse_source(), поскольку он запускает Lexer повторно.
    // Это предотвращает двойную лексическую работу и дублирование
    // диагностик Lexer.
    // ------------------------------------------------------------------------

    let parse_result = parse(&lex_result.tokens, uri.clone());

    // ------------------------------------------------------------------------
    // 3. SYMBOL TABLE
    // ------------------------------------------------------------------------

    let symbol_result = build_symbol_table(&parse_result.program, uri.clone());

    // ------------------------------------------------------------------------
    // 4. INCLUDE INDEX
    // ------------------------------------------------------------------------

    let include_result = build_include_index(source, root_path, options.include_index, cache);

    // ------------------------------------------------------------------------
    // 5. SEMANTIC ANALYZER
    // ------------------------------------------------------------------------

    let semantic_result = analyze_semantics_with_include_index_and_options(
        &parse_result.program,
        &symbol_result.table,
        &include_result,
        uri.clone(),
        options.semantic,
    );

    // ------------------------------------------------------------------------
    // 6. DIAGNOSTICS AGGREGATION
    // ------------------------------------------------------------------------

    let mut diagnostics = Vec::new();

    append_unique_diagnostics(&mut diagnostics, &lex_result.diagnostics);
    append_unique_diagnostics(&mut diagnostics, &parse_result.diagnostics);
    append_unique_diagnostics(&mut diagnostics, &symbol_result.diagnostics);
    append_unique_diagnostics(&mut diagnostics, &include_result.diagnostics);
    append_unique_diagnostics(&mut diagnostics, &semantic_result.diagnostics);

    PawnAnalysisResult {
        uri,
        lex: lex_result,
        parse: parse_result,
        symbols: symbol_result,
        includes: include_result,
        semantic: semantic_result,
        diagnostics,
    }
}

// ============================================================================
// DIAGNOSTICS
// ============================================================================

/// Добавляет диагностики, пропуская точные дубликаты.
///
/// Include Index повторно индексирует корневой документ.
/// Поэтому его diagnostics могут содержать ошибки Symbol Table,
/// которые уже присутствуют в основном SymbolTableBuildResult.
///
/// Diagnostic реализует PartialEq, поэтому сравниваем полные
/// диагностические объекты, а не только их текст или код.
fn append_unique_diagnostics(target: &mut Vec<Diagnostic>, source: &[Diagnostic]) {
    for diagnostic in source {
        if !target.contains(diagnostic) {
            target.push(diagnostic.clone());
        }
    }
}

// ============================================================================
// URI
// ============================================================================

fn normalize_uri(uri: String) -> String {
    if uri.trim().is_empty() {
        "untitled://pawn".to_string()
    } else {
        uri
    }
}

// ============================================================================
// ANALYSIS SESSION
// ============================================================================

/// Сессия анализа Pawn-документов.
///
/// В отличие от одиночного analyze_pawn_document(),
/// сессия сохраняет IncludeIndexCache между запусками.
///
/// Рекомендуется использовать отдельную сессию для проекта
/// или Workspace.
///
/// Это позволит не перечитывать и не разбирать неизменённые
/// include-файлы при каждом изменении открытого документа.
#[derive(Debug)]
pub struct PawnAnalysisSession {
    options: PawnAnalysisOptions,
    include_cache: IncludeIndexCache,
}

impl Default for PawnAnalysisSession {
    fn default() -> Self {
        Self::new(PawnAnalysisOptions::default())
    }
}

impl PawnAnalysisSession {
    /// Создаёт новую сессию анализа.
    pub fn new(options: PawnAnalysisOptions) -> Self {
        Self {
            options,
            include_cache: IncludeIndexCache::new(),
        }
    }

    /// Возвращает текущие настройки.
    pub fn options(&self) -> &PawnAnalysisOptions {
        &self.options
    }

    /// Заменяет настройки анализа.
    ///
    /// Кэш очищается, поскольку изменения настроек Include Index
    /// могут влиять на результаты разбора внешних файлов.
    pub fn set_options(&mut self, options: PawnAnalysisOptions) {
        self.include_cache.clear();
        self.options = options;
    }

    /// Выполняет полный анализ документа.
    ///
    /// Include Cache сохраняется между вызовами.
    pub fn analyze(
        &mut self,
        source: &str,
        uri: impl Into<String>,
        root_path: impl AsRef<Path>,
    ) -> PawnAnalysisResult {
        analyze_pawn_document(
            source,
            uri,
            root_path,
            self.options.clone(),
            &mut self.include_cache,
        )
    }

    /// Полностью очищает кэш include-файлов.
    pub fn clear_include_cache(&mut self) {
        self.include_cache.clear();
    }

    /// Удаляет один include-файл из кэша.
    ///
    /// Используется файловым watcher после изменения .inc.
    pub fn invalidate_include(&mut self, path: impl AsRef<Path>) {
        self.include_cache.invalidate(path);
    }

    /// Обновляет overlay открытых .inc-документов.
    ///
    /// Изменившиеся и удалённые overrides инвалидируют соответствующие
    /// записи Include Cache. Остальные файлы продолжают использовать cache.
    pub fn set_include_overrides(
        &mut self,
        overrides: std::collections::HashMap<std::path::PathBuf, String>,
    ) {
        let previous = std::mem::replace(
            &mut self.options.include_index.open_document_overrides,
            overrides,
        );

        let current = &self.options.include_index.open_document_overrides;

        let mut changed_paths = std::collections::HashSet::new();

        for path in previous.keys().chain(current.keys()) {
            if previous.get(path) != current.get(path) {
                changed_paths.insert(path.clone());
            }
        }

        for path in changed_paths {
            self.include_cache.invalidate(path);
        }
    }

    /// Количество файлов в Include Cache.
    pub fn cached_include_file_count(&self) -> usize {
        self.include_cache.cached_file_count()
    }

    /// Проверяет, находится ли файл в Include Cache.
    pub fn is_include_cached(&self, path: impl AsRef<Path>) -> bool {
        self.include_cache.contains(path)
    }
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{analyze_pawn_document, PawnAnalysisOptions, PawnAnalysisSession};

    use crate::pawn::semantic::SemanticAnalysisOptions;

    /// Изолированный временный Pawn-проект для интеграционных тестов.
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

            let unique_id = NEXT_ID.fetch_add(1, Ordering::Relaxed);

            let root = std::env::temp_dir().join(format!(
                "samp_engine_pawn_pipeline_{}_{}_{}",
                std::process::id(),
                timestamp,
                unique_id
            ));

            fs::create_dir_all(root.join("include")).unwrap();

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

        fn write_include(&self, source: &str) {
            fs::write(self.include_file(), source).unwrap();
        }

        fn uri(&self) -> String {
            self.root_file().to_string_lossy().to_string()
        }

        fn options(&self) -> PawnAnalysisOptions {
            PawnAnalysisOptions {
                include_index: crate::pawn::include_index::IncludeIndexOptions {
                    project_root: Some(self.root.clone()),
                    include_dirs: vec![self.include_dir()],
                    ..Default::default()
                },
                semantic: SemanticAnalysisOptions {
                    report_unresolved_symbols: true,
                },
            }
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn has_code(result: &super::super::analysis::PawnAnalysisResult, code: &str) -> bool {
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == code)
    }

    // ------------------------------------------------------------------------
    // FULL PIPELINE
    // ------------------------------------------------------------------------

    #[test]
    fn runs_all_pawn_analysis_stages() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native PrintValue(value);
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                PrintValue(42);

                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let result = session.analyze(source, project.uri(), project.root_file());

        assert!(result.lex.token_count() > 0);
        assert_eq!(result.parse.declaration_count(), 1);
        assert!(result.symbols.table.symbol_count() > 0);

        assert_eq!(result.includes.external_file_count(), 1);
        assert_eq!(result.includes.external_symbol_count(), 1);

        assert!(result
            .semantic
            .external_resolutions
            .iter()
            .any(|resolution| resolution.name == "PrintValue"));

        assert!(
            !result.has_errors(),
            "Полный Pipeline не должен выдавать ошибок для корректного проекта: {:#?}",
            result.diagnostics
        );
    }

    // ------------------------------------------------------------------------
    // DIAGNOSTICS
    // ------------------------------------------------------------------------

    #[test]
    fn aggregates_diagnostics_from_all_analysis_stages() {
        let project = TestProject::new();

        let source = r#"
            #include <missing_api>

            new duplicatedValue;
            new duplicatedValue;

            public OnGameModeInit()
            {
                return definitelyMissing;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let result = session.analyze(source, project.uri(), project.root_file());

        assert!(has_code(&result, "PAWN_INCLUDE_NOT_FOUND"));
        assert!(has_code(&result, "PAWN_DUPLICATE_SYMBOL"));
        assert!(has_code(&result, "PAWN_UNDEFINED_SYMBOL"));

        assert!(result.error_count() >= 3);
        assert!(result.has_errors());
    }

    #[test]
    fn diagnostics_can_be_filtered_by_document_uri() {
        let project = TestProject::new();

        let source = r#"
            public OnGameModeInit()
            {
                return definitelyMissing;
            }
        "#;

        let uri = project.uri();
        let mut session = PawnAnalysisSession::new(project.options());

        let result = session.analyze(source, uri.clone(), project.root_file());

        let document_diagnostics: Vec<_> = result.diagnostics_for_uri(&uri).collect();

        assert!(document_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "PAWN_UNDEFINED_SYMBOL"));
    }

    // ------------------------------------------------------------------------
    // STRICT MODE
    // ------------------------------------------------------------------------

    #[test]
    fn strict_unresolved_symbol_check_is_enabled_by_default() {
        let project = TestProject::new();

        let source = r#"
            public OnGameModeInit()
            {
                return unknownPipelineSymbol;
            }
        "#;

        let mut session = PawnAnalysisSession::default();

        let result = session.analyze(source, project.uri(), project.root_file());

        assert!(has_code(&result, "PAWN_UNDEFINED_SYMBOL"));
    }

    #[test]
    fn semantic_options_can_disable_strict_unresolved_check() {
        let project = TestProject::new();

        let source = r#"
            public OnGameModeInit()
            {
                return unknownPipelineSymbol;
            }
        "#;

        let mut options = project.options();

        options.semantic.report_unresolved_symbols = false;

        let mut session = PawnAnalysisSession::new(options);

        let result = session.analyze(source, project.uri(), project.root_file());

        assert!(!has_code(&result, "PAWN_UNDEFINED_SYMBOL"));
    }

    // ------------------------------------------------------------------------
    // INCLUDE CACHE
    // ------------------------------------------------------------------------

    #[test]
    fn reuses_include_cache_between_analyses() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native CacheProbe(value);
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                CacheProbe(10);

                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let first = session.analyze(source, project.uri(), project.root_file());

        assert!(!has_code(&first, "PAWN_ARGUMENT_COUNT_MISMATCH"));
        assert_eq!(session.cached_include_file_count(), 1);

        // Изменяем внешний include.
        //
        // Новый параметр должен попасть в Semantic Analyzer
        // после автоматической проверки fingerprint.
        project.write_include(
            r#"
            native CacheProbe(value, secondValue);
            "#,
        );

        let second = session.analyze(source, project.uri(), project.root_file());

        assert!(
            has_code(&second, "PAWN_ARGUMENT_COUNT_MISMATCH"),
            "После изменения include должна использоваться новая сигнатура"
        );

        assert_eq!(session.cached_include_file_count(), 1);
    }

    #[test]
    fn invalidates_single_include_cache_entry() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native CacheProbe(value);
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                CacheProbe(10);

                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let _result = session.analyze(source, project.uri(), project.root_file());

        assert!(session.is_include_cached(project.include_file()));

        session.invalidate_include(project.include_file());

        assert!(!session.is_include_cached(project.include_file()));
        assert_eq!(session.cached_include_file_count(), 0);
    }

    #[test]
    fn changing_analysis_options_clears_include_cache() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native CacheProbe(value);
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                CacheProbe(10);

                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let _result = session.analyze(source, project.uri(), project.root_file());

        assert_eq!(session.cached_include_file_count(), 1);

        let mut updated_options = project.options();

        updated_options.include_index.report_parse_diagnostics = true;

        session.set_options(updated_options);

        assert_eq!(session.cached_include_file_count(), 0);
    }

    // ------------------------------------------------------------------------
    // STATISTICS
    // ------------------------------------------------------------------------

    #[test]
    fn exposes_complete_analysis_statistics() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native PrintValue(value);
            "#,
        );

        let source = r#"
            #include <api>

            new globalValue = 10;

            public OnGameModeInit()
            {
                PrintValue(globalValue);

                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());

        let result = session.analyze(source, project.uri(), project.root_file());

        let stats = result.stats();

        assert!(stats.token_count > 0);
        assert!(stats.declaration_count >= 2);
        assert!(stats.symbol_count >= 2);
        assert!(stats.scope_count >= 2);
        assert!(stats.reference_count > 0);

        assert_eq!(stats.include_file_count, 2);
        assert_eq!(stats.external_include_file_count, 1);
        assert_eq!(stats.external_symbol_count, 1);
        assert_eq!(stats.external_resolution_count, 1);

        assert_eq!(stats.error_count, result.error_count());
        assert_eq!(stats.warning_count, result.warning_count());
        assert_eq!(stats.diagnostic_count, result.diagnostic_count());
    }

    #[test]
    fn standalone_analysis_function_uses_supplied_cache() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native PrintValue(value);
            "#,
        );

        let source = r#"
            #include <api>

            public OnGameModeInit()
            {
                PrintValue(10);

                return 1;
            }
        "#;

        let mut cache = crate::pawn::include_index::IncludeIndexCache::new();

        let result = analyze_pawn_document(
            source,
            project.uri(),
            project.root_file(),
            project.options(),
            &mut cache,
        );

        assert!(!result.has_errors());
        assert_eq!(cache.cached_file_count(), 1);
    }
}
