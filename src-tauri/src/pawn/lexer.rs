//! Lexer для языка Pawn.
//!
//! Lexer преобразует исходный Pawn-код в последовательность токенов.
//!
//! Основные особенности:
//! - UTF-8-safe обход исходного текста;
//! - byte ranges для безопасного получения исходных фрагментов;
//! - UTF-16 positions для будущего Language Server;
//! - Pawn keywords и распространённые Pawn tags;
//! - числовые, строковые и символьные литералы;
//! - однострочные и многострочные комментарии;
//! - директивы препроцессора;
//! - longest-match распознавание операторов;
//! - структурированные Diagnostics.
//!
//! Lexer не выполняет:
//! - раскрытие #define;
//! - обработку #include;
//! - вычисление #if;
//! - построение AST;
//! - семантический анализ.
//!
//! Это задачи следующих этапов Pawn Language Engine.

use std::ops::Range;

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
    SourcePosition, SourceRange,
};

// ============================================================================
// PAWN KEYWORDS
// ============================================================================

/// Зарезервированные ключевые слова Pawn.
///
/// Pawn чувствителен к регистру, поэтому распознавание выполняется
/// по точному совпадению написания.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PawnKeyword {
    Assert,
    Break,
    Case,
    Char,
    Const,
    Continue,
    Default,
    Do,
    Else,
    Exit,
    For,
    Forward,
    Goto,
    If,
    Native,
    New,
    Operator,
    Public,
    Return,
    Sleep,
    State,
    Static,
    Stock,
    Switch,
    While,
    Enum,
    Sizeof,
    Tagof,
    Typedef,
    Typeset,
    True,
    False,
}

/// Определяет, является ли идентификатор ключевым словом Pawn.
fn keyword_from_str(value: &str) -> Option<PawnKeyword> {
    match value {
        "assert" => Some(PawnKeyword::Assert),
        "break" => Some(PawnKeyword::Break),
        "case" => Some(PawnKeyword::Case),
        "char" => Some(PawnKeyword::Char),
        "const" => Some(PawnKeyword::Const),
        "continue" => Some(PawnKeyword::Continue),
        "default" => Some(PawnKeyword::Default),
        "do" => Some(PawnKeyword::Do),
        "else" => Some(PawnKeyword::Else),
        "exit" => Some(PawnKeyword::Exit),
        "for" => Some(PawnKeyword::For),
        "forward" => Some(PawnKeyword::Forward),
        "goto" => Some(PawnKeyword::Goto),
        "if" => Some(PawnKeyword::If),
        "native" => Some(PawnKeyword::Native),
        "new" => Some(PawnKeyword::New),
        "operator" => Some(PawnKeyword::Operator),
        "public" => Some(PawnKeyword::Public),
        "return" => Some(PawnKeyword::Return),
        "sleep" => Some(PawnKeyword::Sleep),
        "state" => Some(PawnKeyword::State),
        "static" => Some(PawnKeyword::Static),
        "stock" => Some(PawnKeyword::Stock),
        "switch" => Some(PawnKeyword::Switch),
        "while" => Some(PawnKeyword::While),
        "enum" => Some(PawnKeyword::Enum),
        "sizeof" => Some(PawnKeyword::Sizeof),
        "tagof" => Some(PawnKeyword::Tagof),
        "typedef" => Some(PawnKeyword::Typedef),
        "typeset" => Some(PawnKeyword::Typeset),
        "true" => Some(PawnKeyword::True),
        "false" => Some(PawnKeyword::False),
        _ => None,
    }
}

// ============================================================================
// PAWN TAGS
// ============================================================================

/// Распространённые встроенные Pawn/SA-MP tags.
///
/// Пользовательские tags остаются обычными Identifier.
/// Позже Parser сможет определять их по контексту.
fn is_builtin_tag(value: &str) -> bool {
    matches!(
        value,
        "Float"
            | "bool"
            | "Text"
            | "PlayerText"
            | "Text3D"
            | "Menu"
            | "Key"
            | "File"
            | "DBResult"
            | "Cache"
            | "Regex"
            | "Iterator"
            | "MapIcon"
            | "GangZone"
            | "PlayerBar"
            | "Object"
            | "Vehicle"
            | "Actor"
            | "TextDraw"
            | "PlayerTextDraw"
    )
}

// ============================================================================
// PREPROCESSOR
// ============================================================================

/// Известные директивы Pawn preprocessor.
///
/// Неизвестные директивы также сохраняются как Directive(Unknown),
/// чтобы Lexer не терял исходную информацию.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreprocessorDirective {
    Include,
    TryInclude,
    Define,
    Undef,
    If,
    ElseIf,
    Else,
    EndIf,
    EndInput,
    EndScript,
    Assert,
    Pragma,
    Line,
    Error,
    Unknown,
}

fn directive_from_str(value: &str) -> PreprocessorDirective {
    match value {
        "include" => PreprocessorDirective::Include,
        "tryinclude" => PreprocessorDirective::TryInclude,
        "define" => PreprocessorDirective::Define,
        "undef" => PreprocessorDirective::Undef,
        "if" => PreprocessorDirective::If,
        "elseif" => PreprocessorDirective::ElseIf,
        "else" => PreprocessorDirective::Else,
        "endif" => PreprocessorDirective::EndIf,
        "endinput" => PreprocessorDirective::EndInput,
        "endscript" => PreprocessorDirective::EndScript,
        "assert" => PreprocessorDirective::Assert,
        "pragma" => PreprocessorDirective::Pragma,
        "line" => PreprocessorDirective::Line,
        "error" => PreprocessorDirective::Error,
        _ => PreprocessorDirective::Unknown,
    }
}

