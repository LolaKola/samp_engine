//! Semantic Analyzer для языка Pawn.
//!
//! Отвечает за:
//! - проверку совместимости Pawn tags;
//! - проверку сигнатур функций;
//! - проверку количества и типов аргументов;
//! - проверку вызовов функций;
//! - проверку изменения const;
//! - проверку индексации массивов;
//! - проверку возвращаемых значений;
//! - проверку break / continue;
//! - диагностику неразрешённых символов в строгом режиме;
//! - сбор типов выражений для будущего IntelliSense.
//!
//! Semantic Analyzer не зависит от Tauri и Frontend.
//! Неизвестные символы по умолчанию не считаются ошибкой,
//! поскольку они могут объявляться во внешних .inc-файлах.

use std::collections::HashMap;

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, RelatedInformation,
    SourceLocation, SourceRange,
};

use super::ast::{
    BinaryOperator, Declaration, EnumDeclaration, Expression, ExpressionKind, ForInitializer,
    FunctionDeclaration, FunctionPrototype, LiteralKind, Parameter, Program, PrototypeKind,
    Statement, StatementKind, UnaryOperator, VariableDeclaration,
};

use super::symbols::{Symbol, SymbolId, SymbolKind, SymbolTable};

// ============================================================================
// PUBLIC API
// ============================================================================

/// Настройки семантического анализа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticAnalysisOptions {
    /// Сообщать об идентификаторах, которые не удалось найти в Symbol Table.
    ///
    /// По умолчанию false.
    ///
    /// Это важно до реализации Include Index:
    /// printf, GivePlayerMoney и другие функции могут объявляться
    /// во внешних include-файлах, отсутствующих в текущем AST.
    pub report_unresolved_symbols: bool,
}

impl Default for SemanticAnalysisOptions {
    fn default() -> Self {
        Self {
            report_unresolved_symbols: false,
        }
    }
}

/// Тип выражения, определённый Semantic Analyzer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InferredPawnType {
    /// Pawn tag, например Float, bool, PlayerData.
    pub tag: Option<String>,

    /// Количество измерений массива.
    ///
    /// 0 — скаляр;
    /// 1 — одномерный массив;
    /// 2 — двумерный массив.
    pub dimensions: usize,

    /// true, если анализатор смог определить тип.
    pub is_known: bool,
}

impl InferredPawnType {
    pub fn unknown() -> Self {
        Self::default()
    }

    pub fn scalar(tag: Option<String>) -> Self {
        Self {
            tag,
            dimensions: 0,
            is_known: true,
        }
    }

    pub fn array(tag: Option<String>, dimensions: usize) -> Self {
        Self {
            tag,
            dimensions,
            is_known: true,
        }
    }

    pub fn is_array(&self) -> bool {
        self.dimensions > 0
    }
}

/// Результат семантического анализа.
#[derive(Debug, Clone, Default)]
pub struct SemanticAnalysisResult {
    /// Диагностики текущего документа.
    pub diagnostics: Vec<Diagnostic>,

    /// Определённые типы выражений.
    ///
    /// SourceRange используется как ключ, чтобы позднее
    /// можно было связывать типы с позициями курсора в редакторе.
    pub expression_types: HashMap<SourceRange, InferredPawnType>,
}

impl SemanticAnalysisResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == DiagnosticSeverity::Warning)
            .count()
    }

    pub fn expression_type(&self, range: SourceRange) -> Option<&InferredPawnType> {
        self.expression_types.get(&range)
    }
}

/// Запускает семантический анализ с настройками по умолчанию.
pub fn analyze_semantics(
    program: &Program,
    symbol_table: &SymbolTable,
    uri: impl Into<String>,
) -> SemanticAnalysisResult {
    analyze_semantics_with_options(
        program,
        symbol_table,
        uri,
        SemanticAnalysisOptions::default(),
    )
}

/// Запускает семантический анализ с пользовательскими настройками.
pub fn analyze_semantics_with_options(
    program: &Program,
    symbol_table: &SymbolTable,
    uri: impl Into<String>,
    options: SemanticAnalysisOptions,
) -> SemanticAnalysisResult {
    SemanticAnalyzer::new(symbol_table, uri, options).analyze(program)
}

// ============================================================================
// FUNCTION SIGNATURES
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParameterSignature {
    tag: Option<String>,
    dimensions: usize,
    is_reference: bool,
    is_variadic: bool,
    has_default: bool,
}

