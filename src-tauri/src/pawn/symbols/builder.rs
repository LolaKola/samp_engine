//! Построение Symbol Table из Pawn AST.

use crate::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource, RelatedInformation,
    SourceLocation, SourceRange,
};

use super::{
    scope::{Scope, ScopeId, ScopeKind},
    symbol::{Symbol, SymbolId, SymbolKind, SymbolModifiers, SymbolReference},
    table::SymbolTable,
};

use crate::pawn::ast::{
    BlockStatement, Declaration, EnumDeclaration, Expression, ExpressionKind, ForInitializer,
    FunctionDeclaration, FunctionModifier, FunctionPrototype, FunctionPrototypeDeclaration,
    Parameter, Program, PrototypeKind, Statement, StatementKind, VariableDeclaration,
    VariableDeclarator,
};

/// Результат построения Symbol Table.
#[derive(Debug, Clone)]
pub struct SymbolTableBuildResult {
    pub table: SymbolTable,
    pub diagnostics: Vec<Diagnostic>,
}

impl SymbolTableBuildResult {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
    }
}

/// Создаёт Symbol Table из AST.
pub fn build_symbol_table(program: &Program, uri: impl Into<String>) -> SymbolTableBuildResult {
    SymbolTableBuilder::new(uri).build(program)
}

struct SymbolTableBuilder {
    table: SymbolTable,
    uri: String,
    diagnostics: Vec<Diagnostic>,
}

impl SymbolTableBuilder {
    fn new(uri: impl Into<String>) -> Self {
        let uri = uri.into();

        let uri = if uri.trim().is_empty() {
            "untitled://pawn".to_string()
        } else {
            uri
        };

        let root = Scope::new(
            ScopeId(0),
            None,
            ScopeKind::Global,
            SourceRange::empty(crate::diagnostics::SourcePosition::zero()),
        );

        Self {
            table: SymbolTable::new(root),
            uri,
            diagnostics: Vec::new(),
        }
    }

    fn build(mut self, program: &Program) -> SymbolTableBuildResult {
        for declaration in &program.declarations {
            self.build_declaration(declaration);
        }

        self.resolve_references();

        SymbolTableBuildResult {
            table: self.table,
            diagnostics: self.diagnostics,
        }
    }

    // ========================================================================
    // SCOPE MANAGEMENT
    // ========================================================================

    fn create_scope(&mut self, parent: ScopeId, kind: ScopeKind, range: SourceRange) -> ScopeId {
        let id = ScopeId(self.table.scopes.len() as u32);

        let scope = Scope::new(id, Some(parent), kind, range);

        self.table.scopes.push(scope);

        if let Some(parent_scope) = self.table.scopes.get_mut(parent.index()) {
            parent_scope.children.push(id);
        }

        id
    }

    // ========================================================================
    // SYMBOL REGISTRATION
    // ========================================================================

    fn register_symbol(&mut self, scope_id: ScopeId, mut symbol: Symbol) -> SymbolId {
        let existing_id = self
            .table
            .scope(scope_id)
            .and_then(|scope| scope.get_local(&symbol.name));

        if let Some(existing_id) = existing_id {
            let compatible = self
                .table
                .symbol(existing_id)
                .is_some_and(|existing| existing.accepts_function_declaration(symbol.kind));

            if compatible {
                if let Some(existing) = self.table.symbols.get_mut(existing_id.index()) {
                    existing.add_declaration(symbol.declaration_range().unwrap_or(
                        symbol.definition.unwrap_or(SourceRange::empty(
                            crate::diagnostics::SourcePosition::zero(),
                        )),
                    ));

                    if symbol.kind == SymbolKind::Function {
                        existing.kind = SymbolKind::Function;
                        existing.definition = symbol.definition;
                    }

                    if existing.tag.is_none() {
                        existing.tag = symbol.tag;
                    }

                    return existing_id;
                }
            }

            self.report_duplicate_symbol(
                &symbol.name,
                symbol.declaration_range().unwrap_or_else(|| {
                    SourceRange::empty(crate::diagnostics::SourcePosition::zero())
                }),
                existing_id,
            );

            return existing_id;
        }

        let id = SymbolId(self.table.symbols.len() as u32);
        symbol.id = id;
        symbol.scope_id = scope_id;

        self.table.symbols.push(symbol);

        let symbol_name = self.table.symbols[id.index()].name.clone();

        if let Some(scope) = self.table.scopes.get_mut(scope_id.index()) {
            scope.symbols.insert(symbol_name, id);
        }

        id
    }