// ============================================================================
// OPERATORS
// ============================================================================

/// Операторы Pawn.
///
/// Lexer использует longest-match:
/// например, `>>>=` распознаётся целиком, а не как несколько
/// отдельных операторов.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorKind {
    Plus,
    Minus,
    Multiply,
    Divide,
    Modulo,

    Increment,
    Decrement,

    Assign,
    AddAssign,
    SubtractAssign,
    MultiplyAssign,
    DivideAssign,
    ModuloAssign,

    Equal,
    NotEqual,

    Less,
    LessEqual,
    Greater,
    GreaterEqual,

    LogicalAnd,
    LogicalOr,
    LogicalNot,

    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,
    BitwiseNot,

    BitwiseAndAssign,
    BitwiseOrAssign,
    BitwiseXorAssign,

    ShiftLeft,
    ShiftRight,
    ShiftRightUnsigned,

    ShiftLeftAssign,
    ShiftRightAssign,
    ShiftRightUnsignedAssign,

    Arrow,

    Question,

    // Альтернативные текстовые операторы Pawn.
    WordAnd,
    WordOr,
    WordNot,
}

// ============================================================================
// PUNCTUATION
// ============================================================================

/// Разделители и пунктуация Pawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PunctuationKind {
    LeftParenthesis,
    RightParenthesis,

    LeftBrace,
    RightBrace,

    LeftBracket,
    RightBracket,

    Semicolon,
    Colon,
    Comma,

    Dot,
    Ellipsis,

    Hash,
    At,
    Dollar,

    Backslash,
}

// ============================================================================
// TOKEN KIND
// ============================================================================

/// Категория токена.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Зарезервированное ключевое слово Pawn.
    Keyword(PawnKeyword),

    /// Встроенный Pawn/SA-MP tag.
    TagName,

    /// Обычный идентификатор.
    Identifier,

    /// Директива препроцессора, например #include.
    Directive(PreprocessorDirective),

    /// Целочисленный литерал.
    IntegerLiteral,

    /// Числовой литерал с плавающей точкой.
    FloatLiteral,

    /// Строковый литерал.
    StringLiteral,

    /// Символьный литерал.
    CharacterLiteral,

    /// Однострочный комментарий.
    LineComment,

    /// Многострочный комментарий.
    BlockComment,

    /// Документационный комментарий.
    DocComment,

    /// Оператор.
    Operator(OperatorKind),

    /// Пунктуация.
    Punctuation(PunctuationKind),

    /// Некорректный токен.
    Invalid,

    /// Конец файла.
    EndOfFile,
}

impl TokenKind {
    /// Проверяет, является ли токен концом документа.
    pub fn is_eof(self) -> bool {
        matches!(self, Self::EndOfFile)
    }

    /// Проверяет, является ли токен комментарием.
    pub fn is_comment(self) -> bool {
        matches!(
            self,
            Self::LineComment | Self::BlockComment | Self::DocComment
        )
    }

    /// Проверяет, является ли токен литералом.
    pub fn is_literal(self) -> bool {
        matches!(
            self,
            Self::IntegerLiteral
                | Self::FloatLiteral
                | Self::StringLiteral
                | Self::CharacterLiteral
        )
    }
}

// ============================================================================
// TOKEN
// ============================================================================

/// Отдельный токен исходного Pawn-документа.
///
/// `range` использует UTF-16 координаты и подходит для LSP.
///
/// `byte_range` содержит UTF-8 byte offsets и подходит для:
/// - извлечения исходного текста;
/// - изменения текста;
/// - построения Source Map;
/// - перехода от токенов к исходнику.
///
/// Диапазоны полуоткрытые: [start, end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,

    /// Исходное написание токена.
    pub lexeme: String,

    /// LSP-compatible UTF-16 range.
    pub range: SourceRange,

    /// UTF-8 byte range внутри исходной строки.
    pub byte_range: Range<usize>,
}

impl Token {
    /// Возвращает исходный текст токена.
    pub fn as_str(&self) -> &str {
        &self.lexeme
    }

    /// Проверяет, является ли токен EOF.
    pub fn is_eof(&self) -> bool {
        self.kind.is_eof()
    }

    /// Проверяет, является ли токен комментарием.
    pub fn is_comment(&self) -> bool {
        self.kind.is_comment()
    }

    /// Проверяет, является ли токен литералом.
    pub fn is_literal(&self) -> bool {
        self.kind.is_literal()
    }
}

// ============================================================================
// LEX RESULT
// ============================================================================

/// Результат лексического анализа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexResult {
    /// Все токены, включая EOF.
    ///
    /// Комментарии сохраняются в последовательности токенов.
    /// Пробельные символы отдельными токенами не становятся.
    pub tokens: Vec<Token>,

    /// Диагностики Lexer.
    pub diagnostics: Vec<Diagnostic>,
}

impl LexResult {
    /// Проверяет, есть ли ошибки лексического анализа.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    /// Возвращает количество токенов без EOF.
    pub fn token_count(&self) -> usize {
        self.tokens.iter().filter(|token| !token.is_eof()).count()
    }
}

// ============================================================================
// LEXER
// ============================================================================

