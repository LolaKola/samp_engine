use serde::{Deserialize, Serialize};

use super::{location::SourceLocation, severity::DiagnosticSeverity};

/// Максимальная длина машинного кода диагностики.
pub const MAX_DIAGNOSTIC_CODE_LENGTH: usize = 128;

/// Стабильный машинный идентификатор диагностики.
///
/// Примеры:
/// - PAWN0001
/// - PAWN_UNDEFINED_SYMBOL
/// - VISUAL_INVALID_CONNECTION
/// - COMPILER001
///
/// Допускаются только ASCII-буквы, цифры, точка, дефис и подчёркивание.
///
/// Это позволяет использовать коды:
/// - в UI;
/// - в тестах;
/// - в логах;
/// - в фильтрации диагностики;
/// - в будущих интеграциях с LSP.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DiagnosticCode(String);

impl DiagnosticCode {
    pub const MAX_LENGTH: usize = MAX_DIAGNOSTIC_CODE_LENGTH;

    /// Создаёт и проверяет машинный код диагностики.
    pub fn new(value: impl Into<String>) -> Result<Self, &'static str> {
        let value = value.into();

        if value.is_empty() {
            return Err("Код диагностики не может быть пустым");
        }

        if value.len() > Self::MAX_LENGTH {
            return Err("Код диагностики превышает допустимую длину");
        }

        let is_valid = value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'));

        if !is_valid {
            return Err("Код диагностики содержит недопустимые символы");
        }

        Ok(Self(value))
    }

    /// Возвращает строковое представление кода.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DiagnosticCode {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<DiagnosticCode> for String {
    fn from(value: DiagnosticCode) -> Self {
        value.0
    }
}

/// Источник диагностики.
///
/// Каждый подсистемный модуль использует собственный источник,
/// чтобы frontend мог фильтровать сообщения по категориям.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSource {
    Pawn,
    Compiler,
    Visual,
    Project,
    Debugger,
}

/// Дополнительная информация, связанная с диагностикой.
///
/// Например:
/// - место первоначального объявления символа;
/// - место определения функции;
/// - исходный узел, связанный с ошибкой;
/// - другая позиция, объясняющая причину предупреждения.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedInformation {
    pub location: SourceLocation,
    pub message: String,
}

impl RelatedInformation {
    pub fn new(location: SourceLocation, message: impl Into<String>) -> Self {
        Self {
            location,
            message: message.into(),
        }
    }
}

/// Унифицированная диагностика Backend.
///
/// Эта структура не зависит от Tauri, UI, файловой системы,
/// Pawn Parser или Visual Scripting.
///
/// Все подсистемы должны преобразовывать свои ошибки
/// в эту модель на соответствующих границах.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Уровень важности.
    pub severity: DiagnosticSeverity,

    /// Подсистема, создавшая диагностику.
    pub source: DiagnosticSource,

    /// Стабильный машинный код.
    pub code: DiagnosticCode,

    /// Человекочитаемое описание проблемы.
    pub message: String,

    /// Позиция в исходном документе, если она известна.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<SourceLocation>,

    /// Дополнительные связанные сообщения.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_information: Vec<RelatedInformation>,

    /// ID Visual Graph, если диагностика относится к графу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_id: Option<String>,

    /// ID Visual Node, если диагностика относится к узлу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}