    fn report_duplicate_symbol(
        &mut self,
        name: &str,
        new_range: SourceRange,
        existing_id: SymbolId,
    ) {
        let existing_range = self
            .table
            .symbol(existing_id)
            .and_then(Symbol::declaration_range);

        let mut diagnostic = Diagnostic::new(
            DiagnosticSeverity::Error,
            DiagnosticSource::Pawn,
            DiagnosticCode::new("PAWN_DUPLICATE_SYMBOL")
                .expect("Static diagnostic code must be valid"),
            format!("Символ `{name}` уже объявлен в этой области видимости"),
        );

        if let Ok(location) = SourceLocation::new(self.uri.clone(), new_range) {
            diagnostic = diagnostic.with_location(location);
        }

        if let Some(range) = existing_range {
            if let Ok(location) = SourceLocation::new(self.uri.clone(), range) {
                diagnostic.add_related_information(RelatedInformation::new(
                    location,
                    "Первое объявление символа находится здесь",
                ));
            }
        }

        self.diagnostics.push(diagnostic);
    }

    fn make_symbol(
        &self,
        name: impl Into<String>,
        kind: SymbolKind,
        scope_id: ScopeId,
        range: SourceRange,
    ) -> Symbol {
        Symbol::new(SymbolId(0), name, kind, scope_id, range)
    }

    fn modifiers_from_function(modifiers: &[FunctionModifier]) -> SymbolModifiers {
        SymbolModifiers {
            is_public: modifiers.contains(&FunctionModifier::Public),
            is_static: modifiers.contains(&FunctionModifier::Static),
            is_stock: modifiers.contains(&FunctionModifier::Stock),
            ..SymbolModifiers::default()
        }
    }

    // ========================================================================
    // TOP-LEVEL DECLARATIONS
    // ========================================================================

    fn build_declaration(&mut self, declaration: &Declaration) {
        match declaration {
            Declaration::Function(function) => {
                self.build_function(function);
            }

            Declaration::Prototype(prototype) => {
                self.build_prototype(prototype);
            }

            Declaration::Variable(variable) => {
                self.build_variable_declaration(variable, self.table.root_scope);
            }

            Declaration::Enum(enumeration) => {
                self.build_enum(enumeration);
            }
        }
    }

    fn build_function(&mut self, function: &FunctionDeclaration) {
        let root = self.table.root_scope;
        let prototype = &function.prototype;

        let mut symbol = self.make_symbol(
            prototype.name.clone(),
            SymbolKind::Function,
            root,
            prototype.range,
        );

        symbol.tag = prototype.return_tag.clone();
        symbol.modifiers = Self::modifiers_from_function(&prototype.modifiers);
        symbol.definition = Some(function.range);

        self.register_symbol(root, symbol);

        // Параметры и локальные переменные тела функции
        // находятся в одной функциональной области видимости.
        let function_scope = self.create_scope(root, ScopeKind::Function, function.range);

        self.build_parameters(&prototype.parameters, function_scope);

        // Тело функции использует уже созданный Function Scope.
        self.build_block_contents(&function.body, function_scope);
    }

    fn build_prototype(&mut self, declaration: &FunctionPrototypeDeclaration) {
        let root = self.table.root_scope;
        let prototype = &declaration.prototype;

        let kind = match declaration.kind {
            PrototypeKind::Native => SymbolKind::Native,
            PrototypeKind::Forward => SymbolKind::Forward,
        };

        let mut symbol = self.make_symbol(prototype.name.clone(), kind, root, prototype.range);

        symbol.tag = prototype.return_tag.clone();
        symbol.modifiers = Self::modifiers_from_function(&prototype.modifiers);

        self.register_symbol(root, symbol);

        // Параметры прототипа доступны только внутри его описания.
        let prototype_scope = self.create_scope(root, ScopeKind::Function, declaration.range);

        self.build_parameters(&prototype.parameters, prototype_scope);
    }