/// Pawn Lexer.
///
/// Обход выполняется по UTF-8 byte offsets, но позиции документа
/// считаются в UTF-16 code units.
///
/// Это важно для совместимости с Language Server Protocol.
pub struct Lexer<'a> {
    source: &'a str,
    uri: String,

    /// Текущий UTF-8 byte offset.
    offset: usize,

    /// Текущая UTF-16 позиция.
    position: SourcePosition,

    /// Есть ли на текущей строке уже значимый код.
    ///
    /// Используется для распознавания директив препроцессора:
    /// #include, #define, #if и т.д.
    line_has_non_whitespace: bool,

    diagnostics: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    /// Создаёт Lexer для исходного текста.
    pub fn new(source: &'a str, uri: impl Into<String>) -> Self {
        let uri = uri.into();

        let uri = if uri.trim().is_empty() {
            "untitled://pawn".to_string()
        } else {
            uri
        };

        Self {
            source,
            uri,
            offset: 0,
            position: SourcePosition::zero(),
            line_has_non_whitespace: false,
            diagnostics: Vec::new(),
        }
    }

    /// Выполняет лексический анализ.
    ///
    /// Возвращает токены и диагностики.
    pub fn lex(mut self) -> LexResult {
        let mut tokens = Vec::new();

        while self.offset < self.source.len() {
            self.skip_whitespace();

            if self.offset >= self.source.len() {
                break;
            }

            let Some(current) = self.peek_char() else {
                break;
            };

            let token = if current == '/' && self.peek_next_char() == Some('/') {
                self.scan_line_comment()
            } else if current == '/' && self.peek_next_char() == Some('*') {
                self.scan_block_comment()
            } else if current == '#' && !self.line_has_non_whitespace {
                self.scan_directive_or_hash()
            } else if current == '"' {
                self.scan_quoted_literal('"', TokenKind::StringLiteral)
            } else if current == '\'' {
                self.scan_quoted_literal('\'', TokenKind::CharacterLiteral)
            } else if current.is_ascii_digit()
                || (current == '.'
                    && self
                        .peek_next_char()
                        .is_some_and(|next| next.is_ascii_digit()))
            {
                self.scan_number()
            } else if Self::is_identifier_start(current) {
                self.scan_identifier()
            } else if let Some(token) = self.scan_operator() {
                token
            } else if let Some(token) = self.scan_punctuation() {
                token
            } else {
                self.scan_invalid_character()
            };

            // Комментарии не делают строку значимой для препроцессора.
            // Остальные токены делают.
            if !token.is_comment() {
                self.line_has_non_whitespace = true;
            }

            tokens.push(token);
        }

        let eof_position = self.position;
        let eof_offset = self.offset;

        tokens.push(Token {
            kind: TokenKind::EndOfFile,
            lexeme: String::new(),
            range: SourceRange::empty(eof_position),
            byte_range: eof_offset..eof_offset,
        });

        LexResult {
            tokens,
            diagnostics: self.diagnostics,
        }
    }

    // ========================================================================
    // BASIC CURSOR
    // ========================================================================

    fn remaining(&self) -> &str {
        &self.source[self.offset..]
    }

    fn peek_char(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    fn peek_next_char(&self) -> Option<char> {
        self.remaining().chars().nth(1)
    }

    /// Перемещает курсор на один Unicode scalar value.
    ///
    /// byte offset увеличивается на UTF-8 длину символа.
    /// character увеличивается на UTF-16 длину символа.
    fn advance_char(&mut self) -> Option<char> {
        let current = self.peek_char()?;

        self.offset += current.len_utf8();

        match current {
            '\r' => {
                // CRLF считается одной новой строкой.
                // Самостоятельный CR также считается переводом строки.
                if self.peek_char() != Some('\n') {
                    self.position.line = self.position.line.saturating_add(1);
                    self.position.character = 0;
                    self.line_has_non_whitespace = false;
                }
            }

            '\n' | '\u{2028}' | '\u{2029}' => {
                self.position.line = self.position.line.saturating_add(1);
                self.position.character = 0;
                self.line_has_non_whitespace = false;
            }

            other => {
                self.position.character = self
                    .position
                    .character
                    .saturating_add(other.len_utf16() as u32);
            }
        }

        Some(current)
    }

    fn skip_whitespace(&mut self) {
        while let Some(current) = self.peek_char() {
            if !current.is_whitespace() {
                break;
            }

            self.advance_char();
        }
    }

    fn make_token(
        &self,
        start_offset: usize,
        start_position: SourcePosition,
        kind: TokenKind,
    ) -> Token {
        let byte_range = start_offset..self.offset;

        // Все смещения устанавливаются только на границах UTF-8 символов.
        // Поэтому slicing остаётся безопасным.
        let lexeme = self.source[byte_range.clone()].to_string();

        Token {
            kind,
            lexeme,
            range: SourceRange {
                start: start_position,
                end: self.position,
            },
            byte_range,
        }
    }

    // ========================================================================
    // DIAGNOSTICS
    // ========================================================================

    fn push_diagnostic(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        range: SourceRange,
    ) {
        let code = DiagnosticCode::new(code)
            .expect("Lexer diagnostic codes must be valid static identifiers");

        let mut diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            code,
            message,
        );

        if let Ok(location) = SourceLocation::new(self.uri.clone(), range) {
            diagnostic = diagnostic.with_location(location);
        }

        self.diagnostics.push(diagnostic);
    }

    fn push_current_diagnostic(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        start: SourcePosition,
    ) {
        let range = SourceRange {
            start,
            end: self.position,
        };

        self.push_diagnostic(code, message, range);
    }

    // ========================================================================
    // IDENTIFIERS
    // ========================================================================

    fn is_identifier_start(character: char) -> bool {
        character.is_ascii_alphabetic() || character == '_'
    }

    fn is_identifier_continue(character: char) -> bool {
        character.is_ascii_alphanumeric() || character == '_'
    }

    fn scan_identifier(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        while let Some(current) = self.peek_char() {
            if !Self::is_identifier_continue(current) {
                break;
            }

            self.advance_char();
        }

        let value = &self.source[start_offset..self.offset];

        let kind = if let Some(keyword) = keyword_from_str(value) {
            TokenKind::Keyword(keyword)
        } else if is_builtin_tag(value) {
            TokenKind::TagName
        } else {
            match value {
                "and" => TokenKind::Operator(OperatorKind::WordAnd),
                "or" => TokenKind::Operator(OperatorKind::WordOr),
                "not" => TokenKind::Operator(OperatorKind::WordNot),
                _ => TokenKind::Identifier,
            }
        };

        self.make_token(start_offset, start_position, kind)
    }

    // ========================================================================
    // PREPROCESSOR DIRECTIVES
    // ========================================================================

    fn scan_directive_or_hash(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        // Съедаем '#'.
        self.advance_char();

        let Some(next) = self.peek_char() else {
            return self.make_token(
                start_offset,
                start_position,
                TokenKind::Punctuation(PunctuationKind::Hash),
            );
        };

        if !next.is_ascii_alphabetic() && next != '_' {
            return self.make_token(
                start_offset,
                start_position,
                TokenKind::Punctuation(PunctuationKind::Hash),
            );
        }

        while let Some(current) = self.peek_char() {
            if !Self::is_identifier_continue(current) {
                break;
            }

            self.advance_char();
        }

        let directive_name = &self.source[start_offset + 1..self.offset];

        self.make_token(
            start_offset,
            start_position,
            TokenKind::Directive(directive_from_str(directive_name)),
        )
    }

    // ========================================================================
    // COMMENTS
    // ========================================================================

    fn scan_line_comment(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        let is_documentation =
            self.remaining().starts_with("///") || self.remaining().starts_with("//!");

        // //
        self.advance_char();
        self.advance_char();

        while let Some(current) = self.peek_char() {
            if matches!(current, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
                break;
            }

            self.advance_char();
        }

        let kind = if is_documentation {
            TokenKind::DocComment
        } else {
            TokenKind::LineComment
        };

        self.make_token(start_offset, start_position, kind)
    }

    fn scan_block_comment(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        let is_documentation =
            self.remaining().starts_with("/**") || self.remaining().starts_with("/*!");

        // /*
        self.advance_char();
        self.advance_char();

        let mut terminated = false;

        while self.offset < self.source.len() {
            if self.remaining().starts_with("*/") {
                self.advance_char();
                self.advance_char();
                terminated = true;
                break;
            }

            self.advance_char();
        }

        if !terminated {
            self.push_current_diagnostic(
                "PAWN_LEX_UNTERMINATED_COMMENT",
                "Незакрытый многострочный комментарий Pawn",
                start_position,
            );
        }

        let kind = if is_documentation {
            TokenKind::DocComment
        } else {
            TokenKind::BlockComment
        };

        self.make_token(start_offset, start_position, kind)
    }

    // ========================================================================
    // STRING / CHARACTER LITERALS
    // ========================================================================

    fn scan_quoted_literal(&mut self, quote: char, token_kind: TokenKind) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        // Открывающая кавычка.
        self.advance_char();

        let mut terminated = false;

        while let Some(current) = self.peek_char() {
            if current == quote {
                self.advance_char();
                terminated = true;
                break;
            }

            // Неэкранированный перевод строки завершает некорректный литерал.
            if matches!(current, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
                break;
            }

            if current == '\\' {
                self.advance_char();

                // Escape-последовательность.
                if let Some(escaped) = self.peek_char() {
                    self.advance_char();

                    // Поддерживаем продолжение строки через CRLF.
                    if escaped == '\r' && self.peek_char() == Some('\n') {
                        self.advance_char();
                    }
                }

                continue;
            }

            self.advance_char();
        }

        if !terminated {
            let (code, message) = match token_kind {
                TokenKind::StringLiteral => (
                    "PAWN_LEX_UNTERMINATED_STRING",
                    "Незакрытый строковый литерал Pawn",
                ),
                TokenKind::CharacterLiteral => (
                    "PAWN_LEX_UNTERMINATED_CHARACTER",
                    "Незакрытый символьный литерал Pawn",
                ),
                _ => ("PAWN_LEX_UNTERMINATED_LITERAL", "Незакрытый литерал Pawn"),
            };

            self.push_current_diagnostic(code, message, start_position);
        }

        self.make_token(start_offset, start_position, token_kind)
    }

    // ========================================================================
    // NUMBERS
    // ========================================================================

    fn scan_number(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        let mut is_float = false;
        let mut is_invalid = false;

        // Hexadecimal literal: 0xFF, 0XFF.
        if self.remaining().starts_with("0x") || self.remaining().starts_with("0X") {
            self.advance_char();
            self.advance_char();

            let digits_start = self.offset;

            while let Some(current) = self.peek_char() {
                if !current.is_ascii_hexdigit() {
                    break;
                }

                self.advance_char();
            }

            if self.offset == digits_start {
                is_invalid = true;

                self.push_current_diagnostic(
                    "PAWN_LEX_INVALID_HEX_LITERAL",
                    "Шестнадцатеричный литерал должен содержать хотя бы одну цифру",
                    start_position,
                );
            }

            let kind = if is_invalid {
                TokenKind::Invalid
            } else {
                TokenKind::IntegerLiteral
            };

            return self.make_token(start_offset, start_position, kind);
        }

        // Leading decimal point: .5
        if self.peek_char() == Some('.') {
            is_float = true;
            self.advance_char();

            while self
                .peek_char()
                .is_some_and(|current| current.is_ascii_digit())
            {
                self.advance_char();
            }
        } else {
            // Integer part.
            while self
                .peek_char()
                .is_some_and(|current| current.is_ascii_digit())
            {
                self.advance_char();
            }

            // Fractional part.
            //
            // Точку считаем десятичной частью только тогда,
            // когда после неё идёт цифра.
            if self.peek_char() == Some('.')
                && self
                    .peek_next_char()
                    .is_some_and(|current| current.is_ascii_digit())
            {
                is_float = true;
                self.advance_char();

                while self
                    .peek_char()
                    .is_some_and(|current| current.is_ascii_digit())
                {
                    self.advance_char();
                }
            }
        }

        // Scientific notation: 1e5, 1.5e-3.
        if matches!(self.peek_char(), Some('e' | 'E')) {
            is_float = true;
            self.advance_char();

            if matches!(self.peek_char(), Some('+' | '-')) {
                self.advance_char();
            }

            let exponent_start = self.offset;

            while self
                .peek_char()
                .is_some_and(|current| current.is_ascii_digit())
            {
                self.advance_char();
            }

            if self.offset == exponent_start {
                is_invalid = true;

                self.push_current_diagnostic(
                    "PAWN_LEX_INVALID_EXPONENT",
                    "Экспоненциальная часть числа должна содержать цифры",
                    start_position,
                );
            }
        }

        let kind = if is_invalid {
            TokenKind::Invalid
        } else if is_float {
            TokenKind::FloatLiteral
        } else {
            TokenKind::IntegerLiteral
        };

        self.make_token(start_offset, start_position, kind)
    }

    // ========================================================================
    // OPERATORS
    // ========================================================================

    fn scan_operator(&mut self) -> Option<Token> {
        let start_offset = self.offset;
        let start_position = self.position;

        // Важно: список отсортирован от длинных операторов к коротким.
        // Это обеспечивает maximal munch / longest-match.
        const OPERATORS: &[(&str, OperatorKind)] = &[
            (">>>=", OperatorKind::ShiftRightUnsignedAssign),
            ("<<=", OperatorKind::ShiftLeftAssign),
            (">>=", OperatorKind::ShiftRightAssign),
            (">>>", OperatorKind::ShiftRightUnsigned),
            ("++", OperatorKind::Increment),
            ("--", OperatorKind::Decrement),
            ("+=", OperatorKind::AddAssign),
            ("-=", OperatorKind::SubtractAssign),
            ("*=", OperatorKind::MultiplyAssign),
            ("/=", OperatorKind::DivideAssign),
            ("%=", OperatorKind::ModuloAssign),
            ("==", OperatorKind::Equal),
            ("!=", OperatorKind::NotEqual),
            ("<=", OperatorKind::LessEqual),
            (">=", OperatorKind::GreaterEqual),
            ("&&", OperatorKind::LogicalAnd),
            ("||", OperatorKind::LogicalOr),
            ("&=", OperatorKind::BitwiseAndAssign),
            ("|=", OperatorKind::BitwiseOrAssign),
            ("^=", OperatorKind::BitwiseXorAssign),
            ("<<", OperatorKind::ShiftLeft),
            (">>", OperatorKind::ShiftRight),
            ("->", OperatorKind::Arrow),
            ("+", OperatorKind::Plus),
            ("-", OperatorKind::Minus),
            ("*", OperatorKind::Multiply),
            ("/", OperatorKind::Divide),
            ("%", OperatorKind::Modulo),
            ("=", OperatorKind::Assign),
            ("<", OperatorKind::Less),
            (">", OperatorKind::Greater),
            ("!", OperatorKind::LogicalNot),
            ("&", OperatorKind::BitwiseAnd),
            ("|", OperatorKind::BitwiseOr),
            ("^", OperatorKind::BitwiseXor),
            ("~", OperatorKind::BitwiseNot),
            ("?", OperatorKind::Question),
        ];

        let mut matched = None;

        for &(spelling, kind) in OPERATORS {
            if self.remaining().starts_with(spelling) {
                matched = Some((spelling, kind));
                break;
            }
        }

        let (spelling, kind) = matched?;

        for _ in spelling.chars() {
            self.advance_char();
        }

        Some(self.make_token(start_offset, start_position, TokenKind::Operator(kind)))
    }

    // ========================================================================
    // PUNCTUATION
    // ========================================================================

    fn scan_punctuation(&mut self) -> Option<Token> {
        let start_offset = self.offset;
        let start_position = self.position;

        // Variadic arguments: ...
        if self.remaining().starts_with("...") {
            self.advance_char();
            self.advance_char();
            self.advance_char();

            return Some(self.make_token(
                start_offset,
                start_position,
                TokenKind::Punctuation(PunctuationKind::Ellipsis),
            ));
        }

        let current = self.peek_char()?;

        let punctuation = match current {
            '(' => PunctuationKind::LeftParenthesis,
            ')' => PunctuationKind::RightParenthesis,

            '{' => PunctuationKind::LeftBrace,
            '}' => PunctuationKind::RightBrace,

            '[' => PunctuationKind::LeftBracket,
            ']' => PunctuationKind::RightBracket,

            ';' => PunctuationKind::Semicolon,
            ':' => PunctuationKind::Colon,
            ',' => PunctuationKind::Comma,

            '.' => PunctuationKind::Dot,

            '#' => PunctuationKind::Hash,
            '@' => PunctuationKind::At,
            '$' => PunctuationKind::Dollar,

            '\\' => PunctuationKind::Backslash,

            _ => return None,
        };

        self.advance_char();

        Some(self.make_token(
            start_offset,
            start_position,
            TokenKind::Punctuation(punctuation),
        ))
    }

    // ========================================================================
    // INVALID CHARACTER
    // ========================================================================

    fn scan_invalid_character(&mut self) -> Token {
        let start_offset = self.offset;
        let start_position = self.position;

        let invalid = self.advance_char().unwrap_or('\0');

        self.push_current_diagnostic(
            "PAWN_LEX_INVALID_CHARACTER",
            format!("Недопустимый символ в Pawn-коде: {invalid:?}"),
            start_position,
        );

        self.make_token(start_offset, start_position, TokenKind::Invalid)
    }
}