impl Diagnostic {
    /// Создаёт новую диагностику без привязки к исходному коду.
    pub fn new(
        severity: DiagnosticSeverity,
        source: DiagnosticSource,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            source,
            code,
            message: message.into(),
            location: None,
            related_information: Vec::new(),
            graph_id: None,
            node_id: None,
        }
    }

    /// Привязывает диагностику к исходному документу.
    pub fn with_location(mut self, location: SourceLocation) -> Self {
        self.location = Some(location);
        self
    }

    /// Добавляет дополнительную связанную информацию.
    pub fn with_related_information(mut self, information: RelatedInformation) -> Self {
        self.related_information.push(information);
        self
    }

    /// Привязывает диагностику к Visual Graph и Node.
    pub fn with_graph_context(
        mut self,
        graph_id: impl Into<String>,
        node_id: Option<String>,
    ) -> Self {
        self.graph_id = Some(graph_id.into());
        self.node_id = node_id;
        self
    }

    /// Добавляет дополнительную информацию после создания диагностики.
    pub fn add_related_information(&mut self, information: RelatedInformation) {
        self.related_information.push(information);
    }

    /// Проверяет, относится ли диагностика к конкретному Visual Graph.
    pub fn belongs_to_graph(&self, graph_id: &str) -> bool {
        self.graph_id.as_deref() == Some(graph_id)
    }

    /// Проверяет, относится ли диагностика к конкретному Visual Node.
    pub fn belongs_to_node(&self, node_id: &str) -> bool {
        self.node_id.as_deref() == Some(node_id)
    }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, DiagnosticCode, DiagnosticSource, RelatedInformation};

    use crate::diagnostics::{DiagnosticSeverity, SourceLocation, SourcePosition, SourceRange};

    #[test]
    fn creates_valid_diagnostic_code() {
        let code = DiagnosticCode::new("PAWN_UNDEFINED_SYMBOL").unwrap();

        assert_eq!(code.as_str(), "PAWN_UNDEFINED_SYMBOL");
    }

    #[test]
    fn accepts_common_diagnostic_code_formats() {
        for value in [
            "PAWN0001",
            "VISUAL_INVALID_CONNECTION",
            "compiler.error",
            "workspace-warning-01",
            "DEBUGGER_HINT_1",
        ] {
            assert!(
                DiagnosticCode::new(value).is_ok(),
                "Код должен быть допустимым: {value}"
            );
        }
    }

    #[test]
    fn rejects_empty_diagnostic_code() {
        assert!(DiagnosticCode::new("").is_err());
    }

    #[test]
    fn rejects_whitespace_in_diagnostic_code() {
        assert!(DiagnosticCode::new("PAWN ERROR").is_err());
        assert!(DiagnosticCode::new("PAWN\nERROR").is_err());
    }

    #[test]
    fn rejects_special_characters_in_diagnostic_code() {
        assert!(DiagnosticCode::new("PAWN/ERROR").is_err());
        assert!(DiagnosticCode::new("PAWN:ERROR").is_err());
        assert!(DiagnosticCode::new("PAWN@ERROR").is_err());
    }

    #[test]
    fn rejects_overlong_diagnostic_code() {
        let code = "A".repeat(DiagnosticCode::MAX_LENGTH + 1);

        assert!(DiagnosticCode::new(code).is_err());
    }

    #[test]
    fn serializes_and_deserializes_diagnostic_code() {
        let code = DiagnosticCode::new("PAWN001").unwrap();

        let serialized = serde_json::to_string(&code).unwrap();

        assert_eq!(serialized, "\"PAWN001\"");

        let deserialized: DiagnosticCode = serde_json::from_str(&serialized).unwrap();

        assert_eq!(code, deserialized);
    }

    #[test]
    fn rejects_invalid_diagnostic_code_during_deserialization() {
        let result = serde_json::from_str::<DiagnosticCode>("\"INVALID CODE\"");

        assert!(result.is_err());
    }

    #[test]
    fn creates_diagnostic() {
        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            DiagnosticCode::new("PAWN0001").unwrap(),
            "Неизвестный идентификатор",
        );

        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
        assert_eq!(diagnostic.source, DiagnosticSource::Pawn);
        assert_eq!(diagnostic.code.as_str(), "PAWN0001");
        assert_eq!(diagnostic.message, "Неизвестный идентификатор");

        assert!(diagnostic.location.is_none());
        assert!(diagnostic.related_information.is_empty());
        assert!(diagnostic.graph_id.is_none());
        assert!(diagnostic.node_id.is_none());
    }

    #[test]
    fn attaches_source_location() {
        let range =
            SourceRange::new(SourcePosition::new(4, 2), SourcePosition::new(4, 12)).unwrap();

        let location = SourceLocation::new("file:///project/main.pwn", range).unwrap();

        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Warning,
            DiagnosticSource::Pawn,
            DiagnosticCode::new("PAWN0002").unwrap(),
            "Неиспользуемая переменная",
        )
        .with_location(location.clone());

        assert_eq!(diagnostic.location, Some(location));
    }

    #[test]
    fn attaches_graph_context() {
        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Visual,
            DiagnosticCode::new("VISUAL001").unwrap(),
            "Некорректное соединение",
        )
        .with_graph_context("graph-123", Some("node-456".into()));

        assert!(diagnostic.belongs_to_graph("graph-123"));
        assert!(diagnostic.belongs_to_node("node-456"));

        assert!(!diagnostic.belongs_to_graph("another-graph"));
        assert!(!diagnostic.belongs_to_node("another-node"));
    }

    #[test]
    fn supports_graph_context_without_node() {
        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Visual,
            DiagnosticCode::new("VISUAL002").unwrap(),
            "Граф содержит некорректную структуру",
        )
        .with_graph_context("graph-123", None);

        assert_eq!(diagnostic.graph_id.as_deref(), Some("graph-123"));
        assert!(diagnostic.node_id.is_none());
    }

    #[test]
    fn adds_related_information() {
        let range = SourceRange::new(SourcePosition::new(0, 0), SourcePosition::new(0, 5)).unwrap();

        let location = SourceLocation::new("file:///project/main.pwn", range).unwrap();

        let information =
            RelatedInformation::new(location.clone(), "Символ впервые объявлен здесь");

        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            DiagnosticCode::new("PAWN0003").unwrap(),
            "Повторное объявление символа",
        )
        .with_related_information(information.clone());

        assert_eq!(diagnostic.related_information.len(), 1);
        assert_eq!(diagnostic.related_information[0], information);
    }

    #[test]
    fn adds_related_information_after_creation() {
        let location = SourceLocation::new(
            "file:///project/main.pwn",
            SourceRange::empty(SourcePosition::zero()),
        )
        .unwrap();

        let mut diagnostic = Diagnostic::new(
            DiagnosticSeverity::Information,
            DiagnosticSource::Project,
            DiagnosticCode::new("PROJECT001").unwrap(),
            "Информация о проекте",
        );

        diagnostic
            .add_related_information(RelatedInformation::new(location, "Связанная информация"));

        assert_eq!(diagnostic.related_information.len(), 1);
    }

    #[test]
    fn serializes_and_deserializes_complete_diagnostic() {
        let main_location = SourceLocation::new(
            "file:///project/main.pwn",
            SourceRange::new(SourcePosition::new(10, 4), SourcePosition::new(10, 14)).unwrap(),
        )
        .unwrap();

        let related_location = SourceLocation::new(
            "file:///project/includes/player.inc",
            SourceRange::new(SourcePosition::new(2, 0), SourcePosition::new(2, 12)).unwrap(),
        )
        .unwrap();

        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            DiagnosticCode::new("PAWN_UNDEFINED_SYMBOL").unwrap(),
            "Неизвестный идентификатор",
        )
        .with_location(main_location)
        .with_related_information(RelatedInformation::new(
            related_location,
            "Проверь объявление в подключённых файлах",
        ));

        let serialized = serde_json::to_string_pretty(&diagnostic).unwrap();

        let deserialized: Diagnostic = serde_json::from_str(&serialized).unwrap();

        assert_eq!(diagnostic, deserialized);
    }

    #[test]
    fn omits_empty_optional_fields_from_json() {
        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Hint,
            DiagnosticSource::Project,
            DiagnosticCode::new("PROJECT_HINT").unwrap(),
            "Подсказка",
        );

        let value = serde_json::to_value(&diagnostic).unwrap();

        assert!(value.get("location").is_none());
        assert!(value.get("related_information").is_none());
        assert!(value.get("graph_id").is_none());
        assert!(value.get("node_id").is_none());
    }

    #[test]
    fn supports_all_diagnostic_sources() {
        let sources = [
            DiagnosticSource::Pawn,
            DiagnosticSource::Compiler,
            DiagnosticSource::Visual,
            DiagnosticSource::Project,
            DiagnosticSource::Debugger,
        ];

        for source in sources {
            let serialized = serde_json::to_string(&source).unwrap();

            let deserialized: DiagnosticSource = serde_json::from_str(&serialized).unwrap();

            assert_eq!(source, deserialized);
        }
    }
}
