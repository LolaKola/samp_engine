//! Pawn Parser.
//!
//! Преобразует последовательность Lexer-токенов в AST.
//!
//! Поддерживаемые конструкции:
//! - function declarations;
//! - native / forward;
//! - global и local variables;
//! - enum declarations;
//! - parameters, tags, references и arrays;
//! - blocks;
//! - if / else;
//! - while / do-while / for;
//! - switch / case / default;
//! - return / break / continue / goto;
//! - expressions;
//! - operator precedence;
//! - function calls;
//! - array indexing;
//! - member access;
//! - assignments;
//! - ternary expressions.
//!
//! Препроцессорные директивы Lexer сохраняет как токены.
//! Parser пропускает директиву и её аргументы до конца строки.
//! Их семантическая обработка будет отдельной частью Preprocessor.

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, SourceLocation,
    SourcePosition, SourceRange,
};

use super::ast::{
    AssignmentOperator, BinaryOperator, BlockStatement, Declaration, EnumDeclaration, EnumEntry,
    Expression, ExpressionKind, ForInitializer, FunctionDeclaration, FunctionModifier,
    FunctionPrototype, FunctionPrototypeDeclaration, LiteralKind, Parameter, PostfixOperator,
    Program, PrototypeKind, Statement, StatementKind, SwitchCase, UnaryOperator,
    VariableDeclaration, VariableDeclarator,
};

use super::lexer::{lex, OperatorKind, PawnKeyword, PunctuationKind, Token, TokenKind};

// ============================================================================
// PARSE RESULT
// ============================================================================

/// Результат синтаксического анализа Pawn-документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseResult {
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

impl ParseResult {
    /// Проверяет, содержит ли Parser ошибки.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    /// Возвращает количество верхнеуровневых деклараций.
    pub fn declaration_count(&self) -> usize {
        self.program.declarations.len()
    }
}

// ============================================================================
// PARSER
// ============================================================================