    fn build_parameters(&mut self, parameters: &[Parameter], scope_id: ScopeId) {
        for parameter in parameters {
            let mut symbol = self.make_symbol(
                parameter.name.clone(),
                SymbolKind::Parameter,
                scope_id,
                parameter.range,
            );

            symbol.tag = parameter.tag.clone();
            symbol.dimensions = parameter.dimensions.len();

            symbol.modifiers = SymbolModifiers {
                is_const: parameter.is_const,
                is_reference: parameter.is_reference,
                is_variadic: parameter.is_variadic,
                ..SymbolModifiers::default()
            };

            self.register_symbol(scope_id, symbol);

            for dimension in parameter.dimensions.iter().flatten() {
                self.collect_expression(dimension, scope_id);
            }

            if let Some(default_value) = &parameter.default_value {
                self.collect_expression(default_value, scope_id);
            }
        }
    }

    fn build_variable_declaration(&mut self, declaration: &VariableDeclaration, scope_id: ScopeId) {
        for declarator in &declaration.declarators {
            self.build_variable(declaration, declarator, scope_id);
        }
    }

    fn build_variable(
        &mut self,
        declaration: &VariableDeclaration,
        declarator: &VariableDeclarator,
        scope_id: ScopeId,
    ) {
        let kind = if declaration.is_const {
            SymbolKind::Constant
        } else {
            SymbolKind::Variable
        };

        let mut symbol =
            self.make_symbol(declarator.name.clone(), kind, scope_id, declarator.range);

        symbol.tag = declaration.tag.clone();
        symbol.dimensions = declarator.dimensions.len();

        symbol.modifiers = SymbolModifiers {
            is_const: declaration.is_const,
            is_public: declaration.modifiers.contains(&FunctionModifier::Public),
            is_static: declaration.modifiers.contains(&FunctionModifier::Static),
            is_stock: declaration.modifiers.contains(&FunctionModifier::Stock),
            ..SymbolModifiers::default()
        };

        self.register_symbol(scope_id, symbol);

        for dimension in declarator.dimensions.iter().flatten() {
            self.collect_expression(dimension, scope_id);
        }

        if let Some(initializer) = &declarator.initializer {
            self.collect_expression(initializer, scope_id);
        }
    }

    fn build_enum(&mut self, enumeration: &EnumDeclaration) {
        let root = self.table.root_scope;

        if let Some(name) = &enumeration.name {
            let symbol = self.make_symbol(name.clone(), SymbolKind::Enum, root, enumeration.range);

            self.register_symbol(root, symbol);
        }

        for entry in &enumeration.entries {
            let mut symbol = self.make_symbol(
                entry.name.clone(),
                SymbolKind::EnumMember,
                root,
                entry.range,
            );

            symbol.modifiers.is_const = true;
            symbol.tag = enumeration.name.clone();

            self.register_symbol(root, symbol);

            if let Some(value) = &entry.value {
                self.collect_expression(value, root);
            }
        }
    }

    // ========================================================================
    // STATEMENTS / LOCAL SCOPES
    // ========================================================================

    fn build_block_contents(&mut self, block: &BlockStatement, scope_id: ScopeId) {
        for statement in &block.statements {
            self.build_statement(statement, scope_id);
        }
    }