impl ParameterSignature {
    fn from_parameter(parameter: &Parameter) -> Self {
        Self {
            tag: parameter.tag.clone(),
            dimensions: parameter.dimensions.len(),
            is_reference: parameter.is_reference,
            is_variadic: parameter.is_variadic,
            has_default: parameter.default_value.is_some(),
        }
    }
}

#[derive(Debug, Clone)]
struct FunctionSignature {
    return_tag: Option<String>,
    parameters: Vec<ParameterSignature>,
    range: SourceRange,
}

impl FunctionSignature {
    fn from_prototype(prototype: &FunctionPrototype) -> Self {
        Self {
            return_tag: prototype.return_tag.clone(),
            parameters: prototype
                .parameters
                .iter()
                .map(ParameterSignature::from_parameter)
                .collect(),
            range: prototype.range,
        }
    }

    /// Сравнивает именно форму сигнатуры.
    ///
    /// Имена параметров намеренно не сравниваются:
    /// forward Foo(playerid) и Foo(id) совместимы.
    fn has_same_shape(&self, other: &Self) -> bool {
        self.return_tag == other.return_tag && self.parameters == other.parameters
    }

    /// Минимальное количество обязательных аргументов.
    fn minimum_arguments(&self) -> usize {
        self.parameters
            .iter()
            .filter(|parameter| !parameter.has_default && !parameter.is_variadic)
            .count()
    }

    /// Количество фиксированных параметров.
    fn fixed_parameter_count(&self) -> usize {
        self.parameters
            .iter()
            .filter(|parameter| !parameter.is_variadic)
            .count()
    }

    fn is_variadic(&self) -> bool {
        self.parameters
            .iter()
            .any(|parameter| parameter.is_variadic)
    }

    fn parameter_for_argument(&self, index: usize) -> Option<&ParameterSignature> {
        self.parameters.get(index).or_else(|| {
            self.parameters
                .last()
                .filter(|parameter| parameter.is_variadic)
        })
    }
}

// ============================================================================
// ANALYZER
// ============================================================================

struct SemanticAnalyzer<'a> {
    symbol_table: &'a SymbolTable,

    uri: String,

    options: SemanticAnalysisOptions,

    diagnostics: Vec<Diagnostic>,

    /// (Имя символа, диапазон ссылки) -> Symbol ID.
    ///
    /// Symbol Table уже разрешил ссылки. Повторно обходить
    /// иерархию Scope для каждого выражения не требуется.
    resolved_references: HashMap<(String, SourceRange), SymbolId>,

    /// Имя функции -> её сигнатура.
    function_signatures: HashMap<String, FunctionSignature>,

    /// Диапазон выражения -> определённый тип.
    expression_types: HashMap<SourceRange, InferredPawnType>,

    loop_depth: usize,

    switch_depth: usize,
}

impl<'a> SemanticAnalyzer<'a> {
    fn new(
        symbol_table: &'a SymbolTable,
        uri: impl Into<String>,
        options: SemanticAnalysisOptions,
    ) -> Self {
        let uri = uri.into();

        let uri = if uri.trim().is_empty() {
            "untitled://pawn".to_string()
        } else {
            uri
        };

        let mut resolved_references = HashMap::new();

        for reference in symbol_table.references() {
            if let Some(symbol_id) = reference.resolved {
                resolved_references.insert((reference.name.clone(), reference.range), symbol_id);
            }
        }

        Self {
            symbol_table,
            uri,
            options,
            diagnostics: Vec::new(),
            resolved_references,
            function_signatures: HashMap::new(),
            expression_types: HashMap::new(),
            loop_depth: 0,
            switch_depth: 0,
        }
    }

    fn analyze(mut self, program: &Program) -> SemanticAnalysisResult {
        // Сначала собираем все сигнатуры.
        //
        // Благодаря этому вызов функции может находиться
        // раньше её определения в исходном файле.
        self.collect_function_signatures(program);

        // Неизвестные символы проверяются только при включённом
        // строгом режиме. До Include Index это должно быть отключено.
        if self.options.report_unresolved_symbols {
            self.check_unresolved_symbols();
        }

        for declaration in &program.declarations {
            self.analyze_declaration(declaration);
        }

        SemanticAnalysisResult {
            diagnostics: self.diagnostics,
            expression_types: self.expression_types,
        }
    }

    // ========================================================================
    // DIAGNOSTICS
    // ========================================================================

    fn make_diagnostic(
        &self,
        severity: DiagnosticSeverity,
        code: &'static str,
        message: impl Into<String>,
        range: SourceRange,
    ) -> Diagnostic {
        let diagnostic = Diagnostic::new(
            severity,
            DiagnosticSource::Pawn,
            DiagnosticCode::new(code).expect("Semantic Analyzer diagnostic code must be valid"),
            message,
        );

        match SourceLocation::new(self.uri.clone(), range) {
            Ok(location) => diagnostic.with_location(location),
            Err(_) => diagnostic,
        }
    }