// ============================================================================
// PUBLIC API
// ============================================================================

/// Удобная функция для запуска Pawn Lexer.
///
/// Пример:
///
/// ```ignore
/// let result = pawn::lexer::lex(
///     "new Float:health = 100.0;",
///     "file:///gamemodes/main.pwn",
/// );
///
/// for token in result.tokens {
///     println!("{:?}: {}", token.kind, token.as_str());
/// }
/// ```
pub fn lex(source: &str, uri: impl Into<String>) -> LexResult {
    Lexer::new(source, uri).lex()
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::{
        lex, Lexer, OperatorKind, PawnKeyword, PreprocessorDirective, PunctuationKind, TokenKind,
    };

    use crate::diagnostics::SourcePosition;

    const TEST_URI: &str = "file:///project/main.pwn";

    fn tokenize(source: &str) -> super::LexResult {
        lex(source, TEST_URI)
    }

    fn find_token<'a>(result: &'a super::LexResult, kind: TokenKind) -> &'a super::Token {
        result
            .tokens
            .iter()
            .find(|token| token.kind == kind)
            .expect("Expected token was not found")
    }

    // ========================================================================
    // BASIC TOKENIZATION
    // ========================================================================

    #[test]
    fn lexes_empty_source() {
        let result = tokenize("");

        assert_eq!(result.tokens.len(), 1);
        assert_eq!(result.tokens[0].kind, TokenKind::EndOfFile);
        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn emits_eof_after_non_empty_source() {
        let result = tokenize("new health = 100;");

        assert_eq!(result.tokens.last().unwrap().kind, TokenKind::EndOfFile);

        assert!(!result.tokens.is_empty());
    }

    #[test]
    fn lexes_basic_pawn_declaration() {
        let result = tokenize("new health = 100;");

        assert!(result
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::Keyword(PawnKeyword::New)));

        assert!(result
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::Identifier && token.as_str() == "health"));

        assert!(result
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::IntegerLiteral && token.as_str() == "100"));

        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_samp_callback() {
        let result = tokenize("public OnGameModeInit() { return 1; }");

        assert!(result
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::Keyword(PawnKeyword::Public)));

        assert!(result.tokens.iter().any(|token| {
            token.kind == TokenKind::Identifier && token.as_str() == "OnGameModeInit"
        }));

        assert!(result
            .tokens
            .iter()
            .any(|token| token.kind == TokenKind::Keyword(PawnKeyword::Return)));

        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_pawn_tags() {
        let result = tokenize("new Float:health = 100.0; new bool:is_alive = true;");

        assert_eq!(
            result
                .tokens
                .iter()
                .filter(|token| token.kind == TokenKind::TagName)
                .count(),
            2
        );

        assert!(result.tokens.iter().any(|token| token.as_str() == "Float"));

        assert!(result.tokens.iter().any(|token| token.as_str() == "bool"));
    }

    #[test]
    fn lexes_keywords_without_case_folding() {
        let result = tokenize("new New public Public");

        assert_eq!(result.tokens[0].kind, TokenKind::Keyword(PawnKeyword::New));

        assert_eq!(result.tokens[1].kind, TokenKind::Identifier);

        assert_eq!(
            result.tokens[2].kind,
            TokenKind::Keyword(PawnKeyword::Public)
        );

        assert_eq!(result.tokens[3].kind, TokenKind::Identifier);
    }

    // ========================================================================
    // PREPROCESSOR
    // ========================================================================

    #[test]
    fn lexes_include_directive() {
        let result = tokenize("#include <a_samp>");

        assert_eq!(
            result.tokens[0].kind,
            TokenKind::Directive(PreprocessorDirective::Include)
        );

        assert_eq!(result.tokens[0].as_str(), "#include");

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Identifier && token.as_str() == "a_samp" }));
    }

    #[test]
    fn lexes_define_directive() {
        let result = tokenize("#define MAX_PLAYERS 100");

        assert_eq!(
            result.tokens[0].kind,
            TokenKind::Directive(PreprocessorDirective::Define)
        );

        assert!(result.tokens.iter().any(|token| {
            token.kind == TokenKind::Identifier && token.as_str() == "MAX_PLAYERS"
        }));
    }

    #[test]
    fn lexes_conditional_preprocessor_directives() {
        let result =
            tokenize("#if defined FILTERSCRIPT\n#define TEST 1\n#else\n#define TEST 0\n#endif");

        let directives: Vec<PreprocessorDirective> = result
            .tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Directive(directive) => Some(directive),
                _ => None,
            })
            .collect();

        assert_eq!(
            directives,
            vec![
                PreprocessorDirective::If,
                PreprocessorDirective::Define,
                PreprocessorDirective::Else,
                PreprocessorDirective::Define,
                PreprocessorDirective::EndIf,
            ]
        );
    }

    #[test]
    fn hash_inside_code_is_not_a_directive() {
        let result = tokenize("new value = 1 # 2;");

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Punctuation(PunctuationKind::Hash) }));

        assert!(!result
            .tokens
            .iter()
            .any(|token| { matches!(token.kind, TokenKind::Directive(_)) }));
    }

    #[test]
    fn lexes_unknown_preprocessor_directive_without_losing_it() {
        let result = tokenize("#custom_directive 123");

        assert_eq!(
            result.tokens[0].kind,
            TokenKind::Directive(PreprocessorDirective::Unknown)
        );

        assert_eq!(result.tokens[0].as_str(), "#custom_directive");
    }

    // ========================================================================
    // COMMENTS
    // ========================================================================

    #[test]
    fn lexes_line_comment() {
        let result = tokenize("// comment\nnew health;");

        assert_eq!(result.tokens[0].kind, TokenKind::LineComment);
        assert_eq!(result.tokens[0].as_str(), "// comment");

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Keyword(PawnKeyword::New) }));
    }

    #[test]
    fn lexes_documentation_comment() {
        let result = tokenize("/// Documentation\n/** Block docs */");

        assert_eq!(result.tokens[0].kind, TokenKind::DocComment);
        assert_eq!(result.tokens[1].kind, TokenKind::DocComment);
    }

    #[test]
    fn lexes_multiline_comment() {
        let result = tokenize("/* first line\n second line */\nnew value;");

        assert_eq!(result.tokens[0].kind, TokenKind::BlockComment);

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Keyword(PawnKeyword::New) }));

        assert!(!result.has_errors());
    }

    #[test]
    fn reports_unterminated_block_comment() {
        let result = tokenize("new value; /* never closed");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_UNTERMINATED_COMMENT" }));
    }

    #[test]
    fn comment_text_does_not_create_fake_tokens() {
        let result = tokenize("// public OnGameModeInit()\nnew health;");

        assert!(!result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Keyword(PawnKeyword::Public) }));

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Keyword(PawnKeyword::New) }));
    }

    // ========================================================================
    // STRINGS AND CHARACTERS
    // ========================================================================

    #[test]
    fn lexes_string_literal() {
        let result = tokenize(r#"new name[] = "Los Santos";"#);

        assert!(result.tokens.iter().any(|token| {
            token.kind == TokenKind::StringLiteral && token.as_str() == "\"Los Santos\""
        }));

        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_escaped_string_literal() {
        let result = tokenize(r#"new message[] = "Hello \"world\"!\n";"#);

        assert!(result.tokens.iter().any(|token| {
            token.kind == TokenKind::StringLiteral && token.as_str() == r#""Hello \"world\"!\n""#
        }));

        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_character_literal() {
        let result = tokenize(r"new letter = 'A';");

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::CharacterLiteral && token.as_str() == "'A'" }));

        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_escaped_character_literal() {
        let result = tokenize(r"new newline = '\n';");

        assert!(result.tokens.iter().any(|token| {
            token.kind == TokenKind::CharacterLiteral && token.as_str() == r"'\n'"
        }));

        assert!(!result.has_errors());
    }

    #[test]
    fn reports_unterminated_string() {
        let result = tokenize("new name[] = \"unfinished");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_UNTERMINATED_STRING" }));
    }

    #[test]
    fn reports_unterminated_character() {
        let result = tokenize("new letter = 'A");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_UNTERMINATED_CHARACTER" }));
    }

    #[test]
    fn escaped_newline_does_not_end_string() {
        let result = tokenize("\"first line\\\nsecond line\"");

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::StringLiteral }));

        assert!(!result.has_errors());
    }

    // ========================================================================
    // NUMBERS
    // ========================================================================

    #[test]
    fn lexes_integer_literals() {
        let result = tokenize("0 1 42 100000");

        let numbers: Vec<&str> = result
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::IntegerLiteral)
            .map(|token| token.as_str())
            .collect();

        assert_eq!(numbers, vec!["0", "1", "42", "100000"]);
    }

    #[test]
    fn lexes_hexadecimal_literals() {
        let result = tokenize("0xFF 0X2A");

        let numbers: Vec<&str> = result
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::IntegerLiteral)
            .map(|token| token.as_str())
            .collect();

        assert_eq!(numbers, vec!["0xFF", "0X2A"]);
        assert!(!result.has_errors());
    }

    #[test]
    fn lexes_float_literals() {
        let result = tokenize("1.0 0.5 .25 10e3 1.5e-2");

        let numbers: Vec<&str> = result
            .tokens
            .iter()
            .filter(|token| token.kind == TokenKind::FloatLiteral)
            .map(|token| token.as_str())
            .collect();

        assert_eq!(numbers, vec!["1.0", "0.5", ".25", "10e3", "1.5e-2"]);
        assert!(!result.has_errors());
    }

    #[test]
    fn reports_hex_literal_without_digits() {
        let result = tokenize("0x");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_INVALID_HEX_LITERAL" }));
    }

    #[test]
    fn reports_invalid_exponent() {
        let result = tokenize("1.5e+");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_INVALID_EXPONENT" }));
    }

    // ========================================================================
    // OPERATORS
    // ========================================================================

    #[test]
    fn lexes_arithmetic_operators() {
        let result = tokenize("+ - * / % ++ --");

        let operators: Vec<OperatorKind> = result
            .tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Operator(operator) => Some(operator),
                _ => None,
            })
            .collect();

        assert_eq!(
            operators,
            vec![
                OperatorKind::Plus,
                OperatorKind::Minus,
                OperatorKind::Multiply,
                OperatorKind::Divide,
                OperatorKind::Modulo,
                OperatorKind::Increment,
                OperatorKind::Decrement,
            ]
        );
    }

    #[test]
    fn uses_longest_match_for_operators() {
        let result = tokenize(">>>= <<= >>= >>> ++ += == && || ->");

        let operators: Vec<OperatorKind> = result
            .tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Operator(operator) => Some(operator),
                _ => None,
            })
            .collect();

        assert_eq!(
            operators,
            vec![
                OperatorKind::ShiftRightUnsignedAssign,
                OperatorKind::ShiftLeftAssign,
                OperatorKind::ShiftRightAssign,
                OperatorKind::ShiftRightUnsigned,
                OperatorKind::Increment,
                OperatorKind::AddAssign,
                OperatorKind::Equal,
                OperatorKind::LogicalAnd,
                OperatorKind::LogicalOr,
                OperatorKind::Arrow,
            ]
        );
    }

    #[test]
    fn lexes_word_operators() {
        let result = tokenize("and or not");

        let operators: Vec<OperatorKind> = result
            .tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Operator(operator) => Some(operator),
                _ => None,
            })
            .collect();

        assert_eq!(
            operators,
            vec![
                OperatorKind::WordAnd,
                OperatorKind::WordOr,
                OperatorKind::WordNot,
            ]
        );
    }

    // ========================================================================
    // PUNCTUATION
    // ========================================================================

    #[test]
    fn lexes_punctuation() {
        let result = tokenize("() {} [] ; : , . ...");

        let punctuation: Vec<PunctuationKind> = result
            .tokens
            .iter()
            .filter_map(|token| match token.kind {
                TokenKind::Punctuation(punctuation) => Some(punctuation),
                _ => None,
            })
            .collect();

        assert_eq!(
            punctuation,
            vec![
                PunctuationKind::LeftParenthesis,
                PunctuationKind::RightParenthesis,
                PunctuationKind::LeftBrace,
                PunctuationKind::RightBrace,
                PunctuationKind::LeftBracket,
                PunctuationKind::RightBracket,
                PunctuationKind::Semicolon,
                PunctuationKind::Colon,
                PunctuationKind::Comma,
                PunctuationKind::Dot,
                PunctuationKind::Ellipsis,
            ]
        );
    }

    // ========================================================================
    // POSITIONS
    // ========================================================================

    #[test]
    fn tracks_positions_across_lines() {
        let result = tokenize("new health;\npublic OnGameModeInit() {}");

        let public = result
            .tokens
            .iter()
            .find(|token| token.as_str() == "public")
            .unwrap();

        assert_eq!(public.range.start, SourcePosition::new(1, 0));
    }

    #[test]
    fn tracks_crlf_as_single_newline() {
        let result = tokenize("new health;\r\npublic OnGameModeInit() {}");

        let public = result
            .tokens
            .iter()
            .find(|token| token.as_str() == "public")
            .unwrap();

        assert_eq!(public.range.start, SourcePosition::new(1, 0));
    }

    #[test]
    fn tracks_utf16_positions() {
        // Emoji занимает два UTF-16 code units.
        let result = tokenize("\"😀\"");

        let string = find_token(&result, TokenKind::StringLiteral);

        assert_eq!(string.range.start, SourcePosition::new(0, 0));

        assert_eq!(string.range.end, SourcePosition::new(0, 4));

        // Но в UTF-8 этот литерал занимает больше байтов.
        assert!(string.byte_range.end - string.byte_range.start > 4);
    }

    #[test]
    fn tracks_utf8_byte_ranges() {
        let source = "\"Привет\";";
        let result = tokenize(source);

        let string = find_token(&result, TokenKind::StringLiteral);

        assert_eq!(&source[string.byte_range.clone()], "\"Привет\"");
    }

    #[test]
    fn attaches_uri_to_diagnostics() {
        let result = tokenize("\"unfinished");

        let diagnostic = result.diagnostics.first().unwrap();

        let location = diagnostic.location.as_ref().unwrap();

        assert_eq!(location.uri, TEST_URI);
    }

    // ========================================================================
    // INVALID INPUT
    // ========================================================================

    #[test]
    fn invalid_character_produces_diagnostic() {
        let result = tokenize("new value = `;");

        assert!(result.has_errors());

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_INVALID_CHARACTER" }));

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::Invalid }));
    }

    #[test]
    fn handles_unicode_inside_comments() {
        let result = tokenize("// Привет 😀\nnew health;");

        assert!(!result.has_errors());

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::LineComment }));

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.as_str() == "health" }));
    }

    #[test]
    fn handles_unicode_inside_strings() {
        let result = tokenize("\"Привет, мир 😀\"");

        assert!(!result.has_errors());

        assert!(result
            .tokens
            .iter()
            .any(|token| { token.kind == TokenKind::StringLiteral }));
    }

    #[test]
    fn lexer_does_not_panic_on_malformed_input() {
        let source = concat!(
            "new value = 0x;\n",
            "new name[] = \"unfinished\n",
            "/* comment\n",
            "#include <a_samp>\n",
            "@@@ ` ``\n",
        );

        let result = tokenize(source);

        assert_eq!(result.tokens.last().unwrap().kind, TokenKind::EndOfFile);

        assert!(!result.diagnostics.is_empty());
    }

    // ========================================================================
    // API
    // ========================================================================

    #[test]
    fn lexer_constructor_works_without_uri() {
        let result = Lexer::new("new health;", "").lex();

        assert!(!result.tokens.is_empty());
        assert_eq!(result.tokens.last().unwrap().kind, TokenKind::EndOfFile);
    }

    #[test]
    fn token_helpers_work() {
        let result = tokenize("new value = 1;");

        let new_token = result
            .tokens
            .iter()
            .find(|token| token.kind == TokenKind::Keyword(PawnKeyword::New))
            .unwrap();

        assert!(!new_token.is_eof());
        assert!(!new_token.is_comment());
        assert!(!new_token.is_literal());

        let number = result
            .tokens
            .iter()
            .find(|token| token.kind == TokenKind::IntegerLiteral)
            .unwrap();

        assert!(number.is_literal());
    }

    #[test]
    fn lex_result_reports_token_count_without_eof() {
        let result = tokenize("new value = 1;");

        assert_eq!(result.token_count(), 5);
    }
}
