// ============================================================================
// PAWN PROJECT SCANNER
// ============================================================================
//
// Рекурсивное обнаружение Pawn-файлов проекта.
//
// Поддерживает:
// - .pwn;
// - .inc;
// - регистронезависимые расширения;
// - ограничение глубины;
// - ограничение количества файлов;
// - ограничение размера файлов;
// - исключение служебных директорий;
// - защиту от обхода через symlink;
// - детерминированный порядок результатов.
//
// Не читает содержимое файлов и не запускает анализ.
// Это отдельный инфраструктурный слой Workspace.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::document::{path_to_uri, WorkspaceDocumentKind};

/// Настройки сканирования Pawn-проекта.
#[derive(Debug, Clone)]
pub struct PawnProjectScanOptions {
    /// Максимальная глубина рекурсивного обхода.
    ///
    /// Корень проекта имеет глубину 0.
    pub max_depth: usize,

    /// Максимальное количество найденных Pawn-файлов.
    ///
    /// При достижении лимита сканирование завершается
    /// с truncated = true.
    pub max_files: usize,

    /// Максимальный размер одного Pawn-файла.
    ///
    /// Файлы больше этого значения пропускаются.
    pub max_file_size_bytes: u64,

    /// Разрешить поиск в скрытых директориях.
    pub include_hidden: bool,

    /// Дополнительные имена директорий для исключения.
    ///
    /// Сравнение выполняется без учёта регистра.
    pub ignored_directories: Vec<String>,
}

impl Default for PawnProjectScanOptions {
    fn default() -> Self {
        Self {
            max_depth: 64,
            max_files: 20_000,
            max_file_size_bytes: 16 * 1024 * 1024,
            include_hidden: false,
            ignored_directories: vec![
                ".git".into(),
                ".svn".into(),
                ".hg".into(),
                "target".into(),
                "node_modules".into(),
                "dist".into(),
                "build".into(),
                ".svelte-kit".into(),
                ".next".into(),
                ".cache".into(),
                ".idea".into(),
                ".vscode".into(),
            ],
        }
    }
}

/// Найденный Pawn-файл проекта.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnProjectFile {
    /// Абсолютный нормализованный путь.
    pub path: PathBuf,

    /// Нормализованный file URI.
    pub uri: String,

    /// Тип Pawn-файла.
    pub kind: WorkspaceDocumentKind,

    /// Размер файла в байтах.
    pub size_bytes: u64,
}

/// Причина пропуска файла или директории.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PawnProjectScanIssueKind {
    /// Не удалось нормализовать путь.
    Canonicalize,

    /// Не удалось прочитать директорию.
    DirectoryRead,

    /// Не удалось получить metadata.
    Metadata,

    /// Файл превышает максимальный размер.
    FileTooLarge,

    /// Не удалось получить информацию об элементе.
    EntryRead,
}

/// Информация о проблеме при сканировании.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnProjectScanIssue {
    pub path: PathBuf,
    pub kind: PawnProjectScanIssueKind,
    pub message: String,
}

/// Результат сканирования Pawn-проекта.
#[derive(Debug, Clone, Default)]
pub struct PawnProjectScanResult {
    /// Канонический корень проекта.
    pub root: PathBuf,

    /// Найденные Pawn-файлы.
    ///
    /// Список отсортирован по нормализованному пути.
    pub files: Vec<PawnProjectFile>,

    /// Проблемы, не позволившие обработать отдельные элементы.
    pub issues: Vec<PawnProjectScanIssue>,

    /// Количество пропущенных файлов из-за размера.
    pub oversized_files: usize,

    /// Количество пропущенных символических ссылок.
    pub skipped_symlinks: usize,

    /// Количество пропущенных директорий.
    pub skipped_directories: usize,

    /// true, если достигнут max_files.
    pub truncated: bool,
}