    fn report(
        &mut self,
        severity: DiagnosticSeverity,
        code: &'static str,
        message: impl Into<String>,
        range: SourceRange,
    ) {
        let diagnostic = self.make_diagnostic(severity, code, message, range);

        self.diagnostics.push(diagnostic);
    }

    fn report_error(&mut self, code: &'static str, message: impl Into<String>, range: SourceRange) {
        self.report(DiagnosticSeverity::Error, code, message, range);
    }

    fn report_warning(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        range: SourceRange,
    ) {
        self.report(DiagnosticSeverity::Warning, code, message, range);
    }

    fn report_related(
        &mut self,
        severity: DiagnosticSeverity,
        code: &'static str,
        message: impl Into<String>,
        range: SourceRange,
        related_range: SourceRange,
        related_message: impl Into<String>,
    ) {
        let mut diagnostic = self.make_diagnostic(severity, code, message, range);

        if let Ok(location) = SourceLocation::new(self.uri.clone(), related_range) {
            diagnostic.add_related_information(RelatedInformation::new(location, related_message));
        }

        self.diagnostics.push(diagnostic);
    }

    // ========================================================================
    // SYMBOL RESOLUTION
    // ========================================================================

    fn symbol_id_for_identifier(&self, name: &str, range: SourceRange) -> Option<SymbolId> {
        self.resolved_references
            .get(&(name.to_string(), range))
            .copied()
    }

    fn symbol_for_identifier(&self, name: &str, range: SourceRange) -> Option<&Symbol> {
        let symbol_id = self.symbol_id_for_identifier(name, range)?;

        self.symbol_table.symbol(symbol_id)
    }

    fn symbol_for_lvalue(&self, expression: &Expression) -> Option<&Symbol> {
        match &expression.kind {
            ExpressionKind::Identifier(name) => self.symbol_for_identifier(name, expression.range),

            ExpressionKind::Index { target, .. } => self.symbol_for_lvalue(target),

            _ => None,
        }
    }

    fn check_unresolved_symbols(&mut self) {
        let unresolved: Vec<_> = self
            .symbol_table
            .unresolved_references()
            .map(|reference| (reference.name.clone(), reference.range))
            .collect();

        for (name, range) in unresolved {
            self.report_error(
                "PAWN_UNDEFINED_SYMBOL",
                format!("Символ `{name}` не объявлен и не найден в доступной области видимости"),
                range,
            );
        }
    }

    // ========================================================================
    // FUNCTION SIGNATURE COLLECTION
    // ========================================================================

    fn collect_function_signatures(&mut self, program: &Program) {
        for declaration in &program.declarations {
            match declaration {
                Declaration::Function(function) => {
                    self.register_function_signature(&function.prototype);
                }

                Declaration::Prototype(prototype) => {
                    self.register_function_signature(&prototype.prototype);
                }

                Declaration::Variable(_) | Declaration::Enum(_) => {}
            }
        }
    }

    fn register_function_signature(&mut self, prototype: &FunctionPrototype) {
        let signature = FunctionSignature::from_prototype(prototype);

        if let Some(previous) = self.function_signatures.get(&prototype.name).cloned() {
            if !previous.has_same_shape(&signature) {
                self.report_related(
                    DiagnosticSeverity::Error,
                    "PAWN_FUNCTION_SIGNATURE_MISMATCH",
                    format!(
                        "Сигнатура функции `{}` отличается от предыдущего объявления",
                        prototype.name
                    ),
                    prototype.range,
                    previous.range,
                    "Предыдущее объявление функции находится здесь",
                );
            }

            return;
        }

        self.function_signatures
            .insert(prototype.name.clone(), signature);
    }

    // ========================================================================
    // TOP-LEVEL DECLARATIONS
    // ========================================================================

    fn analyze_declaration(&mut self, declaration: &Declaration) {
        match declaration {
            Declaration::Function(function) => {
                self.analyze_function(function);
            }

            Declaration::Prototype(prototype) => {
                self.analyze_parameters(&prototype.prototype.parameters);
            }

            Declaration::Variable(variable) => {
                self.analyze_variable_declaration(variable);
            }

            Declaration::Enum(enumeration) => {
                self.analyze_enum(enumeration);
            }
        }
    }

