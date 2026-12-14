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
///
/// Поддерживает:
/// - Unix: /home/user/main.pwn
/// - Windows: C:/Projects/main.pwn
/// - Windows: C:\Projects\main.pwn
/// - UNC: \\server\share\main.pwn
/// - URI: file:///C:/Projects/main.pwn
/// - Virtual URI: untitled://pawn
pub(crate) fn normalize_uri(uri: &str) -> String {
    let uri = uri.trim().replace('\\', "/");

    if uri.is_empty() {
        return String::new();
    }

    // Уже готовый URI не преобразуем повторно.
    if uri.contains("://") {
        return uri;
    }

    // На Windows Path::is_absolute() не всегда распознаёт
    // Unix-подобные пути вида /project/main.pwn.
    //
    // Поэтому проверяем абсолютность самостоятельно.
    let is_unix_absolute = uri.starts_with('/');

    let is_windows_absolute = uri.as_bytes().get(1) == Some(&b':')
        && uri.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);

    let is_unc_absolute = uri.starts_with("//");

    if is_unix_absolute || is_windows_absolute || is_unc_absolute {
        return path_to_uri(Path::new(&uri));
    }

    uri
}

/// Преобразует файловый путь в URI.
///
/// Примеры:
/// - /home/user/main.pwn -> file:///home/user/main.pwn
/// - C:/Projects/main.pwn -> file:///C:/Projects/main.pwn
///
/// Windows canonicalize может возвращать пути с префиксом \\?\.
/// Перед созданием URI приводим такие пути к обычному виду.
pub(crate) fn path_to_uri(path: &Path) -> String {
    let raw_path = path.to_string_lossy();

    // Убираем Windows Extended-Length Path Prefix.
    //
    // \\?\C:\Project\main.pwn -> C:\Project\main.pwn
    //
    // Для UNC сохраняем сетевой путь:
    // \\?\UNC\server\share\file.inc -> \\server\share\file.inc
    let normalized_path = raw_path
        .strip_prefix(r"\\?\UNC\")
        .map(|path| format!(r"\\{path}"))
        .or_else(|| raw_path.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw_path.into_owned());

    let mut raw = normalized_path.replace('\\', "/");

    // Некоторые Windows APIs возвращают \\?\ пути в формате,
    // который не совпадает с исходным prefix после преобразования разделителей.
    // Удаляем extended prefix уже в нормализованном представлении.
    if let Some(unc_path) = raw.strip_prefix("//?/UNC/") {
        raw = format!("//{unc_path}");
    } else if let Some(drive_path) = raw.strip_prefix("//?/") {
        raw = drive_path.to_owned();
    }

    if raw.starts_with("//") {
        return format!("file:{raw}");
    }

    if raw.starts_with('/') {
        return format!("file://{raw}");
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
    fn strips_windows_extended_length_drive_prefix() {
        let uri = path_to_uri(Path::new(r"\\?\C:\Projects\main.pwn"));

        assert_eq!(uri, "file:///C:/Projects/main.pwn");
    }

    #[test]
    fn preserves_unc_path_after_stripping_extended_prefix() {
        let uri = path_to_uri(Path::new(r"\\?\UNC\server\share\main.pwn"));

        assert_eq!(uri, "file://server/share/main.pwn");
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