impl PawnProjectScanResult {
    /// Количество найденных .pwn.
    pub fn pawn_source_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.kind == WorkspaceDocumentKind::PawnSource)
            .count()
    }

    /// Количество найденных .inc.
    pub fn include_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.kind == WorkspaceDocumentKind::PawnInclude)
            .count()
    }

    /// Общее количество найденных файлов.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Возвращает true, если есть проблемы сканирования.
    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    /// Возвращает суммарный размер найденных файлов.
    pub fn total_size_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size_bytes).sum()
    }

    /// Ищет файл по пути.
    pub fn find_path(&self, path: &Path) -> Option<&PawnProjectFile> {
        self.files.iter().find(|file| file.path == path)
    }

    /// Ищет файл по URI.
    pub fn find_uri(&self, uri: &str) -> Option<&PawnProjectFile> {
        self.files.iter().find(|file| file.uri == uri)
    }
}

/// Ошибка запуска сканирования.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PawnProjectScanError {
    /// Корень проекта не существует.
    RootNotFound { path: PathBuf, message: String },

    /// Корень проекта не является директорией.
    RootIsNotDirectory { path: PathBuf },

    /// Невозможно получить канонический путь.
    Canonicalize { path: PathBuf, message: String },

    /// Сканирование остановлено по запросу Job System.
    Cancelled,
}

impl fmt::Display for PawnProjectScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RootNotFound { path, message } => {
                write!(
                    formatter,
                    "Не удалось открыть корень Pawn-проекта {}: {}",
                    path.display(),
                    message
                )
            }

            Self::RootIsNotDirectory { path } => {
                write!(
                    formatter,
                    "Корень Pawn-проекта не является директорией: {}",
                    path.display()
                )
            }

            Self::Canonicalize { path, message } => {
                write!(
                    formatter,
                    "Не удалось нормализовать путь {}: {}",
                    path.display(),
                    message
                )
            }
            Self::Cancelled => write!(formatter, "Сканирование Pawn Workspace отменено"),
        }
    }
}

impl std::error::Error for PawnProjectScanError {}

/// Сканирует Pawn-проект.
///
/// Символические ссылки не обходятся, даже если они указывают
/// на директории внутри корня проекта.
///
/// Это намеренное ограничение:
/// - предотвращает циклический обход;
/// - исключает выход за пределы проекта через symlink;
/// - обеспечивает предсказуемое время сканирования.
///
/// Ошибки отдельных директорий сохраняются в result.issues.
/// Они не прерывают сканирование остальных директорий.
pub fn scan_pawn_project(
    root: impl AsRef<Path>,
    options: PawnProjectScanOptions,
) -> Result<PawnProjectScanResult, PawnProjectScanError> {
    scan_pawn_project_with_cancel(root, options, || false)
}

/// Сканирует проект с кооперативной отменой между директориями и файлами.
pub fn scan_pawn_project_with_cancel<F>(
    root: impl AsRef<Path>,
    options: PawnProjectScanOptions,
    is_cancelled: F,
) -> Result<PawnProjectScanResult, PawnProjectScanError>
where
    F: Fn() -> bool,
{
    let requested_root = root.as_ref();

    let metadata =
        fs::metadata(requested_root).map_err(|error| PawnProjectScanError::RootNotFound {
            path: requested_root.to_path_buf(),
            message: error.to_string(),
        })?;

    if !metadata.is_dir() {
        return Err(PawnProjectScanError::RootIsNotDirectory {
            path: requested_root.to_path_buf(),
        });
    }

    let canonical_root =
        fs::canonicalize(requested_root).map_err(|error| PawnProjectScanError::Canonicalize {
            path: requested_root.to_path_buf(),
            message: error.to_string(),
        })?;

    let ignored_directories: HashSet<String> = options
        .ignored_directories
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();

    let mut result = PawnProjectScanResult {
        root: canonical_root.clone(),
        ..PawnProjectScanResult::default()
    };

    let mut scanner = PawnProjectScanner {
        root: canonical_root.clone(),
        options: &options,
        ignored_directories,
        is_cancelled: &is_cancelled,
        cancelled: false,
        visited_directories: HashSet::new(),
        result: &mut result,
    };

    scanner.visit_directory(&canonical_root, 0);

    if scanner.cancelled {
        return Err(PawnProjectScanError::Cancelled);
    }

    scanner.result.files.sort_by(|left, right| {
        left.path
            .to_string_lossy()
            .to_ascii_lowercase()
            .cmp(&right.path.to_string_lossy().to_ascii_lowercase())
    });

    scanner.result.issues.sort_by(|left, right| {
        left.path
            .to_string_lossy()
            .cmp(&right.path.to_string_lossy())
    });

    Ok(result)
}

