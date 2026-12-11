use serde::{Deserialize, Serialize};

/// Уровень важности диагностики.
///
/// Числовые значения, возвращаемые `as_lsp_number`, соответствуют
/// DiagnosticSeverity из Language Server Protocol:
/// Error = 1, Warning = 2, Information = 3, Hint = 4.
///
/// Внутри нашей модели значения сериализуются строками:
/// "error", "warning", "information", "hint".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

impl DiagnosticSeverity {
    /// Возвращает числовое значение уровня важности для LSP.
    pub const fn as_lsp_number(self) -> u8 {
        match self {
            Self::Error => 1,
            Self::Warning => 2,
            Self::Information => 3,
            Self::Hint => 4,
        }
    }
}

impl TryFrom<u8> for DiagnosticSeverity {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, &'static str> {
        match value {
            1 => Ok(Self::Error),
            2 => Ok(Self::Warning),
            3 => Ok(Self::Information),
            4 => Ok(Self::Hint),
            _ => Err("Неизвестный уровень важности диагностики"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DiagnosticSeverity;

    #[test]
    fn maps_severity_to_lsp_numbers() {
        assert_eq!(DiagnosticSeverity::Error.as_lsp_number(), 1);
        assert_eq!(DiagnosticSeverity::Warning.as_lsp_number(), 2);
        assert_eq!(DiagnosticSeverity::Information.as_lsp_number(), 3);
        assert_eq!(DiagnosticSeverity::Hint.as_lsp_number(), 4);
    }

    #[test]
    fn converts_lsp_numbers_to_severity() {
        assert_eq!(
            DiagnosticSeverity::try_from(1),
            Ok(DiagnosticSeverity::Error)
        );

        assert_eq!(
            DiagnosticSeverity::try_from(2),
            Ok(DiagnosticSeverity::Warning)
        );

        assert_eq!(
            DiagnosticSeverity::try_from(3),
            Ok(DiagnosticSeverity::Information)
        );

        assert_eq!(
            DiagnosticSeverity::try_from(4),
            Ok(DiagnosticSeverity::Hint)
        );
    }

    #[test]
    fn rejects_unknown_lsp_severity() {
        assert!(DiagnosticSeverity::try_from(0).is_err());
        assert!(DiagnosticSeverity::try_from(5).is_err());
    }

    #[test]
    fn serializes_severity_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&DiagnosticSeverity::Error).unwrap(),
            "\"error\""
        );

        assert_eq!(
            serde_json::to_string(&DiagnosticSeverity::Information).unwrap(),
            "\"information\""
        );
    }

    #[test]
    fn deserializes_severity() {
        let severity: DiagnosticSeverity = serde_json::from_str("\"warning\"").unwrap();

        assert_eq!(severity, DiagnosticSeverity::Warning);
    }
}