    fn build_statement(&mut self, statement: &Statement, scope_id: ScopeId) {
        match &statement.kind {
            StatementKind::Block(block) => {
                let child = self.create_scope(scope_id, ScopeKind::Block, block.range);

                self.build_block_contents(block, child);
            }

            StatementKind::Variable(declaration) => {
                self.build_variable_declaration(declaration, scope_id);
            }

            StatementKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect_expression(condition, scope_id);
                self.build_statement(then_branch, scope_id);

                if let Some(branch) = else_branch {
                    self.build_statement(branch, scope_id);
                }
            }

            StatementKind::While { condition, body } => {
                self.collect_expression(condition, scope_id);
                self.build_statement(body, scope_id);
            }

            StatementKind::DoWhile { body, condition } => {
                self.build_statement(body, scope_id);
                self.collect_expression(condition, scope_id);
            }

            StatementKind::For {
                initializer,
                condition,
                increment,
                body,
            } => {
                let for_scope = self.create_scope(scope_id, ScopeKind::For, statement.range);

                if let Some(initializer) = initializer {
                    self.build_for_initializer(initializer, for_scope);
                }

                if let Some(condition) = condition {
                    self.collect_expression(condition, for_scope);
                }

                if let Some(increment) = increment {
                    self.collect_expression(increment, for_scope);
                }

                self.build_statement(body, for_scope);
            }

            StatementKind::Switch { expression, cases } => {
                let switch_scope = self.create_scope(scope_id, ScopeKind::Switch, statement.range);

                self.collect_expression(expression, switch_scope);

                for case in cases {
                    if let Some(value) = &case.value {
                        self.collect_expression(value, switch_scope);
                    }

                    for case_statement in &case.statements {
                        self.build_statement(case_statement, switch_scope);
                    }
                }
            }

            StatementKind::Return(expression) => {
                if let Some(expression) = expression {
                    self.collect_expression(expression, scope_id);
                }
            }

            StatementKind::Break | StatementKind::Continue | StatementKind::Empty => {}

            StatementKind::Goto(name) => {
                self.table.references.push(SymbolReference::new(
                    name.clone(),
                    statement.range,
                    scope_id,
                ));
            }

            StatementKind::Label {
                name,
                statement: inner,
            } => {
                let symbol =
                    self.make_symbol(name.clone(), SymbolKind::Label, scope_id, statement.range);

                self.register_symbol(scope_id, symbol);

                if let Some(inner) = inner {
                    self.build_statement(inner, scope_id);
                }
            }

            StatementKind::Expression(expression) => {
                self.collect_expression(expression, scope_id);
            }
        }
    }

    fn build_for_initializer(&mut self, initializer: &ForInitializer, scope_id: ScopeId) {
        match initializer {
            ForInitializer::Variable(declaration) => {
                self.build_variable_declaration(declaration, scope_id);
            }

            ForInitializer::Expression(expression) => {
                self.collect_expression(expression, scope_id);
            }
        }
    }

    // ========================================================================
    // EXPRESSION REFERENCES
    // ========================================================================

    fn collect_expression(&mut self, expression: &Expression, scope_id: ScopeId) {
        match &expression.kind {
            ExpressionKind::Identifier(name) => {
                self.table.references.push(SymbolReference::new(
                    name.clone(),
                    expression.range,
                    scope_id,
                ));
            }

            ExpressionKind::Literal { .. } | ExpressionKind::Boolean(_) => {}

            ExpressionKind::Unary { operand, .. } | ExpressionKind::Postfix { operand, .. } => {
                self.collect_expression(operand, scope_id);
            }

            ExpressionKind::Binary { left, right, .. } => {
                self.collect_expression(left, scope_id);
                self.collect_expression(right, scope_id);
            }

            ExpressionKind::Assignment { target, value, .. } => {
                self.collect_expression(target, scope_id);
                self.collect_expression(value, scope_id);
            }

            ExpressionKind::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.collect_expression(condition, scope_id);
                self.collect_expression(then_value, scope_id);
                self.collect_expression(else_value, scope_id);
            }

            ExpressionKind::Call { callee, arguments } => {
                self.collect_expression(callee, scope_id);

                for argument in arguments {
                    self.collect_expression(argument, scope_id);
                }
            }

            ExpressionKind::Index { target, index } => {
                self.collect_expression(target, scope_id);
                self.collect_expression(index, scope_id);
            }

            ExpressionKind::Member { target, .. } => {
                // Имя member не является обычной переменной текущего Scope.
                self.collect_expression(target, scope_id);
            }

            ExpressionKind::TagCast { expression, .. } => {
                self.collect_expression(expression, scope_id);
            }

            ExpressionKind::ArrayInitializer(expressions) => {
                for expression in expressions {
                    self.collect_expression(expression, scope_id);
                }
            }

            ExpressionKind::Intrinsic { operand, .. } => {
                self.collect_expression(operand, scope_id);
            }
        }
    }

    // ========================================================================
    // REFERENCE RESOLUTION
    // ========================================================================

    fn resolve_references(&mut self) {
        let resolved: Vec<Option<SymbolId>> = self
            .table
            .references
            .iter()
            .map(|reference| {
                self.table
                    .lookup(reference.scope_id, &reference.name)
                    .map(|symbol| symbol.id)
            })
            .collect();

        for (reference, symbol_id) in self.table.references.iter_mut().zip(resolved) {
            reference.resolved = symbol_id;
        }
    }
}