    fn analyze_function(&mut self, function: &FunctionDeclaration) {
        self.analyze_parameters(&function.prototype.parameters);

        let return_tag = function.prototype.return_tag.as_deref();

        self.analyze_block_contents(&function.body.statements, return_tag);
    }

    fn analyze_parameters(&mut self, parameters: &[Parameter]) {
        for parameter in parameters {
            for dimension in parameter.dimensions.iter().flatten() {
                self.analyze_expression(dimension);
            }

            if let Some(default_value) = &parameter.default_value {
                let actual = self.analyze_expression(default_value);

                self.check_tag_compatibility(
                    parameter.tag.as_deref(),
                    actual.tag.as_deref(),
                    default_value.range,
                    "Значение параметра по умолчанию",
                );
            }
        }
    }

    fn analyze_variable_declaration(&mut self, declaration: &VariableDeclaration) {
        for declarator in &declaration.declarators {
            for dimension in declarator.dimensions.iter().flatten() {
                self.analyze_expression(dimension);
            }

            if let Some(initializer) = &declarator.initializer {
                let actual = self.analyze_expression(initializer);

                self.check_tag_compatibility(
                    declaration.tag.as_deref(),
                    actual.tag.as_deref(),
                    initializer.range,
                    &format!("Инициализация переменной `{}`", declarator.name),
                );
            }
        }
    }

    fn analyze_enum(&mut self, enumeration: &EnumDeclaration) {
        for entry in &enumeration.entries {
            if let Some(value) = &entry.value {
                let actual = self.analyze_expression(value);

                if actual.dimensions > 0 {
                    self.report_error(
                        "PAWN_ENUM_MEMBER_ARRAY_VALUE",
                        format!(
                            "Значение элемента enum `{}` не может быть массивом",
                            entry.name
                        ),
                        value.range,
                    );
                }
            }
        }
    }

    // ========================================================================
    // STATEMENTS
    // ========================================================================

    fn analyze_block_contents(&mut self, statements: &[Statement], return_tag: Option<&str>) {
        for statement in statements {
            self.analyze_statement(statement, return_tag);
        }
    }