/// Рекурсивный Pawn Parser.
///
/// Parser хранит собственную копию последовательности токенов.
/// Это упрощает публичный API и позволяет безопасно добавлять EOF,
/// если вызывающая сторона передала неполный список токенов.
pub struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
    last_end: SourcePosition,
    uri: String,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    /// Создаёт Parser из токенов Lexer.
    ///
    /// Комментарии отбрасываются только во внутренней копии токенов Parser.
    /// Исходный LexResult и токены Lexer остаются нетронутыми.
    ///
    /// Это позволяет размещать комментарии в любом месте между
    /// синтаксическими элементами без изменения грамматики:
    ///
    /// public /* comment */ OnGameModeInit()
    /// new /* comment */ Float:health;
    /// GivePlayerMoney(/* comment */ playerid, 100);
    pub fn new(tokens: &[Token], uri: impl Into<String>) -> Self {
        let uri = uri.into();

        let uri = if uri.trim().is_empty() {
            "untitled://pawn".to_string()
        } else {
            uri
        };

        // Parser не использует комментарии при построении AST.
        //
        // Lexer продолжает сохранять:
        // - LineComment;
        // - BlockComment;
        // - DocComment.
        //
        // Удаляем их только из собственной копии токенов.
        let mut tokens: Vec<Token> = tokens
            .iter()
            .filter(|token| !token.kind.is_comment())
            .cloned()
            .collect();

        // Parser должен всегда иметь EOF.
        let has_eof = tokens
            .last()
            .is_some_and(|token| token.kind == TokenKind::EndOfFile);

        if !has_eof {
            let position = tokens
                .last()
                .map(|token| token.range.end)
                .unwrap_or_else(SourcePosition::zero);

            let byte_offset = tokens.last().map(|token| token.byte_range.end).unwrap_or(0);

            tokens.push(Token {
                kind: TokenKind::EndOfFile,
                lexeme: String::new(),
                range: SourceRange::empty(position),
                byte_range: byte_offset..byte_offset,
            });
        }

        let last_end = tokens
            .last()
            .map(|token| token.range.start)
            .unwrap_or_else(SourcePosition::zero);

        Self {
            tokens,
            cursor: 0,
            last_end,
            uri,
            diagnostics: Vec::new(),
        }
    }

    /// Запускает синтаксический анализ.
    pub fn parse(mut self) -> ParseResult {
        let start = SourcePosition::zero();
        let mut declarations = Vec::new();

        while !self.at_eof() {
            self.skip_comments();

            if self.at_eof() {
                break;
            }

            // Директивы принадлежат Preprocessor.
            // На этапе Parser пропускаем директиву вместе с аргументами.
            if matches!(self.current().kind, TokenKind::Directive(_)) {
                self.skip_preprocessor_directive();
                continue;
            }

            let previous_cursor = self.cursor;

            if let Some(declaration) = self.parse_declaration() {
                declarations.push(declaration);
            } else {
                self.synchronize_declaration();
            }

            // Защита от бесконечного цикла при неизвестной конструкции.
            if self.cursor == previous_cursor && !self.at_eof() {
                self.advance();
            }
        }

        let program = Program::new(declarations, self.range_from(start));

        ParseResult {
            program,
            diagnostics: self.diagnostics,
        }
    }

    // ========================================================================
    // TOKEN CURSOR
    // ========================================================================

    fn current(&self) -> &Token {
        &self.tokens[self.cursor.min(self.tokens.len() - 1)]
    }

    fn peek(&self, distance: usize) -> &Token {
        let index = self
            .cursor
            .saturating_add(distance)
            .min(self.tokens.len() - 1);

        &self.tokens[index]
    }

    fn advance(&mut self) -> Token {
        let token = self.current().clone();

        if token.kind != TokenKind::EndOfFile {
            self.cursor += 1;
            self.last_end = token.range.end;
        }

        token
    }

    fn at_eof(&self) -> bool {
        self.current().kind == TokenKind::EndOfFile
    }

    fn check_keyword(&self, keyword: PawnKeyword) -> bool {
        self.current().kind == TokenKind::Keyword(keyword)
    }

    fn check_punctuation(&self, punctuation: PunctuationKind) -> bool {
        self.current().kind == TokenKind::Punctuation(punctuation)
    }

    fn check_operator(&self, operator: OperatorKind) -> bool {
        self.current().kind == TokenKind::Operator(operator)
    }

    fn match_keyword(&mut self, keyword: PawnKeyword) -> bool {
        if self.check_keyword(keyword) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn match_punctuation(&mut self, punctuation: PunctuationKind) -> bool {
        if self.check_punctuation(punctuation) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn match_operator(&mut self, operator: OperatorKind) -> bool {
        if self.check_operator(operator) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn skip_comments(&mut self) {
        while self.current().kind.is_comment() {
            self.advance();
        }
    }

    fn range_from(&self, start: SourcePosition) -> SourceRange {
        let end = if self.last_end < start {
            start
        } else {
            self.last_end
        };

        SourceRange { start, end }
    }

    fn current_range(&self) -> SourceRange {
        self.current().range
    }

    // ========================================================================
    // DIAGNOSTICS
    // ========================================================================

    fn report(&mut self, code: &'static str, message: impl Into<String>, range: SourceRange) {
        let code = DiagnosticCode::new(code)
            .expect("Parser diagnostic codes must be valid static identifiers");

        let diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            code,
            message,
        );

        let diagnostic = match SourceLocation::new(self.uri.clone(), range) {
            Ok(location) => diagnostic.with_location(location),
            Err(_) => diagnostic,
        };

        self.diagnostics.push(diagnostic);
    }

    fn report_current(&mut self, code: &'static str, message: impl Into<String>) {
        self.report(code, message, self.current_range());
    }

    fn report_unexpected(&mut self, expected: &str) {
        let found = if self.at_eof() {
            "конец файла".to_string()
        } else {
            format!("`{}`", self.current().lexeme)
        };

        self.report_current(
            "PAWN_PARSE_UNEXPECTED_TOKEN",
            format!("Ожидалось {expected}, получено {found}"),
        );
    }

    // ========================================================================
    // PREPROCESSOR
    // ========================================================================

    fn skip_preprocessor_directive(&mut self) {
        let directive_line = self.current().range.start.line;

        self.advance();

        while !self.at_eof() && self.current().range.start.line == directive_line {
            self.advance();
        }
    }

    // ========================================================================
    // IDENTIFIERS / TAGS
    // ========================================================================

    fn is_identifier_token(token: &Token) -> bool {
        matches!(token.kind, TokenKind::Identifier | TokenKind::TagName)
    }

    fn check_identifier(&self) -> bool {
        Self::is_identifier_token(self.current())
    }

    fn expect_identifier(&mut self) -> String {
        if Self::is_identifier_token(self.current()) {
            return self.advance().lexeme;
        }

        self.report_unexpected("идентификатор");

        "<missing>".to_string()
    }

    fn has_tag_prefix_at(&self, cursor: usize) -> bool {
        let Some(token) = self.tokens.get(cursor) else {
            return false;
        };

        let Some(next) = self.tokens.get(cursor.saturating_add(1)) else {
            return false;
        };

        Self::is_identifier_token(token)
            && next.kind == TokenKind::Punctuation(PunctuationKind::Colon)
    }

    fn has_tag_prefix(&self) -> bool {
        self.has_tag_prefix_at(self.cursor)
    }

    /// Разбирает `Float:` или пользовательский `MyTag:`.
    fn parse_optional_tag(&mut self) -> Option<String> {
        if !self.has_tag_prefix() {
            return None;
        }

        let tag = self.advance().lexeme;
        self.advance(); // :

        Some(tag)
    }

    // ========================================================================
    // DECLARATIONS
    // ========================================================================

    fn parse_declaration(&mut self) -> Option<Declaration> {
        self.skip_comments();

        if self.at_eof() {
            return None;
        }

        let start = self.current().range.start;

        let modifiers = self.parse_function_modifiers();

        if self.match_keyword(PawnKeyword::Enum) {
            return Some(Declaration::Enum(self.parse_enum(start)));
        }

        if self.check_keyword(PawnKeyword::New) || self.check_keyword(PawnKeyword::Const) {
            return Some(Declaration::Variable(
                self.parse_variable_declaration(modifiers),
            ));
        }

        if self.looks_like_function_declaration() {
            return Some(self.parse_function_declaration(start, modifiers));
        }

        if self.match_punctuation(PunctuationKind::Semicolon) {
            return None;
        }

        if !modifiers.is_empty() {
            self.report_current(
                "PAWN_PARSE_EXPECTED_DECLARATION",
                "После модификатора ожидалась декларация функции или переменной",
            );

            return None;
        }

        self.report_current(
            "PAWN_PARSE_UNEXPECTED_DECLARATION",
            format!(
                "Неизвестная конструкция верхнего уровня: `{}`",
                self.current().lexeme
            ),
        );

        None
    }

    fn parse_function_modifiers(&mut self) -> Vec<FunctionModifier> {
        let mut modifiers = Vec::new();

        loop {
            let modifier = match self.current().kind {
                TokenKind::Keyword(PawnKeyword::Public) => FunctionModifier::Public,
                TokenKind::Keyword(PawnKeyword::Static) => FunctionModifier::Static,
                TokenKind::Keyword(PawnKeyword::Stock) => FunctionModifier::Stock,
                TokenKind::Keyword(PawnKeyword::Native) => FunctionModifier::Native,
                TokenKind::Keyword(PawnKeyword::Forward) => FunctionModifier::Forward,
                _ => break,
            };

            self.advance();

            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
        }

        modifiers
    }

    fn looks_like_function_declaration(&self) -> bool {
        let name_index = if self.has_tag_prefix() {
            self.cursor.saturating_add(2)
        } else {
            self.cursor
        };

        let Some(name) = self.tokens.get(name_index) else {
            return false;
        };

        let Some(open_parenthesis) = self.tokens.get(name_index.saturating_add(1)) else {
            return false;
        };

        Self::is_identifier_token(name)
            && open_parenthesis.kind == TokenKind::Punctuation(PunctuationKind::LeftParenthesis)
    }

    fn parse_function_declaration(
        &mut self,
        start: SourcePosition,
        modifiers: Vec<FunctionModifier>,
    ) -> Declaration {
        let return_tag = self.parse_optional_tag();
        let name = self.expect_identifier();

        let parameters = self.parse_parameters();

        let prototype_range = self.range_from(start);

        let prototype = FunctionPrototype {
            modifiers: modifiers.clone(),
            return_tag,
            name,
            parameters,
            range: prototype_range,
        };

        let is_native = modifiers.contains(&FunctionModifier::Native);
        let is_forward = modifiers.contains(&FunctionModifier::Forward);

        if is_native || is_forward || self.check_punctuation(PunctuationKind::Semicolon) {
            if self.check_punctuation(PunctuationKind::Semicolon) {
                self.advance();
            } else {
                self.report_unexpected("`;` после декларации функции");
            }

            let kind = if is_native {
                PrototypeKind::Native
            } else {
                PrototypeKind::Forward
            };

            return Declaration::Prototype(FunctionPrototypeDeclaration {
                kind,
                prototype,
                range: self.range_from(start),
            });
        }

        if !self.check_punctuation(PunctuationKind::LeftBrace) {
            self.report_unexpected("тело функции `{ ... }` или `;`");

            return Declaration::Prototype(FunctionPrototypeDeclaration {
                kind: PrototypeKind::Forward,
                prototype,
                range: self.range_from(start),
            });
        }

        let body = self.parse_block();

        Declaration::Function(FunctionDeclaration {
            prototype,
            body,
            range: self.range_from(start),
        })
    }

    // ========================================================================
    // FUNCTION PARAMETERS
    // ========================================================================

    fn parse_parameters(&mut self) -> Vec<Parameter> {
        let mut parameters = Vec::new();

        if !self.match_punctuation(PunctuationKind::LeftParenthesis) {
            self.report_unexpected("`(`");
            return parameters;
        }

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightParenthesis) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightParenthesis) {
                break;
            }

            let previous_cursor = self.cursor;

            if let Some(parameter) = self.parse_parameter() {
                parameters.push(parameter);
            }

            if self.match_punctuation(PunctuationKind::Comma) {
                continue;
            }

            if self.check_punctuation(PunctuationKind::RightParenthesis) {
                break;
            }

            if self.cursor == previous_cursor {
                self.advance();
            } else {
                self.report_unexpected("`,` или `)` в списке параметров");
                break;
            }
        }

        self.expect_punctuation(PunctuationKind::RightParenthesis, "`)` после параметров");

        parameters
    }

    fn parse_parameter(&mut self) -> Option<Parameter> {
        self.skip_comments();

        if self.at_eof() || self.check_punctuation(PunctuationKind::RightParenthesis) {
            return None;
        }

        let start = self.current().range.start;

        // Pawn может объявлять variadic-параметры.
        let is_variadic = self.match_punctuation(PunctuationKind::Ellipsis);

        if is_variadic {
            return Some(Parameter {
                name: "...".to_string(),
                tag: None,
                is_const: false,
                is_reference: false,
                is_variadic: true,
                dimensions: Vec::new(),
                default_value: None,
                range: self.range_from(start),
            });
        }

        let is_const = self.match_keyword(PawnKeyword::Const);

        let is_reference = self.match_operator(OperatorKind::BitwiseAnd);

        // `new` в списке параметров встречается в некоторых объявлениях.
        self.match_keyword(PawnKeyword::New);

        let tag = self.parse_optional_tag();
        let name = self.expect_identifier();

        let dimensions = self.parse_array_dimensions();

        let default_value = if self.match_operator(OperatorKind::Assign) {
            self.parse_expression(0)
        } else {
            None
        };

        Some(Parameter {
            name,
            tag,
            is_const,
            is_reference,
            is_variadic: false,
            dimensions,
            default_value,
            range: self.range_from(start),
        })
    }

    // ========================================================================
    // VARIABLES
    // ========================================================================

    fn parse_variable_declaration(
        &mut self,
        modifiers: Vec<FunctionModifier>,
    ) -> VariableDeclaration {
        let start = self.current().range.start;

        let mut is_const = false;
        let mut has_new = false;

        loop {
            if self.match_keyword(PawnKeyword::Const) {
                is_const = true;
                continue;
            }

            if self.match_keyword(PawnKeyword::New) {
                has_new = true;
                continue;
            }

            break;
        }

        if !has_new && !is_const {
            self.report_unexpected("`new` или `const`");
        }

        let tag = self.parse_optional_tag();
        let mut declarators = Vec::new();

        loop {
            self.skip_comments();

            if self.at_eof() || self.check_punctuation(PunctuationKind::Semicolon) {
                break;
            }

            let declarator_start = self.current().range.start;

            let name = self.expect_identifier();
            let dimensions = self.parse_array_dimensions();

            let initializer = if self.match_operator(OperatorKind::Assign) {
                self.parse_initializer()
            } else {
                None
            };

            declarators.push(VariableDeclarator {
                name,
                dimensions,
                initializer,
                range: self.range_from(declarator_start),
            });

            if !self.match_punctuation(PunctuationKind::Comma) {
                break;
            }
        }

        self.expect_punctuation(
            PunctuationKind::Semicolon,
            "`;` после объявления переменной",
        );

        VariableDeclaration {
            is_const,
            modifiers,
            tag,
            declarators,
            range: self.range_from(start),
        }
    }

    fn parse_array_dimensions(&mut self) -> Vec<Option<Expression>> {
        let mut dimensions = Vec::new();

        while self.match_punctuation(PunctuationKind::LeftBracket) {
            self.skip_comments();

            let dimension = if self.check_punctuation(PunctuationKind::RightBracket) {
                None
            } else {
                self.parse_expression(0)
            };

            self.expect_punctuation(PunctuationKind::RightBracket, "`]` после размера массива");

            dimensions.push(dimension);
        }

        dimensions
    }

    fn parse_initializer(&mut self) -> Option<Expression> {
        if self.check_punctuation(PunctuationKind::LeftBrace) {
            return self.parse_array_initializer();
        }

        self.parse_expression(0)
    }

    fn parse_array_initializer(&mut self) -> Option<Expression> {
        let start = self.current().range.start;

        if !self.match_punctuation(PunctuationKind::LeftBrace) {
            return None;
        }

        let mut values = Vec::new();

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightBrace) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightBrace) {
                break;
            }

            if let Some(value) = self.parse_initializer() {
                values.push(value);
            }

            if !self.match_punctuation(PunctuationKind::Comma) {
                break;
            }
        }

        self.expect_punctuation(
            PunctuationKind::RightBrace,
            "`}` после инициализатора массива",
        );

        Some(Expression::new(
            ExpressionKind::ArrayInitializer(values),
            self.range_from(start),
        ))
    }

    // ========================================================================
    // ENUM
    // ========================================================================

    fn parse_enum(&mut self, start: SourcePosition) -> EnumDeclaration {
        let name = if self.check_identifier() && !self.check_punctuation(PunctuationKind::LeftBrace)
        {
            Some(self.advance().lexeme)
        } else {
            None
        };

        self.expect_punctuation(PunctuationKind::LeftBrace, "`{` после enum");

        let mut entries = Vec::new();

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightBrace) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightBrace) {
                break;
            }

            let entry_start = self.current().range.start;
            let entry_name = self.expect_identifier();

            let value = if self.match_operator(OperatorKind::Assign) {
                self.parse_expression(0)
            } else {
                None
            };

            entries.push(EnumEntry {
                name: entry_name,
                value,
                range: self.range_from(entry_start),
            });

            if !self.match_punctuation(PunctuationKind::Comma)
                && !self.check_punctuation(PunctuationKind::RightBrace)
            {
                self.report_unexpected("`,` или `}` в enum");
                break;
            }
        }

        self.expect_punctuation(PunctuationKind::RightBrace, "`}` после enum");

        self.match_punctuation(PunctuationKind::Semicolon);

        EnumDeclaration {
            name,
            entries,
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // BLOCKS
    // ========================================================================

    fn parse_block(&mut self) -> BlockStatement {
        let start = self.current().range.start;

        if !self.match_punctuation(PunctuationKind::LeftBrace) {
            self.report_unexpected("`{`");
            return BlockStatement {
                statements: Vec::new(),
                range: SourceRange::empty(start),
            };
        }

        let mut statements = Vec::new();

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightBrace) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightBrace) || self.at_eof() {
                break;
            }

            let previous_cursor = self.cursor;

            if let Some(statement) = self.parse_statement() {
                statements.push(statement);
            }

            if self.cursor == previous_cursor && !self.at_eof() {
                self.advance();
            }
        }

        self.expect_punctuation(PunctuationKind::RightBrace, "`}` для закрытия блока");

        BlockStatement {
            statements,
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // STATEMENTS
    // ========================================================================

    fn parse_statement(&mut self) -> Option<Statement> {
        self.skip_comments();

        if self.at_eof() {
            return None;
        }

        let start = self.current().range.start;

        if self.check_punctuation(PunctuationKind::LeftBrace) {
            let block = self.parse_block();
            let range = block.range;

            return Some(Statement {
                kind: StatementKind::Block(block),
                range,
            });
        }

        if self.match_punctuation(PunctuationKind::Semicolon) {
            return Some(Statement {
                kind: StatementKind::Empty,
                range: self.range_from(start),
            });
        }

        if self.check_keyword(PawnKeyword::New) || self.check_keyword(PawnKeyword::Const) {
            let variable = self.parse_variable_declaration(Vec::new());
            let range = variable.range;

            return Some(Statement {
                kind: StatementKind::Variable(variable),
                range,
            });
        }

        if self.check_keyword(PawnKeyword::If) {
            return Some(self.parse_if_statement());
        }

        if self.check_keyword(PawnKeyword::While) {
            return Some(self.parse_while_statement());
        }

        if self.check_keyword(PawnKeyword::Do) {
            return Some(self.parse_do_while_statement());
        }

        if self.check_keyword(PawnKeyword::For) {
            return Some(self.parse_for_statement());
        }

        if self.check_keyword(PawnKeyword::Switch) {
            return Some(self.parse_switch_statement());
        }

        if self.match_keyword(PawnKeyword::Return) {
            let value = if self.check_punctuation(PunctuationKind::Semicolon) {
                None
            } else {
                self.parse_expression(0)
            };

            self.expect_punctuation(PunctuationKind::Semicolon, "`;` после return");

            return Some(Statement {
                kind: StatementKind::Return(value),
                range: self.range_from(start),
            });
        }

        if self.match_keyword(PawnKeyword::Break) {
            self.expect_punctuation(PunctuationKind::Semicolon, "`;` после break");

            return Some(Statement {
                kind: StatementKind::Break,
                range: self.range_from(start),
            });
        }

        if self.match_keyword(PawnKeyword::Continue) {
            self.expect_punctuation(PunctuationKind::Semicolon, "`;` после continue");

            return Some(Statement {
                kind: StatementKind::Continue,
                range: self.range_from(start),
            });
        }

        if self.match_keyword(PawnKeyword::Goto) {
            let label = self.expect_identifier();

            self.expect_punctuation(PunctuationKind::Semicolon, "`;` после goto");

            return Some(Statement {
                kind: StatementKind::Goto(label),
                range: self.range_from(start),
            });
        }

        // Label: identifier:
        if self.check_identifier()
            && self.peek(1).kind == TokenKind::Punctuation(PunctuationKind::Colon)
        {
            let name = self.advance().lexeme;
            self.advance();

            let statement = if self.at_eof() || self.check_punctuation(PunctuationKind::RightBrace)
            {
                None
            } else {
                self.parse_statement().map(Box::new)
            };

            return Some(Statement {
                kind: StatementKind::Label { name, statement },
                range: self.range_from(start),
            });
        }

        let expression = self.parse_expression(0);

        let Some(expression) = expression else {
            self.synchronize_statement();
            return None;
        };

        self.expect_punctuation(PunctuationKind::Semicolon, "`;` после выражения");

        Some(Statement {
            kind: StatementKind::Expression(expression),
            range: self.range_from(start),
        })
    }

    // ========================================================================
    // IF / ELSE
    // ========================================================================

    fn parse_if_statement(&mut self) -> Statement {
        let start = self.current().range.start;
        self.advance(); // if

        let condition = self.parse_parenthesized_expression("условие if в скобках");

        let then_branch = self.parse_statement().map(Box::new).unwrap_or_else(|| {
            self.report_current(
                "PAWN_PARSE_EXPECTED_STATEMENT",
                "Ожидалось выражение после условия if",
            );

            Box::new(Statement {
                kind: StatementKind::Empty,
                range: SourceRange::empty(self.current().range.start),
            })
        });

        let else_branch = if self.match_keyword(PawnKeyword::Else) {
            self.parse_statement().map(Box::new)
        } else {
            None
        };

        Statement {
            kind: StatementKind::If {
                condition,
                then_branch,
                else_branch,
            },
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // WHILE
    // ========================================================================

    fn parse_while_statement(&mut self) -> Statement {
        let start = self.current().range.start;
        self.advance(); // while

        let condition = self.parse_parenthesized_expression("условие while в скобках");

        let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
            Box::new(Statement {
                kind: StatementKind::Empty,
                range: SourceRange::empty(self.current().range.start),
            })
        });

        Statement {
            kind: StatementKind::While { condition, body },
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // DO / WHILE
    // ========================================================================

    fn parse_do_while_statement(&mut self) -> Statement {
        let start = self.current().range.start;
        self.advance(); // do

        let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
            Box::new(Statement {
                kind: StatementKind::Empty,
                range: SourceRange::empty(self.current().range.start),
            })
        });

        if !self.match_keyword(PawnKeyword::While) {
            self.report_unexpected("while после тела do");
        }

        let condition = self.parse_parenthesized_expression("условие do-while в скобках");

        self.expect_punctuation(PunctuationKind::Semicolon, "`;` после do-while");

        Statement {
            kind: StatementKind::DoWhile { body, condition },
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // FOR
    // ========================================================================

    fn parse_for_statement(&mut self) -> Statement {
        let start = self.current().range.start;
        self.advance(); // for

        self.expect_punctuation(PunctuationKind::LeftParenthesis, "`(` после for");

        let initializer = if self.check_punctuation(PunctuationKind::Semicolon) {
            self.advance();
            None
        } else if self.check_keyword(PawnKeyword::New) || self.check_keyword(PawnKeyword::Const) {
            Some(ForInitializer::Variable(
                self.parse_variable_declaration(Vec::new()),
            ))
        } else {
            let expression = self.parse_expression(0);

            self.expect_punctuation(PunctuationKind::Semicolon, "`;` после инициализатора for");

            expression.map(ForInitializer::Expression)
        };

        let condition = if self.check_punctuation(PunctuationKind::Semicolon) {
            None
        } else {
            self.parse_expression(0)
        };

        self.expect_punctuation(PunctuationKind::Semicolon, "`;` после условия for");

        let increment = if self.check_punctuation(PunctuationKind::RightParenthesis) {
            None
        } else {
            self.parse_expression(0)
        };

        self.expect_punctuation(PunctuationKind::RightParenthesis, "`)` после заголовка for");

        let body = self.parse_statement().map(Box::new).unwrap_or_else(|| {
            Box::new(Statement {
                kind: StatementKind::Empty,
                range: SourceRange::empty(self.current().range.start),
            })
        });

        Statement {
            kind: StatementKind::For {
                initializer,
                condition,
                increment,
                body,
            },
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // SWITCH
    // ========================================================================

    fn parse_switch_statement(&mut self) -> Statement {
        let start = self.current().range.start;
        self.advance(); // switch

        let expression = self.parse_parenthesized_expression("выражение switch в скобках");

        self.expect_punctuation(PunctuationKind::LeftBrace, "`{` после switch");

        let mut cases = Vec::new();

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightBrace) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightBrace) || self.at_eof() {
                break;
            }

            let case_start = self.current().range.start;

            let value = if self.match_keyword(PawnKeyword::Case) {
                let value = self.parse_expression(0);

                self.expect_punctuation(PunctuationKind::Colon, "`:` после case");

                value
            } else if self.match_keyword(PawnKeyword::Default) {
                self.expect_punctuation(PunctuationKind::Colon, "`:` после default");

                None
            } else {
                self.report_current(
                    "PAWN_PARSE_EXPECTED_SWITCH_CASE",
                    "Внутри switch ожидался case или default",
                );

                self.synchronize_statement();
                continue;
            };

            let mut statements = Vec::new();

            while !self.at_eof()
                && !self.check_punctuation(PunctuationKind::RightBrace)
                && !self.check_keyword(PawnKeyword::Case)
                && !self.check_keyword(PawnKeyword::Default)
            {
                self.skip_comments();

                if self.check_punctuation(PunctuationKind::RightBrace)
                    || self.check_keyword(PawnKeyword::Case)
                    || self.check_keyword(PawnKeyword::Default)
                    || self.at_eof()
                {
                    break;
                }

                let previous_cursor = self.cursor;

                if let Some(statement) = self.parse_statement() {
                    statements.push(statement);
                }

                if self.cursor == previous_cursor && !self.at_eof() {
                    self.advance();
                }
            }

            cases.push(SwitchCase {
                value,
                statements,
                range: self.range_from(case_start),
            });
        }

        self.expect_punctuation(PunctuationKind::RightBrace, "`}` после switch");

        Statement {
            kind: StatementKind::Switch { expression, cases },
            range: self.range_from(start),
        }
    }

    // ========================================================================
    // PARENTHESIZED EXPRESSIONS
    // ========================================================================

    fn parse_parenthesized_expression(&mut self, expected: &str) -> Expression {
        let start = self.current().range.start;

        if !self.match_punctuation(PunctuationKind::LeftParenthesis) {
            self.report_unexpected(expected);

            return Expression::new(
                ExpressionKind::Identifier("<missing>".to_string()),
                self.current_range(),
            );
        }

        let mut expression = self.parse_expression(0).unwrap_or_else(|| {
            self.report_current("PAWN_PARSE_EXPECTED_EXPRESSION", "Ожидалось выражение");

            Expression::new(
                ExpressionKind::Identifier("<missing>".to_string()),
                SourceRange::empty(self.last_end),
            )
        });

        self.expect_punctuation(PunctuationKind::RightParenthesis, "`)` после выражения");

        expression.range = SourceRange {
            start,
            end: self.last_end,
        };

        expression
    }

    // ========================================================================
    // EXPRESSIONS: PRATT PARSER
    // ========================================================================

    /// Разбирает выражение с минимальным приоритетом.
    ///
    /// Assignment и ternary являются правоассоциативными.
    fn parse_expression(&mut self, minimum_precedence: u8) -> Option<Expression> {
        self.skip_comments();

        let mut left = self.parse_prefix_expression()?;

        loop {
            self.skip_comments();

            if self.at_eof() {
                break;
            }

            // ---------------------------------------------------------------
            // POSTFIX: function call
            // ---------------------------------------------------------------

            if self.check_punctuation(PunctuationKind::LeftParenthesis) {
                left = self.parse_call_expression(left);
                continue;
            }

            // ---------------------------------------------------------------
            // POSTFIX: array indexing
            // ---------------------------------------------------------------

            if self.match_punctuation(PunctuationKind::LeftBracket) {
                let index = self.parse_expression(0).unwrap_or_else(|| {
                    self.report_current(
                        "PAWN_PARSE_EXPECTED_INDEX",
                        "Ожидалось выражение индекса массива",
                    );

                    Expression::new(
                        ExpressionKind::Identifier("<missing>".to_string()),
                        self.current_range(),
                    )
                });

                self.expect_punctuation(PunctuationKind::RightBracket, "`]` после индекса массива");

                let range = SourceRange {
                    start: left.range.start,
                    end: self.last_end,
                };

                left = Expression::new(
                    ExpressionKind::Index {
                        target: Box::new(left),
                        index: Box::new(index),
                    },
                    range,
                );

                continue;
            }

            // ---------------------------------------------------------------
            // POSTFIX: member access
            // ---------------------------------------------------------------

            let pointer_access = self.check_operator(OperatorKind::Arrow);
            let dot_access = self.check_punctuation(PunctuationKind::Dot);

            if pointer_access || dot_access {
                self.advance();

                let member = self.expect_identifier();

                let range = SourceRange {
                    start: left.range.start,
                    end: self.last_end,
                };

                left = Expression::new(
                    ExpressionKind::Member {
                        target: Box::new(left),
                        member,
                        pointer_access,
                    },
                    range,
                );

                continue;
            }

            // ---------------------------------------------------------------
            // POSTFIX: increment / decrement
            // ---------------------------------------------------------------

            let postfix_operator = if self.match_operator(OperatorKind::Increment) {
                Some(PostfixOperator::Increment)
            } else if self.match_operator(OperatorKind::Decrement) {
                Some(PostfixOperator::Decrement)
            } else {
                None
            };

            if let Some(operator) = postfix_operator {
                let range = SourceRange {
                    start: left.range.start,
                    end: self.last_end,
                };

                left = Expression::new(
                    ExpressionKind::Postfix {
                        operator,
                        operand: Box::new(left),
                    },
                    range,
                );

                continue;
            }

            // ---------------------------------------------------------------
            // TERNARY: condition ? then : else
            // ---------------------------------------------------------------

            if self.check_operator(OperatorKind::Question) && minimum_precedence <= 2 {
                self.advance();

                let then_value = self.parse_expression(0).unwrap_or_else(|| {
                    self.report_current(
                        "PAWN_PARSE_EXPECTED_TERNARY_BRANCH",
                        "Ожидалось выражение после `?`",
                    );

                    Expression::new(
                        ExpressionKind::Identifier("<missing>".to_string()),
                        self.current_range(),
                    )
                });

                self.expect_punctuation(PunctuationKind::Colon, "`:` в тернарном выражении");

                let else_value = self.parse_expression(2).unwrap_or_else(|| {
                    self.report_current(
                        "PAWN_PARSE_EXPECTED_TERNARY_BRANCH",
                        "Ожидалось выражение после `:`",
                    );

                    Expression::new(
                        ExpressionKind::Identifier("<missing>".to_string()),
                        self.current_range(),
                    )
                });

                let range = SourceRange {
                    start: left.range.start,
                    end: self.last_end,
                };

                left = Expression::new(
                    ExpressionKind::Conditional {
                        condition: Box::new(left),
                        then_value: Box::new(then_value),
                        else_value: Box::new(else_value),
                    },
                    range,
                );

                continue;
            }

            // ---------------------------------------------------------------
            // BINARY / ASSIGNMENT OPERATORS
            // ---------------------------------------------------------------

            let Some(operator) = self.current_operator() else {
                break;
            };

            let Some(precedence) = Self::operator_precedence(operator) else {
                break;
            };

            if precedence < minimum_precedence {
                break;
            }

            self.advance();

            let is_assignment = Self::assignment_operator(operator).is_some();

            // Assignment правоассоциативен.
            let right_minimum = if is_assignment {
                precedence
            } else {
                precedence.saturating_add(1)
            };

            let right = self.parse_expression(right_minimum).unwrap_or_else(|| {
                self.report_current(
                    "PAWN_PARSE_EXPECTED_RIGHT_OPERAND",
                    format!("Ожидался правый операнд оператора `{:?}`", operator),
                );

                Expression::new(
                    ExpressionKind::Identifier("<missing>".to_string()),
                    self.current_range(),
                )
            });

            let range = SourceRange {
                start: left.range.start,
                end: right.range.end,
            };

            if let Some(assignment_operator) = Self::assignment_operator(operator) {
                left = Expression::new(
                    ExpressionKind::Assignment {
                        operator: assignment_operator,
                        target: Box::new(left),
                        value: Box::new(right),
                    },
                    range,
                );
            } else if let Some(binary_operator) = Self::binary_operator(operator) {
                left = Expression::new(
                    ExpressionKind::Binary {
                        operator: binary_operator,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    range,
                );
            } else {
                break;
            }
        }

        Some(left)
    }

    fn current_operator(&self) -> Option<OperatorKind> {
        match self.current().kind {
            TokenKind::Operator(operator) => Some(operator),
            _ => None,
        }
    }

    // ========================================================================
    // PREFIX EXPRESSIONS
    // ========================================================================

    fn parse_prefix_expression(&mut self) -> Option<Expression> {
        self.skip_comments();

        if self.at_eof() {
            return None;
        }

        let start = self.current().range.start;

        // ---------------------------------------------------------------
        // Unary operators
        // ---------------------------------------------------------------

        let unary_operator = match self.current().kind {
            TokenKind::Operator(OperatorKind::Plus) => Some(UnaryOperator::Plus),
            TokenKind::Operator(OperatorKind::Minus) => Some(UnaryOperator::Minus),
            TokenKind::Operator(OperatorKind::LogicalNot)
            | TokenKind::Operator(OperatorKind::WordNot) => Some(UnaryOperator::LogicalNot),
            TokenKind::Operator(OperatorKind::BitwiseNot) => Some(UnaryOperator::BitwiseNot),
            TokenKind::Operator(OperatorKind::BitwiseAnd) => Some(UnaryOperator::AddressOf),
            TokenKind::Operator(OperatorKind::Increment) => Some(UnaryOperator::PrefixIncrement),
            TokenKind::Operator(OperatorKind::Decrement) => Some(UnaryOperator::PrefixDecrement),
            _ => None,
        };

        if let Some(operator) = unary_operator {
            self.advance();

            let operand = self.parse_expression(13)?;

            return Some(Expression::new(
                ExpressionKind::Unary {
                    operator,
                    operand: Box::new(operand),
                },
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Intrinsics: sizeof / tagof
        // ---------------------------------------------------------------

        if self.match_keyword(PawnKeyword::Sizeof) {
            let operand = self.parse_expression(13)?;

            return Some(Expression::new(
                ExpressionKind::Intrinsic {
                    name: "sizeof".to_string(),
                    operand: Box::new(operand),
                },
                self.range_from(start),
            ));
        }

        if self.match_keyword(PawnKeyword::Tagof) {
            let operand = self.parse_expression(13)?;

            return Some(Expression::new(
                ExpressionKind::Intrinsic {
                    name: "tagof".to_string(),
                    operand: Box::new(operand),
                },
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Tag cast: Float:value
        // ---------------------------------------------------------------

        if self.has_tag_prefix() {
            let tag = self.parse_optional_tag().unwrap_or_default();
            let expression = self.parse_expression(13)?;

            return Some(Expression::new(
                ExpressionKind::TagCast {
                    tag,
                    expression: Box::new(expression),
                },
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Literals
        // ---------------------------------------------------------------

        let literal_kind = match self.current().kind {
            TokenKind::IntegerLiteral => Some(LiteralKind::Integer),
            TokenKind::FloatLiteral => Some(LiteralKind::Float),
            TokenKind::StringLiteral => Some(LiteralKind::String),
            TokenKind::CharacterLiteral => Some(LiteralKind::Character),
            _ => None,
        };

        if let Some(kind) = literal_kind {
            let value = self.advance().lexeme;

            return Some(Expression::new(
                ExpressionKind::Literal { kind, value },
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Boolean literals
        // ---------------------------------------------------------------

        if self.match_keyword(PawnKeyword::True) {
            return Some(Expression::new(
                ExpressionKind::Boolean(true),
                self.range_from(start),
            ));
        }

        if self.match_keyword(PawnKeyword::False) {
            return Some(Expression::new(
                ExpressionKind::Boolean(false),
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Identifier
        // ---------------------------------------------------------------

        if self.check_identifier() {
            let name = self.advance().lexeme;

            return Some(Expression::new(
                ExpressionKind::Identifier(name),
                self.range_from(start),
            ));
        }

        // ---------------------------------------------------------------
        // Parenthesized expression
        // ---------------------------------------------------------------

        if self.match_punctuation(PunctuationKind::LeftParenthesis) {
            let mut expression = self.parse_expression(0)?;

            self.expect_punctuation(PunctuationKind::RightParenthesis, "`)` после выражения");

            expression.range = self.range_from(start);

            return Some(expression);
        }

        // ---------------------------------------------------------------
        // Array initializer
        // ---------------------------------------------------------------

        if self.check_punctuation(PunctuationKind::LeftBrace) {
            return self.parse_array_initializer();
        }

        self.report_current(
            "PAWN_PARSE_EXPECTED_EXPRESSION",
            format!("Ожидалось выражение, получено `{}`", self.current().lexeme),
        );

        if !self.at_eof() {
            self.advance();
        }

        None
    }

    // ========================================================================
    // FUNCTION CALLS
    // ========================================================================

    fn parse_call_expression(&mut self, callee: Expression) -> Expression {
        let start = callee.range.start;

        self.advance(); // (

        let mut arguments = Vec::new();

        while !self.at_eof() && !self.check_punctuation(PunctuationKind::RightParenthesis) {
            self.skip_comments();

            if self.check_punctuation(PunctuationKind::RightParenthesis) {
                break;
            }

            let previous_cursor = self.cursor;

            if let Some(argument) = self.parse_expression(0) {
                arguments.push(argument);
            }

            if self.match_punctuation(PunctuationKind::Comma) {
                continue;
            }

            if self.check_punctuation(PunctuationKind::RightParenthesis) {
                break;
            }

            if self.cursor == previous_cursor {
                self.advance();
            } else {
                self.report_unexpected("`,` или `)` в аргументах функции");
                break;
            }
        }

        self.expect_punctuation(
            PunctuationKind::RightParenthesis,
            "`)` после аргументов функции",
        );

        Expression::new(
            ExpressionKind::Call {
                callee: Box::new(callee),
                arguments,
            },
            self.range_from(start),
        )
    }

    // ========================================================================
    // OPERATOR PRECEDENCE
    // ========================================================================

    fn operator_precedence(operator: OperatorKind) -> Option<u8> {
        match operator {
            // Assignment: right associative.
            OperatorKind::Assign
            | OperatorKind::AddAssign
            | OperatorKind::SubtractAssign
            | OperatorKind::MultiplyAssign
            | OperatorKind::DivideAssign
            | OperatorKind::ModuloAssign
            | OperatorKind::BitwiseAndAssign
            | OperatorKind::BitwiseOrAssign
            | OperatorKind::BitwiseXorAssign
            | OperatorKind::ShiftLeftAssign
            | OperatorKind::ShiftRightAssign
            | OperatorKind::ShiftRightUnsignedAssign => Some(1),

            // Logical OR.
            OperatorKind::LogicalOr | OperatorKind::WordOr => Some(3),

            // Logical AND.
            OperatorKind::LogicalAnd | OperatorKind::WordAnd => Some(4),

            // Bitwise.
            OperatorKind::BitwiseOr => Some(5),
            OperatorKind::BitwiseXor => Some(6),
            OperatorKind::BitwiseAnd => Some(7),

            // Equality.
            OperatorKind::Equal | OperatorKind::NotEqual => Some(8),

            // Relational.
            OperatorKind::Less
            | OperatorKind::LessEqual
            | OperatorKind::Greater
            | OperatorKind::GreaterEqual => Some(9),

            // Shifts.
            OperatorKind::ShiftLeft
            | OperatorKind::ShiftRight
            | OperatorKind::ShiftRightUnsigned => Some(10),

            // Additive.
            OperatorKind::Plus | OperatorKind::Minus => Some(11),

            // Multiplicative.
            OperatorKind::Multiply | OperatorKind::Divide | OperatorKind::Modulo => Some(12),

            _ => None,
        }
    }

    fn assignment_operator(operator: OperatorKind) -> Option<AssignmentOperator> {
        match operator {
            OperatorKind::Assign => Some(AssignmentOperator::Assign),
            OperatorKind::AddAssign => Some(AssignmentOperator::AddAssign),
            OperatorKind::SubtractAssign => Some(AssignmentOperator::SubtractAssign),
            OperatorKind::MultiplyAssign => Some(AssignmentOperator::MultiplyAssign),
            OperatorKind::DivideAssign => Some(AssignmentOperator::DivideAssign),
            OperatorKind::ModuloAssign => Some(AssignmentOperator::ModuloAssign),
            OperatorKind::BitwiseAndAssign => Some(AssignmentOperator::BitwiseAndAssign),
            OperatorKind::BitwiseOrAssign => Some(AssignmentOperator::BitwiseOrAssign),
            OperatorKind::BitwiseXorAssign => Some(AssignmentOperator::BitwiseXorAssign),
            OperatorKind::ShiftLeftAssign => Some(AssignmentOperator::ShiftLeftAssign),
            OperatorKind::ShiftRightAssign => Some(AssignmentOperator::ShiftRightAssign),
            OperatorKind::ShiftRightUnsignedAssign => {
                Some(AssignmentOperator::ShiftRightUnsignedAssign)
            }
            _ => None,
        }
    }

    fn binary_operator(operator: OperatorKind) -> Option<BinaryOperator> {
        match operator {
            OperatorKind::Plus => Some(BinaryOperator::Add),
            OperatorKind::Minus => Some(BinaryOperator::Subtract),
            OperatorKind::Multiply => Some(BinaryOperator::Multiply),
            OperatorKind::Divide => Some(BinaryOperator::Divide),
            OperatorKind::Modulo => Some(BinaryOperator::Modulo),

            OperatorKind::Equal => Some(BinaryOperator::Equal),
            OperatorKind::NotEqual => Some(BinaryOperator::NotEqual),

            OperatorKind::Less => Some(BinaryOperator::Less),
            OperatorKind::LessEqual => Some(BinaryOperator::LessEqual),
            OperatorKind::Greater => Some(BinaryOperator::Greater),
            OperatorKind::GreaterEqual => Some(BinaryOperator::GreaterEqual),

            OperatorKind::LogicalAnd | OperatorKind::WordAnd => Some(BinaryOperator::LogicalAnd),
            OperatorKind::LogicalOr | OperatorKind::WordOr => Some(BinaryOperator::LogicalOr),

            OperatorKind::BitwiseAnd => Some(BinaryOperator::BitwiseAnd),
            OperatorKind::BitwiseOr => Some(BinaryOperator::BitwiseOr),
            OperatorKind::BitwiseXor => Some(BinaryOperator::BitwiseXor),

            OperatorKind::ShiftLeft => Some(BinaryOperator::ShiftLeft),
            OperatorKind::ShiftRight => Some(BinaryOperator::ShiftRight),
            OperatorKind::ShiftRightUnsigned => Some(BinaryOperator::ShiftRightUnsigned),

            _ => None,
        }
    }

    // ========================================================================
    // EXPECT HELPERS
    // ========================================================================

    fn expect_punctuation(&mut self, punctuation: PunctuationKind, expected: &str) -> bool {
        if self.match_punctuation(punctuation) {
            true
        } else {
            self.report_unexpected(expected);
            false
        }
    }

    // ========================================================================
    // ERROR RECOVERY
    // ========================================================================

    fn synchronize_statement(&mut self) {
        while !self.at_eof() {
            if self.check_punctuation(PunctuationKind::RightBrace) {
                return;
            }

            if self.match_punctuation(PunctuationKind::Semicolon) {
                return;
            }

            self.advance();
        }
    }

    fn synchronize_declaration(&mut self) {
        while !self.at_eof() {
            if self.check_punctuation(PunctuationKind::RightBrace) {
                return;
            }

            if self.match_punctuation(PunctuationKind::Semicolon) {
                return;
            }

            if self.cursor > 0
                && (self.check_keyword(PawnKeyword::Public)
                    || self.check_keyword(PawnKeyword::Static)
                    || self.check_keyword(PawnKeyword::Stock)
                    || self.check_keyword(PawnKeyword::Native)
                    || self.check_keyword(PawnKeyword::Forward)
                    || self.check_keyword(PawnKeyword::New)
                    || self.check_keyword(PawnKeyword::Enum))
            {
                return;
            }

            self.advance();
        }
    }
}

// ============================================================================
// PUBLIC API
// ============================================================================

/// Разбирает уже токенизированный Pawn-код.
pub fn parse(tokens: &[Token], uri: impl Into<String>) -> ParseResult {
    Parser::new(tokens, uri).parse()
}

/// Выполняет полный проход Lexer → Parser.
///
/// Диагностики Lexer сохраняются и объединяются
/// с диагностиками Parser.
pub fn parse_source(source: &str, uri: impl Into<String>) -> ParseResult {
    let uri = uri.into();

    // Шаг 1. Лексический анализ.
    let lexical_result = lex(source, uri.clone());

    // Шаг 2. Синтаксический анализ полученных токенов.
    let mut parse_result = parse(&lexical_result.tokens, uri);

    // Шаг 3. Объединяем диагностики Lexer и Parser.
    let mut diagnostics = lexical_result.diagnostics;
    diagnostics.extend(parse_result.diagnostics);

    // Шаг 4. Возвращаем единый результат анализа.
    parse_result.diagnostics = diagnostics;

    parse_result
}

#[cfg(test)]
mod tests {
    use super::{parse_source, Parser};

    use crate::pawn::ast::{
        AssignmentOperator, BinaryOperator, Declaration, ExpressionKind, ForInitializer,
        FunctionModifier, LiteralKind, PrototypeKind, StatementKind,
    };

    const TEST_URI: &str = "file:///project/main.pwn";

    fn parse_pawn(source: &str) -> super::ParseResult {
        parse_source(source, TEST_URI)
    }

    fn first_variable_initializer(result: &super::ParseResult) -> &crate::pawn::ast::Expression {
        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        variable.declarators[0]
            .initializer
            .as_ref()
            .expect("Expected initializer")
    }

    // ========================================================================
    // PROGRAM / DECLARATIONS
    // ========================================================================

    #[test]
    fn parses_empty_source() {
        let result = parse_pawn("");

        assert!(result.program.declarations.is_empty());
        assert!(!result.has_errors());
    }

    #[test]
    fn parses_global_variable() {
        let result = parse_pawn("new health = 100;");

        assert_eq!(result.program.declarations.len(), 1);
        assert!(!result.has_errors());

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected global variable");
        };

        assert_eq!(variable.declarators.len(), 1);
        assert_eq!(variable.declarators[0].name, "health");
    }

    #[test]
    fn parses_tagged_global_variable() {
        let result = parse_pawn("new Float:health = 100.0;");

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        assert_eq!(variable.tag.as_deref(), Some("Float"));
        assert_eq!(variable.declarators[0].name, "health");

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_multiple_global_variables() {
        let result = parse_pawn("new first = 1, second = 2, third = 3;");

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        assert_eq!(variable.declarators.len(), 3);
        assert_eq!(variable.declarators[0].name, "first");
        assert_eq!(variable.declarators[1].name, "second");
        assert_eq!(variable.declarators[2].name, "third");

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_constant_declaration() {
        let result = parse_pawn("const MAX_PLAYERS = 100;");

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        assert!(variable.is_const);
        assert_eq!(variable.declarators[0].name, "MAX_PLAYERS");

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_array_declaration() {
        let result = parse_pawn("new players[100];");

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        assert_eq!(variable.declarators[0].name, "players");
        assert_eq!(variable.declarators[0].dimensions.len(), 1);
        assert!(variable.declarators[0].dimensions[0].is_some());

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_unsized_array_declaration() {
        let result = parse_pawn("new message[];");

        let Declaration::Variable(variable) = &result.program.declarations[0] else {
            panic!("Expected variable declaration");
        };

        assert_eq!(variable.declarators[0].dimensions.len(), 1);
        assert!(variable.declarators[0].dimensions[0].is_none());
    }

    #[test]
    fn parses_array_initializer() {
        let result = parse_pawn("new values[] = { 10, 20, 30 };");

        let initializer = first_variable_initializer(&result);

        let ExpressionKind::ArrayInitializer(values) = &initializer.kind else {
            panic!("Expected array initializer");
        };

        assert_eq!(values.len(), 3);
        assert!(!result.has_errors());
    }

    #[test]
    fn parses_enum_declaration() {
        let result =
            parse_pawn("enum PlayerData { playerHealth, playerMoney = 100, playerLevel };");

        let Declaration::Enum(enumeration) = &result.program.declarations[0] else {
            panic!("Expected enum declaration");
        };

        assert_eq!(enumeration.entries.len(), 3);
        assert_eq!(enumeration.entries[0].name, "playerHealth");
        assert_eq!(enumeration.entries[1].name, "playerMoney");
        assert_eq!(enumeration.entries[2].name, "playerLevel");

        assert!(enumeration.entries[0].value.is_none());
        assert!(enumeration.entries[1].value.is_some());

        assert!(!result.has_errors());
    }

    // ========================================================================
    // FUNCTIONS / PARAMETERS
    // ========================================================================

    #[test]
    fn parses_public_function() {
        let result = parse_pawn("public OnGameModeInit() { return 1; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function declaration");
        };

        assert_eq!(function.prototype.name, "OnGameModeInit");
        assert!(function
            .prototype
            .modifiers
            .contains(&FunctionModifier::Public));

        assert_eq!(function.body.statements.len(), 1);
        assert!(!result.has_errors());
    }

    #[test]
    fn parses_native_prototype() {
        let result = parse_pawn("native GivePlayerMoney(playerid, money);");

        let Declaration::Prototype(prototype) = &result.program.declarations[0] else {
            panic!("Expected function prototype");
        };

        assert_eq!(prototype.kind, PrototypeKind::Native);
        assert_eq!(prototype.prototype.name, "GivePlayerMoney");
        assert_eq!(prototype.prototype.parameters.len(), 2);

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_forward_prototype() {
        let result = parse_pawn("forward OnPlayerConnect(playerid);");

        let Declaration::Prototype(prototype) = &result.program.declarations[0] else {
            panic!("Expected function prototype");
        };

        assert_eq!(prototype.kind, PrototypeKind::Forward);
        assert_eq!(prototype.prototype.name, "OnPlayerConnect");

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_function_return_tag() {
        let result = parse_pawn("stock Float:GetDistance(Float:x, Float:y) { return x + y; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function declaration");
        };

        assert_eq!(function.prototype.return_tag.as_deref(), Some("Float"));

        assert_eq!(function.prototype.name, "GetDistance");

        assert_eq!(function.prototype.parameters.len(), 2);

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_parameter_modifiers_and_arrays() {
        let result = parse_pawn("stock Test(&Float:value, const name[], limit = 10) { return 1; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function declaration");
        };

        let parameters = &function.prototype.parameters;

        assert_eq!(parameters.len(), 3);

        assert!(parameters[0].is_reference);
        assert_eq!(parameters[0].tag.as_deref(), Some("Float"));

        assert!(parameters[1].is_const);
        assert_eq!(parameters[1].name, "name");
        assert_eq!(parameters[1].dimensions.len(), 1);

        assert_eq!(parameters[2].name, "limit");
        assert!(parameters[2].default_value.is_some());

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_variadic_parameter() {
        let result = parse_pawn("native FormatMessage(const format[], ...);");

        let Declaration::Prototype(prototype) = &result.program.declarations[0] else {
            panic!("Expected prototype");
        };

        assert_eq!(prototype.prototype.parameters.len(), 2);
        assert!(prototype.prototype.parameters[1].is_variadic);

        assert!(!result.has_errors());
    }

    // ========================================================================
    // STATEMENTS
    // ========================================================================

    #[test]
    fn parses_local_variable_and_return() {
        let result = parse_pawn("public Test() { new value = 10; return value; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        assert_eq!(function.body.statements.len(), 2);

        assert!(matches!(
            &function.body.statements[0].kind,
            StatementKind::Variable(_)
        ));

        assert!(matches!(
            &function.body.statements[1].kind,
            StatementKind::Return(Some(_))
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_if_else() {
        let result = parse_pawn("public Test() { if (health > 0) return 1; else return 0; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        assert!(matches!(
            function.body.statements[0].kind,
            StatementKind::If {
                else_branch: Some(_),
                ..
            }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_while_loop() {
        let result = parse_pawn("public Test() { while (value > 0) { value--; } }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        assert!(matches!(
            function.body.statements[0].kind,
            StatementKind::While { .. }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_do_while_loop() {
        let result = parse_pawn("public Test() { do { value++; } while (value < 10); }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        assert!(matches!(
            function.body.statements[0].kind,
            StatementKind::DoWhile { .. }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_for_loop() {
        let result = parse_pawn("public Test() { for (new i = 0; i < 10; i++) { value += i; } }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        let StatementKind::For {
            initializer,
            condition,
            increment,
            ..
        } = &function.body.statements[0].kind
        else {
            panic!("Expected for statement");
        };

        assert!(matches!(initializer, Some(ForInitializer::Variable(_))));

        assert!(condition.is_some());
        assert!(increment.is_some());

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_switch_cases_and_default() {
        let result = parse_pawn(concat!(
            "public Test() {",
            " switch (value) {",
            "  case 1: value = 10; break;",
            "  case 2: value = 20; break;",
            "  default: value = 0;",
            " }",
            "}"
        ));

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        let StatementKind::Switch { cases, .. } = &function.body.statements[0].kind else {
            panic!("Expected switch statement");
        };

        assert_eq!(cases.len(), 3);
        assert!(cases[0].value.is_some());
        assert!(cases[1].value.is_some());
        assert!(cases[2].value.is_none());

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_goto_and_labels() {
        let result = parse_pawn("public Test() { goto done; done: return 1; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        assert!(matches!(
            function.body.statements[0].kind,
            StatementKind::Goto(_)
        ));

        assert!(matches!(
            function.body.statements[1].kind,
            StatementKind::Label { .. }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_break_and_continue() {
        let result = parse_pawn("public Test() { while (true) { break; continue; } }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function");
        };

        let StatementKind::While { body, .. } = &function.body.statements[0].kind else {
            panic!("Expected while");
        };

        let StatementKind::Block(block) = &body.kind else {
            panic!("Expected block");
        };

        assert!(matches!(block.statements[0].kind, StatementKind::Break));

        assert!(matches!(block.statements[1].kind, StatementKind::Continue));

        assert!(!result.has_errors());
    }

    // ========================================================================
    // EXPRESSIONS
    // ========================================================================

    #[test]
    fn respects_multiplication_precedence() {
        let result = parse_pawn("new value = 1 + 2 * 3;");

        let initializer = first_variable_initializer(&result);

        let ExpressionKind::Binary {
            operator, right, ..
        } = &initializer.kind
        else {
            panic!("Expected binary expression");
        };

        assert_eq!(*operator, BinaryOperator::Add);

        assert!(matches!(
            &right.kind,
            ExpressionKind::Binary {
                operator: BinaryOperator::Multiply,
                ..
            }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_right_associative_assignment() {
        let result = parse_pawn("public Test() { a = b = c; }");

        let Declaration::Function(function) = &result.program.declarations[0] else {
            panic!("Expected function declaration");
        };

        let StatementKind::Expression(expression) = &function.body.statements[0].kind else {
            panic!("Expected expression statement");
        };

        // Внешнее выражение: a = (...)
        let ExpressionKind::Assignment {
            operator,
            target,
            value,
        } = &expression.kind
        else {
            panic!("Expected outer assignment");
        };

        assert_eq!(*operator, AssignmentOperator::Assign);

        assert!(matches!(
            &target.kind,
            ExpressionKind::Identifier(name) if name == "a"
        ));

        // Внутреннее выражение: b = c
        let ExpressionKind::Assignment {
            operator,
            target,
            value,
        } = &value.kind
        else {
            panic!("Expected right-associative nested assignment");
        };

        assert_eq!(*operator, AssignmentOperator::Assign);

        assert!(matches!(
            &target.kind,
            ExpressionKind::Identifier(name) if name == "b"
        ));

        assert!(matches!(
            &value.kind,
            ExpressionKind::Identifier(name) if name == "c"
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_function_calls_and_arguments() {
        let result = parse_pawn("new value = SetPlayerHealth(playerid, 100.0);");

        let initializer = first_variable_initializer(&result);

        let ExpressionKind::Call { arguments, .. } = &initializer.kind else {
            panic!("Expected function call");
        };

        assert_eq!(arguments.len(), 2);
        assert!(!result.has_errors());
    }

    #[test]
    fn parses_array_indexing() {
        let result = parse_pawn("new value = players[playerid];");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(initializer.kind, ExpressionKind::Index { .. }));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_member_access() {
        let result = parse_pawn("new value = player->health;");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(
            initializer.kind,
            ExpressionKind::Member {
                pointer_access: true,
                ..
            }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_ternary_expression() {
        let result = parse_pawn("new value = health > 0 ? 1 : 0;");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(
            &initializer.kind,
            ExpressionKind::Conditional { .. }
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_tag_cast_expression() {
        let result = parse_pawn("new value = Float:health;");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(initializer.kind, ExpressionKind::TagCast { .. }));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_sizeof_intrinsic() {
        let result = parse_pawn("new count = sizeof(players);");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(initializer.kind, ExpressionKind::Intrinsic { .. }));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_boolean_literal() {
        let result = parse_pawn("new bool:enabled = true;");

        let initializer = first_variable_initializer(&result);

        assert!(matches!(initializer.kind, ExpressionKind::Boolean(true)));

        assert!(!result.has_errors());
    }

    #[test]
    fn parses_string_literal() {
        let result = parse_pawn(r#"new message[] = "Hello, world!";"#);

        let initializer = first_variable_initializer(&result);

        assert!(matches!(
            initializer.kind,
            ExpressionKind::Literal {
                kind: LiteralKind::String,
                ..
            }
        ));

        assert!(!result.has_errors());
    }

    // ========================================================================
    // PREPROCESSOR / COMMENTS
    // ========================================================================

    #[test]
    fn skips_preprocessor_directives() {
        let result = parse_pawn(concat!(
            "#include <a_samp>\n",
            "#define MAX_PLAYERS 100\n",
            "new players[MAX_PLAYERS];"
        ));

        assert_eq!(result.program.declarations.len(), 1);

        assert!(matches!(
            &result.program.declarations[0],
            Declaration::Variable(_)
        ));

        assert!(!result.has_errors());
    }

    #[test]
    fn ignores_comments_between_tokens() {
        let result = parse_pawn("public /* comment */ Test() { // body\n return 1; }");

        assert_eq!(result.program.declarations.len(), 1);
        assert!(!result.has_errors());
    }

    // ========================================================================
    // SOURCE RANGES / DIAGNOSTICS
    // ========================================================================

    #[test]
    fn attaches_uri_to_parser_diagnostics() {
        let result = parse_pawn("new value = ;");

        assert!(result.has_errors());

        let diagnostic = result.diagnostics.first().unwrap();

        assert_eq!(diagnostic.location.as_ref().unwrap().uri, TEST_URI);
    }

    #[test]
    fn reports_lexer_and_parser_diagnostics_together() {
        let result = parse_pawn("new value = 0x;");

        // Ошибка лексического анализа.
        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_LEX_INVALID_HEX_LITERAL" }));

        // Ошибка синтаксического анализа.
        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_PARSE_EXPECTED_EXPRESSION" }));

        // Обе диагностики должны относиться к Pawn.
        assert!(result
            .diagnostics
            .iter()
            .all(|diagnostic| { diagnostic.source == crate::diagnostics::DiagnosticSource::Pawn }));
    }

    #[test]
    fn recovers_and_parses_declaration_after_error() {
        let result = parse_pawn("new broken = ; new valid = 100;");

        assert!(result.has_errors());

        assert!(result.program.declarations.iter().any(|declaration| {
            matches!(
                declaration,
                Declaration::Variable(variable)
                    if variable.declarators.iter().any(|item| item.name == "valid")
            )
        }));
    }

    #[test]
    fn creates_program_range() {
        let result = parse_pawn("new value = 1;");

        assert_eq!(result.program.range.start.line, 0);
        assert!(result.program.range.end.character > 0);
    }

    #[test]
    fn parser_adds_eof_for_incomplete_token_list() {
        let lexical = crate::pawn::lexer::lex("new value = 1;", TEST_URI);

        let tokens_without_eof = &lexical.tokens[..lexical.tokens.len() - 1];

        let result = Parser::new(tokens_without_eof, TEST_URI).parse();

        assert_eq!(result.program.declarations.len(), 1);
        assert!(!result.has_errors());
    }

    #[test]
    fn handles_malformed_source_without_panicking() {
        let result = parse_pawn(concat!(
            "public Test( {",
            " new = ;",
            " if ( )",
            " switch {",
            " case :",
            " return",
            " }",
        ));

        assert!(result.has_errors());
    }

    #[test]
    fn parser_ignores_comments_without_mutating_lexer_output() {
        let source = concat!(
            "/// Callback documentation\n",
            "public /* modifier */ Test(/* parameter */ playerid)\n",
            "{\n",
            "    new /* local */ value = /* initializer */ 100;\n",
            "    return /* result */ value;\n",
            "}\n",
        );

        let lexical_result = crate::pawn::lexer::lex(source, TEST_URI);

        // Lexer по-прежнему сохраняет документационные комментарии.
        assert!(lexical_result
            .tokens
            .iter()
            .any(|token| { token.kind == crate::pawn::lexer::TokenKind::DocComment }));

        // Lexer также сохраняет обычные комментарии.
        assert!(lexical_result
            .tokens
            .iter()
            .any(|token| { token.kind.is_comment() }));

        // Parser использует собственную копию токенов без комментариев.
        let parse_result = Parser::new(&lexical_result.tokens, TEST_URI).parse();

        assert_eq!(parse_result.program.declarations.len(), 1);

        assert!(!parse_result.has_errors());
    }

    #[test]
    fn parses_left_associative_subtraction() {
        let result = parse_pawn("new value = a - b - c;");

        let initializer = first_variable_initializer(&result);

        let ExpressionKind::Binary {
            operator,
            left,
            right,
        } = &initializer.kind
        else {
            panic!("Expected outer binary expression");
        };

        assert_eq!(*operator, BinaryOperator::Subtract);

        // (a - b) - c
        assert!(matches!(
            &left.kind,
            ExpressionKind::Binary {
                operator: BinaryOperator::Subtract,
                ..
            }
        ));

        assert!(matches!(
            &right.kind,
            ExpressionKind::Identifier(name) if name == "c"
        ));

        assert!(!result.has_errors());
    }
}