struct PawnProjectScanner<'a> {
    root: PathBuf,
    is_cancelled: &'a dyn Fn() -> bool,
    cancelled: bool,
    options: &'a PawnProjectScanOptions,
    ignored_directories: HashSet<String>,
    visited_directories: HashSet<PathBuf>,
    result: &'a mut PawnProjectScanResult,
}

impl PawnProjectScanner<'_> {
    fn visit_directory(&mut self, directory: &Path, depth: usize) {
        if (self.is_cancelled)() {
            self.cancelled = true;
            return;
        }

        if self.cancelled || self.result.truncated {
            return;
        }

        if depth > self.options.max_depth {
            self.result.skipped_directories += 1;
            return;
        }

        let canonical_directory = match fs::canonicalize(directory) {
            Ok(path) => path,
            Err(error) => {
                self.push_issue(
                    directory,
                    PawnProjectScanIssueKind::DirectoryRead,
                    error.to_string(),
                );

                return;
            }
        };

        // Дополнительная защита от выхода за корень проекта.
        if !canonical_directory.starts_with(&self.root) {
            self.result.skipped_directories += 1;
            return;
        }

        // Не допускаем повторного обхода одной директории.
        if !self.visited_directories.insert(canonical_directory.clone()) {
            return;
        }

        let entries = match fs::read_dir(&canonical_directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.push_issue(
                    &canonical_directory,
                    PawnProjectScanIssueKind::DirectoryRead,
                    error.to_string(),
                );

                return;
            }
        };

        let mut entries: Vec<_> = entries
            .filter_map(|entry| match entry {
                Ok(entry) => Some(entry),
                Err(error) => {
                    self.result.issues.push(PawnProjectScanIssue {
                        path: canonical_directory.clone(),
                        kind: PawnProjectScanIssueKind::EntryRead,
                        message: error.to_string(),
                    });

                    None
                }
            })
            .collect();

        // Сортируем до обработки, чтобы порядок сканирования
        // не зависел от файловой системы.
        entries.sort_by(|left, right| {
            left.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .cmp(&right.file_name().to_string_lossy().to_ascii_lowercase())
        });

        for entry in entries {
            if (self.is_cancelled)() {
                self.cancelled = true;
                break;
            }

            if self.cancelled || self.result.truncated {
                break;
            }

            let path = entry.path();

            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(error) => {
                    self.push_issue(&path, PawnProjectScanIssueKind::Metadata, error.to_string());

                    continue;
                }
            };

            // Не следуем по символическим ссылкам.
            if file_type.is_symlink() {
                self.result.skipped_symlinks += 1;
                continue;
            }

            if file_type.is_dir() {
                if self.should_skip_directory(&path) {
                    self.result.skipped_directories += 1;
                    continue;
                }

                self.visit_directory(&path, depth + 1);
                continue;
            }

            if !file_type.is_file() {
                continue;
            }

            self.process_file(&path);
        }
    }

    fn should_skip_directory(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return true;
        };

        if !self.options.include_hidden && name.starts_with('.') {
            return true;
        }

        self.ignored_directories
            .contains(&name.to_ascii_lowercase())
    }

    fn process_file(&mut self, path: &Path) {
        let kind = WorkspaceDocumentKind::from_path(path);

        if !matches!(
            kind,
            WorkspaceDocumentKind::PawnSource | WorkspaceDocumentKind::PawnInclude
        ) {
            return;
        }

        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) => {
                self.push_issue(path, PawnProjectScanIssueKind::Metadata, error.to_string());

                return;
            }
        };

        let size_bytes = metadata.len();

        if size_bytes > self.options.max_file_size_bytes {
            self.result.oversized_files += 1;

            self.push_issue(
                path,
                PawnProjectScanIssueKind::FileTooLarge,
                format!(
                    "Размер файла {} байт превышает лимит {} байт",
                    size_bytes, self.options.max_file_size_bytes
                ),
            );

            return;
        }

        if self.result.files.len() >= self.options.max_files {
            self.result.truncated = true;
            return;
        }

        let canonical_path = match fs::canonicalize(path) {
            Ok(path) => path,
            Err(error) => {
                self.push_issue(
                    path,
                    PawnProjectScanIssueKind::Canonicalize,
                    error.to_string(),
                );

                return;
            }
        };

        if !canonical_path.starts_with(&self.root) {
            self.result.skipped_directories += 1;
            return;
        }

        let uri = path_to_uri(&canonical_path);

        self.result.files.push(PawnProjectFile {
            path: canonical_path,
            uri,
            kind,
            size_bytes,
        });
    }

    fn push_issue(&mut self, path: &Path, kind: PawnProjectScanIssueKind, message: String) {
        self.result.issues.push(PawnProjectScanIssue {
            path: path.to_path_buf(),
            kind,
            message,
        });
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

    use super::{scan_pawn_project, PawnProjectScanError, PawnProjectScanOptions};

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
                "samp_engine_project_scanner_{}_{}_{}",
                std::process::id(),
                timestamp,
                id
            ));

            fs::create_dir_all(&root).unwrap();

            Self { root }
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.root.join(relative);

            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn scan(&self) -> super::PawnProjectScanResult {
            scan_pawn_project(&self.root, PawnProjectScanOptions::default()).unwrap()
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn finds_pawn_source_files() {
        let project = TestProject::new();

        project.write("main.pwn", "public main() {}");
        project.write("gamemode.pwn", "public OnGameModeInit() {}");

        let result = project.scan();

        assert_eq!(result.pawn_source_count(), 2);
        assert_eq!(result.include_count(), 0);
    }

    #[test]
    fn finds_include_files() {
        let project = TestProject::new();

        project.write("include/a_samp.inc", "native print();");
        project.write("include/mysql.inc", "native mysql_connect();");

        let result = project.scan();

        assert_eq!(result.pawn_source_count(), 0);
        assert_eq!(result.include_count(), 2);
    }

    #[test]
    fn finds_files_recursively() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write("include/api.inc", "");
        project.write("include/nested/database/mysql.inc", "");

        let result = project.scan();

        assert_eq!(result.file_count(), 3);
    }

    #[test]
    fn ignores_non_pawn_files() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write("readme.md", "");
        project.write("config.json", "");
        project.write("image.png", "");

        let result = project.scan();

        assert_eq!(result.file_count(), 1);
    }

    #[test]
    fn matches_extensions_case_insensitively() {
        let project = TestProject::new();

        project.write("main.PWN", "");
        project.write("include/API.InC", "");

        let result = project.scan();

        assert_eq!(result.file_count(), 2);
    }

    #[test]
    fn returns_deterministic_sorted_results() {
        let project = TestProject::new();

        project.write("z_last.pwn", "");
        project.write("a_first.pwn", "");
        project.write("include/middle.inc", "");

        let result = project.scan();

        let paths: Vec<_> = result.files.iter().map(|file| file.path.clone()).collect();

        let mut sorted = paths.clone();
        sorted.sort_by(|left, right| {
            left.to_string_lossy()
                .to_ascii_lowercase()
                .cmp(&right.to_string_lossy().to_ascii_lowercase())
        });

        assert_eq!(paths, sorted);
    }

    #[test]
    fn ignores_git_and_build_directories() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write(".git/hooks/test.inc", "");
        project.write("target/debug/generated.pwn", "");
        project.write("node_modules/package/index.inc", "");
        project.write("dist/generated.pwn", "");

        let result = project.scan();

        assert_eq!(result.file_count(), 1);
        assert_eq!(result.files[0].path.file_name().unwrap(), "main.pwn");
    }

    #[test]
    fn supports_custom_ignored_directories() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write("generated/cache.inc", "");

        let mut options = PawnProjectScanOptions::default();
        options.ignored_directories.push("generated".into());

        let result = scan_pawn_project(&project.root, options).unwrap();

        assert_eq!(result.file_count(), 1);
    }

    #[test]
    fn can_include_hidden_directories() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write(".pawn-cache/generated.inc", "");

        let mut options = PawnProjectScanOptions::default();
        options.include_hidden = true;

        let result = scan_pawn_project(&project.root, options).unwrap();

        assert_eq!(result.file_count(), 2);
    }

    #[test]
    fn respects_maximum_depth() {
        let project = TestProject::new();

        project.write("main.pwn", "");
        project.write("level1/first.inc", "");
        project.write("level1/level2/second.inc", "");

        let mut options = PawnProjectScanOptions::default();
        options.max_depth = 1;

        let result = scan_pawn_project(&project.root, options).unwrap();

        assert_eq!(result.file_count(), 2);
    }

    #[test]
    fn respects_maximum_file_count() {
        let project = TestProject::new();

        project.write("a.pwn", "");
        project.write("b.pwn", "");
        project.write("c.pwn", "");

        let mut options = PawnProjectScanOptions::default();
        options.max_files = 2;

        let result = scan_pawn_project(&project.root, options).unwrap();

        assert_eq!(result.file_count(), 2);
        assert!(result.truncated);
    }

    #[test]
    fn skips_oversized_files() {
        let project = TestProject::new();

        project.write("small.pwn", "ok");
        project.write("large.pwn", "this file is too large");

        let mut options = PawnProjectScanOptions::default();
        options.max_file_size_bytes = 8;

        let result = scan_pawn_project(&project.root, options).unwrap();

        assert_eq!(result.file_count(), 1);
        assert_eq!(result.oversized_files, 1);
        assert!(result.has_issues());
    }

    #[test]
    fn reports_canonical_paths_and_file_uris() {
        let project = TestProject::new();

        project.write("main.pwn", "");

        let result = project.scan();
        let file = result.files.first().unwrap();

        assert!(file.path.is_absolute());
        assert!(file.uri.starts_with("file://"));
    }

    #[test]
    fn reports_total_size() {
        let project = TestProject::new();

        project.write("main.pwn", "12345");
        project.write("include/api.inc", "123");

        let result = project.scan();

        assert_eq!(result.total_size_bytes(), 8);
    }

    #[test]
    fn rejects_missing_project_root() {
        let missing = std::env::temp_dir().join(format!(
            "samp_engine_missing_project_{}",
            std::process::id()
        ));

        let result = scan_pawn_project(&missing, PawnProjectScanOptions::default());

        assert!(matches!(
            result,
            Err(PawnProjectScanError::RootNotFound { .. })
        ));
    }

    #[test]
    fn rejects_file_as_project_root() {
        let project = TestProject::new();
        let file = project.root.join("main.pwn");

        fs::write(&file, "").unwrap();

        let result = scan_pawn_project(&file, PawnProjectScanOptions::default());

        assert!(matches!(
            result,
            Err(PawnProjectScanError::RootIsNotDirectory { .. })
        ));
    }
}