    fn analyze_statement(&mut self, statement: &Statement, return_tag: Option<&str>) {
        match &statement.kind {
            StatementKind::Block(block) => {
                self.analyze_block_contents(&block.statements, return_tag);
            }

            StatementKind::Variable(declaration) => {
                self.analyze_variable_declaration(declaration);
            }

            StatementKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.analyze_expression(condition);

                self.analyze_statement(then_branch, return_tag);

                if let Some(branch) = else_branch {
                    self.analyze_statement(branch, return_tag);
                }
            }

            StatementKind::While { condition, body } => {
                self.analyze_expression(condition);

                self.loop_depth += 1;
                self.analyze_statement(body, return_tag);
                self.loop_depth -= 1;
            }

            StatementKind::DoWhile { body, condition } => {
                self.loop_depth += 1;
                self.analyze_statement(body, return_tag);
                self.loop_depth -= 1;

                self.analyze_expression(condition);
            }

            StatementKind::For {
                initializer,
                condition,
                increment,
                body,
            } => {
                if let Some(initializer) = initializer {
                    self.analyze_for_initializer(initializer);
                }

                if let Some(condition) = condition {
                    self.analyze_expression(condition);
                }

                if let Some(increment) = increment {
                    self.analyze_expression(increment);
                }

                self.loop_depth += 1;
                self.analyze_statement(body, return_tag);
                self.loop_depth -= 1;
            }

            StatementKind::Switch { expression, cases } => {
                let switch_type = self.analyze_expression(expression);

                self.switch_depth += 1;

                for case in cases {
                    if let Some(value) = &case.value {
                        let case_type = self.analyze_expression(value);

                        self.check_tag_compatibility(
                            switch_type.tag.as_deref(),
                            case_type.tag.as_deref(),
                            value.range,
                            "Значение case не соответствует типу switch",
                        );
                    }

                    self.analyze_block_contents(&case.statements, return_tag);
                }

                self.switch_depth -= 1;
            }

            StatementKind::Return(expression) => {
                if let Some(expression) = expression {
                    let actual = self.analyze_expression(expression);

                    self.check_tag_compatibility_with_code(
                        "PAWN_RETURN_TAG_MISMATCH",
                        return_tag,
                        actual.tag.as_deref(),
                        expression.range,
                        "Возвращаемое значение функции",
                    );
                }
            }

            StatementKind::Break => {
                if self.loop_depth == 0 && self.switch_depth == 0 {
                    self.report_error(
                        "PAWN_BREAK_OUTSIDE_LOOP_OR_SWITCH",
                        "`break` может использоваться только внутри цикла или switch",
                        statement.range,
                    );
                }
            }

            StatementKind::Continue => {
                if self.loop_depth == 0 {
                    self.report_error(
                        "PAWN_CONTINUE_OUTSIDE_LOOP",
                        "`continue` может использоваться только внутри цикла",
                        statement.range,
                    );
                }
            }

            StatementKind::Goto(_) | StatementKind::Empty => {
                // Проверка goto будет расширена вместе
                // с полноценной моделью управления потоком.
            }

            StatementKind::Label {
                statement: inner, ..
            } => {
                if let Some(inner) = inner {
                    self.analyze_statement(inner, return_tag);
                }
            }

            StatementKind::Expression(expression) => {
                self.analyze_expression(expression);
            }
        }
    }

    fn analyze_for_initializer(&mut self, initializer: &ForInitializer) {
        match initializer {
            ForInitializer::Variable(declaration) => {
                self.analyze_variable_declaration(declaration);
            }

            ForInitializer::Expression(expression) => {
                self.analyze_expression(expression);
            }
        }
    }

    // ========================================================================
    // EXPRESSIONS
    // ========================================================================

    fn analyze_expression(&mut self, expression: &Expression) -> InferredPawnType {
        let inferred = match &expression.kind {
            ExpressionKind::Identifier(name) => self
                .symbol_for_identifier(name, expression.range)
                .map(Self::type_from_symbol)
                .unwrap_or_else(InferredPawnType::unknown),

            ExpressionKind::Literal { kind, .. } => match kind {
                LiteralKind::Integer | LiteralKind::Character => InferredPawnType::scalar(None),

                LiteralKind::Float => InferredPawnType::scalar(Some("Float".to_string())),

                // Строковый литерал в Pawn ведёт себя как массив символов.
                LiteralKind::String => InferredPawnType::array(None, 1),
            },

            ExpressionKind::Boolean(_) => InferredPawnType::scalar(Some("bool".to_string())),

            ExpressionKind::Unary { operator, operand } => {
                let operand_type = self.analyze_expression(operand);

                if matches!(
                    *operator,
                    UnaryOperator::PrefixIncrement | UnaryOperator::PrefixDecrement
                ) {
                    self.check_const_write(operand);
                }

                if matches!(*operator, UnaryOperator::LogicalNot) {
                    InferredPawnType::scalar(Some("bool".to_string()))
                } else {
                    operand_type
                }
            }

            ExpressionKind::Postfix { operand, .. } => {
                let operand_type = self.analyze_expression(operand);

                self.check_const_write(operand);

                operand_type
            }

            ExpressionKind::Binary {
                operator,
                left,
                right,
            } => self.analyze_binary_expression(*operator, left, right, expression.range),

            ExpressionKind::Assignment { target, value, .. } => {
                let target_type = self.analyze_expression(target);
                let value_type = self.analyze_expression(value);

                self.check_const_write(target);

                self.check_tag_compatibility(
                    target_type.tag.as_deref(),
                    value_type.tag.as_deref(),
                    value.range,
                    "Присваиваемое значение",
                );

                value_type
            }

            ExpressionKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.analyze_expression(condition);

                let then_type = self.analyze_expression(then_value);
                let else_type = self.analyze_expression(else_value);

                self.check_tag_compatibility(
                    then_type.tag.as_deref(),
                    else_type.tag.as_deref(),
                    else_value.range,
                    "Ветви тернарного выражения имеют разные tags",
                );

                self.merge_types(&then_type, &else_type)
            }

            ExpressionKind::Call { callee, arguments } => self.analyze_call(callee, arguments),

            ExpressionKind::Index { target, index } => {
                let target_type = self.analyze_expression(target);
                let index_type = self.analyze_expression(index);

                if target_type.is_known && target_type.dimensions == 0 {
                    self.report_error(
                        "PAWN_INDEX_NON_ARRAY",
                        "Индексация применяется к выражению, которое не является массивом",
                        target.range,
                    );
                }

                if index_type.tag.as_deref() == Some("Float") {
                    self.report_error(
                        "PAWN_FLOAT_ARRAY_INDEX",
                        "Индекс массива должен иметь целочисленный тип",
                        index.range,
                    );
                } else if index_type.tag.is_some() {
                    self.report_warning(
                        "PAWN_ARRAY_INDEX_TAG_MISMATCH",
                        "Индекс массива имеет дополнительный Pawn tag",
                        index.range,
                    );
                }

                if target_type.is_known && target_type.dimensions > 0 {
                    InferredPawnType::array(
                        target_type.tag,
                        target_type.dimensions.saturating_sub(1),
                    )
                } else {
                    InferredPawnType::unknown()
                }
            }

            ExpressionKind::Member { target, .. } => {
                self.analyze_expression(target);

                // Тип member будет определяться после появления
                // полноценной модели Pawn tags и структур данных.
                InferredPawnType::unknown()
            }

            ExpressionKind::TagCast { tag, expression } => {
                let inner = self.analyze_expression(expression);

                InferredPawnType {
                    tag: Some(tag.clone()),
                    dimensions: inner.dimensions,
                    is_known: true,
                }
            }

            ExpressionKind::ArrayInitializer(expressions) => {
                self.analyze_array_initializer(expressions, expression.range)
            }

            ExpressionKind::Intrinsic { name, operand } => {
                self.analyze_expression(operand);

                // Эти intrinsic возвращают целочисленное значение.
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "sizeof" | "tagof" | "state"
                ) {
                    InferredPawnType::scalar(None)
                } else {
                    InferredPawnType::unknown()
                }
            }
        };

        self.expression_types
            .insert(expression.range, inferred.clone());

        inferred
    }

    fn analyze_binary_expression(
        &mut self,
        operator: BinaryOperator,
        left: &Expression,
        right: &Expression,
        range: SourceRange,
    ) -> InferredPawnType {
        let left_type = self.analyze_expression(left);
        let right_type = self.analyze_expression(right);

        self.check_tag_compatibility(
            left_type.tag.as_deref(),
            right_type.tag.as_deref(),
            range,
            "Операнды операции имеют разные Pawn tags",
        );

        match operator {
            BinaryOperator::Equal
            | BinaryOperator::NotEqual
            | BinaryOperator::Less
            | BinaryOperator::LessEqual
            | BinaryOperator::Greater
            | BinaryOperator::GreaterEqual
            | BinaryOperator::LogicalAnd
            | BinaryOperator::LogicalOr => InferredPawnType::scalar(Some("bool".to_string())),

            _ => self.merge_types(&left_type, &right_type),
        }
    }

    fn analyze_array_initializer(
        &mut self,
        expressions: &[Expression],
        range: SourceRange,
    ) -> InferredPawnType {
        let mut element_type: Option<InferredPawnType> = None;

        for expression in expressions {
            let current = self.analyze_expression(expression);

            if let Some(previous) = &element_type {
                self.check_tag_compatibility(
                    previous.tag.as_deref(),
                    current.tag.as_deref(),
                    expression.range,
                    "Элементы массива имеют разные Pawn tags",
                );
            } else {
                element_type = Some(current);
            }
        }

        match element_type {
            Some(element_type) => {
                InferredPawnType::array(element_type.tag, element_type.dimensions.saturating_add(1))
            }

            None => {
                self.expression_types
                    .insert(range, InferredPawnType::array(None, 1));

                InferredPawnType::array(None, 1)
            }
        }
    }

    // ========================================================================
    // FUNCTION CALLS
    // ========================================================================

    fn analyze_call(&mut self, callee: &Expression, arguments: &[Expression]) -> InferredPawnType {
        self.analyze_expression(callee);

        let argument_types: Vec<InferredPawnType> = arguments
            .iter()
            .map(|argument| self.analyze_expression(argument))
            .collect();

        let name = match &callee.kind {
            ExpressionKind::Identifier(name) => name.clone(),
            _ => return InferredPawnType::unknown(),
        };

        let symbol = self.symbol_for_identifier(&name, callee.range).cloned();

        if let Some(symbol) = &symbol {
            if !matches!(
                symbol.kind,
                SymbolKind::Function | SymbolKind::Native | SymbolKind::Forward
            ) {
                self.report_error(
                    "PAWN_CALL_NON_FUNCTION",
                    format!("`{name}` не является функцией и не может быть вызвана"),
                    callee.range,
                );

                return InferredPawnType::unknown();
            }
        }

        let signature = self.function_signatures.get(&name).cloned();

        if let Some(signature) = signature {
            self.validate_call_arguments(
                &name,
                &signature,
                arguments,
                &argument_types,
                callee.range,
            );

            return InferredPawnType::scalar(signature.return_tag);
        }

        symbol
            .map(|symbol| InferredPawnType::scalar(symbol.tag.clone()))
            .unwrap_or_else(InferredPawnType::unknown)
    }

    fn validate_call_arguments(
        &mut self,
        function_name: &str,
        signature: &FunctionSignature,
        arguments: &[Expression],
        argument_types: &[InferredPawnType],
        call_range: SourceRange,
    ) {
        let argument_count = arguments.len();

        let minimum = signature.minimum_arguments();
        let maximum = signature.fixed_parameter_count();

        let too_few = argument_count < minimum;
        let too_many = !signature.is_variadic() && argument_count > maximum;

        if too_few || too_many {
            let expected = if signature.is_variadic() {
                format!("не менее {minimum}")
            } else if minimum == maximum {
                maximum.to_string()
            } else {
                format!("{minimum}–{maximum}")
            };

            self.report_error(
                "PAWN_ARGUMENT_COUNT_MISMATCH",
                format!(
                    "Функция `{function_name}` ожидает {expected} аргументов, получено {argument_count}"
                ),
                call_range,
            );
        }

        for (index, argument_type) in argument_types.iter().enumerate() {
            let Some(parameter) = signature.parameter_for_argument(index) else {
                continue;
            };

            if parameter.dimensions > 0 && argument_type.is_known && argument_type.dimensions == 0 {
                self.report_error(
                    "PAWN_ARGUMENT_ARRAY_MISMATCH",
                    format!(
                        "Аргумент {} функции `{function_name}` должен быть массивом",
                        index + 1
                    ),
                    arguments[index].range,
                );
            } else if parameter.dimensions == 0
                && argument_type.is_known
                && argument_type.dimensions > 0
            {
                self.report_error(
                    "PAWN_ARGUMENT_ARRAY_MISMATCH",
                    format!(
                        "Аргумент {} функции `{function_name}` не должен быть массивом",
                        index + 1
                    ),
                    arguments[index].range,
                );
            }

            self.check_tag_compatibility_with_code(
                "PAWN_ARGUMENT_TAG_MISMATCH",
                parameter.tag.as_deref(),
                argument_type.tag.as_deref(),
                arguments[index].range,
                &format!("Аргумент {} функции `{function_name}`", index + 1),
            );
        }
    }

    // ========================================================================
    // TYPE CHECKING
    // ========================================================================

    fn type_from_symbol(symbol: &Symbol) -> InferredPawnType {
        InferredPawnType {
            tag: symbol.tag.clone(),
            dimensions: symbol.dimensions,
            is_known: true,
        }
    }

    fn merge_types(&self, left: &InferredPawnType, right: &InferredPawnType) -> InferredPawnType {
        if !left.is_known {
            return right.clone();
        }

        if !right.is_known {
            return left.clone();
        }

        let tag = if left.tag == right.tag {
            left.tag.clone()
        } else {
            left.tag.clone().or_else(|| right.tag.clone())
        };

        InferredPawnType {
            tag,
            dimensions: left.dimensions.min(right.dimensions),
            is_known: true,
        }
    }

    fn check_tag_compatibility(
        &mut self,
        expected_tag: Option<&str>,
        actual_tag: Option<&str>,
        range: SourceRange,
        context: &str,
    ) {
        self.check_tag_compatibility_with_code(
            "PAWN_TAG_MISMATCH",
            expected_tag,
            actual_tag,
            range,
            context,
        );
    }

    fn check_tag_compatibility_with_code(
        &mut self,
        code: &'static str,
        expected_tag: Option<&str>,
        actual_tag: Option<&str>,
        range: SourceRange,
        context: &str,
    ) {
        let (Some(expected), Some(actual)) = (expected_tag, actual_tag) else {
            return;
        };

        if expected != actual {
            self.report_warning(
                code,
                format!("{context}: ожидался tag `{expected}`, получен `{actual}`"),
                range,
            );
        }
    }

    fn check_const_write(&mut self, target: &Expression) {
        let symbol = self.symbol_for_lvalue(target).cloned();

        let Some(symbol) = symbol else {
            return;
        };

        if symbol.modifiers.is_const
            || matches!(symbol.kind, SymbolKind::Constant | SymbolKind::EnumMember)
        {
            self.report_error(
                "PAWN_ASSIGN_TO_CONST",
                format!("Нельзя изменить константу `{}`", symbol.name),
                target.range,
            );
        }
    }
}

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use crate::pawn::{
        analyze_semantics, analyze_semantics_with_options, build_symbol_table, parse_source,
        SemanticAnalysisOptions,
    };

    use super::SemanticAnalysisResult;

    const TEST_URI: &str = "file:///test/semantic.pwn";

    fn analyze(source: &str) -> SemanticAnalysisResult {
        let parsed = parse_source(source, TEST_URI);

        let symbol_table = build_symbol_table(&parsed.program, TEST_URI);

        analyze_semantics(&parsed.program, &symbol_table.table, TEST_URI)
    }

    fn has_code(result: &SemanticAnalysisResult, code: &str) -> bool {
        result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == code)
    }

    #[test]
    fn reports_assignment_tag_mismatch() {
        let result = analyze(
            r#"
            new Float:speed = 1.0;

            public OnGameModeInit()
            {
                new bool:ready = true;

                speed = ready;

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_TAG_MISMATCH"));
    }

    #[test]
    fn reports_assignment_to_const() {
        let result = analyze(
            r#"
            const MAX_HEALTH = 100;

            public OnGameModeInit()
            {
                MAX_HEALTH = 50;

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_ASSIGN_TO_CONST"));
    }

    #[test]
    fn reports_call_with_wrong_argument_count() {
        let result = analyze(
            r#"
            forward SetHealth(playerid, Float:amount);

            public OnGameModeInit()
            {
                SetHealth(0);

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_ARGUMENT_COUNT_MISMATCH"));
    }

    #[test]
    fn reports_call_argument_tag_mismatch() {
        let result = analyze(
            r#"
            forward SetHealth(playerid, Float:amount);

            public OnGameModeInit()
            {
                SetHealth(0, true);

                return 1;
            }
            "#,
        );

        assert!(
            has_code(&result, "PAWN_ARGUMENT_TAG_MISMATCH")
                || has_code(&result, "PAWN_TAG_MISMATCH")
        );
    }

    #[test]
    fn reports_incompatible_function_signatures() {
        let result = analyze(
            r#"
            forward Calculate(value);
            forward Calculate(value, extra);
            "#,
        );

        assert!(has_code(&result, "PAWN_FUNCTION_SIGNATURE_MISMATCH"));
    }

    #[test]
    fn reports_indexing_non_array_value() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                new health = 100;

                return health[0];
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_INDEX_NON_ARRAY"));
    }

    #[test]
    fn reports_float_array_index() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                new values[10];
                new Float:index = 1.0;

                return values[index];
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_FLOAT_ARRAY_INDEX"));
    }

    #[test]
    fn reports_calling_variable_as_function() {
        let result = analyze(
            r#"
            new health = 100;

            public OnGameModeInit()
            {
                health();

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_CALL_NON_FUNCTION"));
    }

    #[test]
    fn reports_return_tag_mismatch() {
        let result = analyze(
            r#"
            Float:GetHealth()
            {
                return true;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_RETURN_TAG_MISMATCH"));
    }

    #[test]
    fn reports_break_outside_loop_or_switch() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                break;

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_BREAK_OUTSIDE_LOOP_OR_SWITCH"));
    }

    #[test]
    fn reports_continue_outside_loop() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                continue;

                return 1;
            }
            "#,
        );

        assert!(has_code(&result, "PAWN_CONTINUE_OUTSIDE_LOOP"));
    }

    #[test]
    fn does_not_report_external_include_symbols_by_default() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                printf("Hello");

                GivePlayerMoney(0, 100);

                return 1;
            }
            "#,
        );

        assert!(!has_code(&result, "PAWN_UNDEFINED_SYMBOL"));
    }

    #[test]
    fn reports_unresolved_symbols_in_strict_mode() {
        let source = r#"
            public OnGameModeInit()
            {
                return definitelyMissing;
            }
        "#;

        let parsed = parse_source(source, TEST_URI);

        let symbol_table = build_symbol_table(&parsed.program, TEST_URI);

        let result = analyze_semantics_with_options(
            &parsed.program,
            &symbol_table.table,
            TEST_URI,
            SemanticAnalysisOptions {
                report_unresolved_symbols: true,
            },
        );

        assert!(has_code(&result, "PAWN_UNDEFINED_SYMBOL"));
    }

    #[test]
    fn collects_expression_types() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                new health = 100;

                return health + 10;
            }
            "#,
        );

        assert!(!result.expression_types.is_empty());
    }

    #[test]
    fn allows_break_inside_loop() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                while (true)
                {
                    break;
                }

                return 1;
            }
            "#,
        );

        assert!(!has_code(&result, "PAWN_BREAK_OUTSIDE_LOOP_OR_SWITCH"));
    }

    #[test]
    fn allows_continue_inside_loop() {
        let result = analyze(
            r#"
            public OnGameModeInit()
            {
                for (new index = 0; index < 10; index++)
                {
                    continue;
                }

                return 1;
            }
            "#,
        );

        assert!(!has_code(&result, "PAWN_CONTINUE_OUTSIDE_LOOP"));
    }
}
