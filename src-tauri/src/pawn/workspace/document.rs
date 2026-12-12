//! Pawn Workspace Document.
//!
//! Хранит состояние одного документа Workspace.
//! Не зависит от Tauri и Frontend.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Тип исходного Pawn-документа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceDocumentKind {
    /// Основной Pawn-файл.
    PawnSource,

    /// Pawn Include.
    PawnInclude,

    /// Неизвестный или неподдерживаемый тип.
    Other,
}

impl WorkspaceDocumentKind {
    pub fn from_path(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("pwn") => Self::PawnSource,
            Some("inc") => Self::PawnInclude,
            _ => Self::Other,
        }
    }
}

/// Документ, зарегистрированный в Workspace.
#[derive(Debug, Clone)]
pub struct WorkspaceDocument {
    /// Нормализованный URI документа.
    pub uri: String,

    /// Файловый путь, если документ является обычным файлом.
    pub path: Option<PathBuf>,

    /// Тип документа.
    pub kind: WorkspaceDocumentKind,

    /// Исходный текст.
    ///
    /// Для документов, загруженных только через Include Index,
    /// текст может отсутствовать.
    pub text: Option<Arc<str>>,

    /// Версия документа от редактора.
    ///
    /// None означает, что версия неизвестна
    /// или документ загружен из файловой системы.
    pub version: Option<i64>,

    /// Открыт ли документ в редакторе.
    pub is_open: bool,

    /// Является ли документ явно зарегистрированным документом Workspace.
    ///
    /// false означает, что документ был добавлен автоматически
    /// как зависимость другого Pawn-документа.
    pub is_explicit: bool,

    /// Выполнена ли индексация последнего содержимого.
    pub is_indexed: bool,
}

impl WorkspaceDocument {
    pub fn new(
        uri: impl Into<String>,
        path: Option<PathBuf>,
        text: Option<Arc<str>>,
        version: Option<i64>,
        is_open: bool,
        is_explicit: bool,
    ) -> Self {
        let uri = normalize_uri(&uri.into());

        let kind = path
            .as_deref()
            .map(WorkspaceDocumentKind::from_path)
            .unwrap_or(WorkspaceDocumentKind::Other);

        Self {
            uri,
            path,
            kind,
            text,
            version,
            is_open,
            is_explicit,
            is_indexed: false,
        }
    }

    /// Проверяет, доступен ли исходный текст документа.
    pub fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// Проверяет, является ли документ Pawn-файлом.
    pub fn is_pawn_document(&self) -> bool {
        matches!(
            self.kind,
            WorkspaceDocumentKind::PawnSource | WorkspaceDocumentKind::PawnInclude
        )
    }

    /// Создаёт документ, добавленный как внешняя зависимость.
    pub(crate) fn indexed(uri: impl Into<String>, path: PathBuf) -> Self {
        Self::new(uri, Some(path), None, None, false, false)
    }
}

/// Приводит URI к единому представлению.
///
/// Абсолютные файловые пути преобразуются в file URI.
/// Уже существующие URI сохраняются.
pub(crate) fn normalize_uri(uri: &str) -> String {
    let uri = uri.trim().replace('\\', "/");

    if uri.is_empty() {
        return String::new();
    }

    if uri.starts_with("file://") || uri.contains("://") {
        return uri;
    }

    let path = Path::new(&uri);

    if path.is_absolute() {
        return path_to_uri(path);
    }

    uri
}

/// Преобразует файловый путь в URI.
///
/// Примеры:
/// - /home/user/main.pwn -> file:///home/user/main.pwn
/// - C:/Projects/main.pwn -> file:///C:/Projects/main.pwn
pub(crate) fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");

    if raw.starts_with("//") {
        return format!("file:{raw}");
    }

    if raw.starts_with('/') {
        return format!("file://{raw}");
    }

    let is_windows_drive = raw.as_bytes().get(1) == Some(&b':');

    if is_windows_drive {
        return format!("file:///{raw}");
    }

    format!("file:///{raw}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{normalize_uri, path_to_uri, WorkspaceDocument, WorkspaceDocumentKind};

    #[test]
    fn detects_pawn_source_document() {
        let document = WorkspaceDocument::new(
            "file:///project/main.pwn",
            Some(PathBuf::from("/project/main.pwn")),
            None,
            Some(1),
            true,
            true,
        );

        assert_eq!(document.kind, WorkspaceDocumentKind::PawnSource);
        assert!(document.is_pawn_document());
    }

    #[test]
    fn detects_pawn_include_document() {
        let document = WorkspaceDocument::new(
            "file:///project/include/api.inc",
            Some(PathBuf::from("/project/include/api.inc")),
            None,
            None,
            false,
            false,
        );

        assert_eq!(document.kind, WorkspaceDocumentKind::PawnInclude);
        assert!(document.is_pawn_document());
    }

    #[test]
    fn normalizes_absolute_path_to_file_uri() {
        let uri = normalize_uri("/project/main.pwn");

        assert_eq!(uri, "file:///project/main.pwn");
    }

    #[test]
    fn keeps_virtual_uri_unchanged() {
        let uri = normalize_uri("untitled://pawn");

        assert_eq!(uri, "untitled://pawn");
    }

    #[test]
    fn converts_absolute_path_to_uri() {
        let uri = path_to_uri(Path::new("/project/main.pwn"));

        assert_eq!(uri, "file:///project/main.pwn");
    }

    use std::path::Path;
}
