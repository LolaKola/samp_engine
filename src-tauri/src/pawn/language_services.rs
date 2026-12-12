use std::collections::HashSet;

use crate::diagnostics::{SourcePosition, SourceRange};

use super::analysis::PawnAnalysisResult;
use super::ast::{Declaration, FunctionPrototype};
use super::include_index::IndexedPawnSymbol;
use super::symbols::{ScopeId, Symbol, SymbolId, SymbolKind};

// ============================================================================
// PUBLIC MODELS
// ============================================================================

/// Символ, отображаемый в дереве структуры документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnDocumentSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub detail: Option<String>,
    pub range: SourceRange,
    pub selection_range: SourceRange,
}

/// Место объявления символа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnDefinitionLocation {
    pub name: String,
    pub uri: String,
    pub range: SourceRange,
    pub kind: Option<SymbolKind>,
    pub is_external: bool,
}

/// Место использования символа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnReferenceLocation {
    pub uri: String,
    pub range: SourceRange,
    pub is_declaration: bool,
    pub is_external: bool,
}

/// Информация для Hover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnHoverInfo {
    pub name: String,
    pub contents: String,
    pub range: SourceRange,
    pub definition: Option<PawnDefinitionLocation>,
}

/// Категория элемента автодополнения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawnCompletionKind {
    Variable,
    Constant,
    Function,
    Native,
    Forward,
    Parameter,
    Enum,
    EnumMember,
    Macro,
    Label,
}

/// Элемент автодополнения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnCompletionItem {
    pub label: String,
    pub kind: PawnCompletionKind,
    pub detail: Option<String>,
    pub insert_text: String,
    pub is_external: bool,
}

// ============================================================================
// DOCUMENT SYMBOLS
// ============================================================================

impl PawnAnalysisResult {
    /// Возвращает символы текущего документа.
    ///
    /// В результат входят только символы локального документа.
    /// Внешние include-файлы не смешиваются с его структурой.
    pub fn document_symbols(&self) -> Vec<PawnDocumentSymbol> {
        let mut result = Vec::new();

        for symbol in self.symbols.table.symbols() {
            let Some(declaration_range) = symbol.declaration_range() else {
                continue;
            };

            let selection_range = symbol.definition.unwrap_or(declaration_range);

            let detail = self.local_symbol_detail(symbol);

            result.push(PawnDocumentSymbol {
                name: symbol.name.clone(),
                kind: symbol.kind,
                detail,
                range: selection_range,
                selection_range: declaration_range,
            });
        }

        result.sort_by(|left, right| {
            left.range
                .start
                .cmp(&right.range.start)
                .then_with(|| left.name.cmp(&right.name))
        });

        result
    }

    /// Возвращает символ документа по имени.
    pub fn document_symbol(&self, name: &str) -> Option<PawnDocumentSymbol> {
        self.document_symbols()
            .into_iter()
            .find(|symbol| symbol.name == name)
    }
}

// ============================================================================
// GO TO DEFINITION
// ============================================================================

impl PawnAnalysisResult {
    /// Ищет определение символа в позиции курсора.
    ///
    /// Поддерживает:
    /// - объявления локальных символов;
    /// - ссылки на локальные символы;
    /// - объявления функций;
    /// - внешние символы из Include Index;
    /// - макросы из include-файлов.
    pub fn definition_at(&self, position: SourcePosition) -> Option<PawnDefinitionLocation> {
        if let Some(symbol) = self.local_symbol_at(position) {
            return Some(self.local_definition(symbol));
        }

        if let Some(resolution) = self
            .semantic
            .external_resolutions
            .iter()
            .find(|resolution| resolution.reference_range.contains(position))
        {
            return Some(PawnDefinitionLocation {
                name: resolution.name.clone(),
                uri: resolution.definition_uri.clone(),
                range: resolution.definition_range,
                kind: Some(resolution.kind),
                is_external: true,
            });
        }

        // Макросы не представлены обычными Symbol.
        if let Some(token) = self.lex.tokens.iter().find(|token| {
            token.kind == super::lexer::TokenKind::Identifier && token.range.contains(position)
        }) {
            if let Some(macro_decl) = self.includes.lookup_macro(&token.lexeme) {
                return Some(PawnDefinitionLocation {
                    name: macro_decl.name.clone(),
                    uri: macro_decl.source_file.to_string_lossy().to_string(),
                    range: macro_decl.range,
                    kind: None,
                    is_external: true,
                });
            }
        }

        None
    }


    /// Ищет локальный символ по позиции объявления или ссылки.
    ///
    /// Важно:
    /// Диапазоны объявлений функций могут охватывать всё тело функции.
    /// Поэтому нельзя считать любой курсор внутри такого диапазона
    /// курсором на имени объявленного символа.
    ///
    /// Сначала проверяем точные диапазоны ссылок из Symbol Table.
    /// Затем проверяем, находится ли курсор непосредственно на
    /// идентификаторе объявления и совпадает ли его имя с символом.
    fn local_symbol_at(&self, position: SourcePosition) -> Option<&Symbol> {
        // 1. Сначала проверяем ссылки на локальные символы.
        //
        // Это также важно для рекурсивных вызовов функций:
        // ссылка должна иметь приоритет над диапазоном объявления.
        for reference in self.symbols.table.references() {
            if !reference.range.contains(position) {
                continue;
            }

            if let Some(symbol_id) = reference.resolved {
                if let Some(symbol) = self.symbols.table.symbol(symbol_id) {
                    return Some(symbol);
                }
            }
        }

        // 2. Получаем идентификатор непосредственно под курсором.
        //
        // Не используем диапазон объявления как область поиска курсора:
        // он может включать тело функции и вложенные выражения.
        let token = self.lex.tokens.iter().find(|token| {
            token.kind == super::lexer::TokenKind::Identifier
                && token.range.contains(position)
        })?;

        // 3. Ищем символ только по совпадающему имени и диапазону
        // его объявления.
        //
        // Проверяем начало токена, чтобы удостовериться, что сам
        // идентификатор находится внутри диапазона объявления.
        self.symbols.table.symbols().iter().find(|symbol| {
            if symbol.name != token.lexeme {
                return false;
            }

            let token_start = token.range.start;

            let is_declaration = symbol
                .declarations
                .iter()
                .any(|range| range.contains(token_start));

            let is_definition = symbol
                .definition
                .is_some_and(|range| range.contains(token_start));

            is_declaration || is_definition
        })
    }


    fn local_definition(&self, symbol: &Symbol) -> PawnDefinitionLocation {
        PawnDefinitionLocation {
            name: symbol.name.clone(),
            uri: self.uri.clone(),
            range: symbol
                .definition
                .or_else(|| symbol.declaration_range())
                .unwrap_or_else(|| SourceRange::empty(SourcePosition::zero())),
            kind: Some(symbol.kind),
            is_external: false,
        }
    }
}

// ============================================================================
// FIND REFERENCES
// ============================================================================

impl PawnAnalysisResult {
    /// Ищет все использования символа в текущем документе.
    ///
    /// Для внешнего символа ищет ссылки, разрешённые через Include Index.
    ///
    /// Если include-файлы сами используют этот символ, их ссылки
    /// пока не включаются: для этого потребуется Workspace Index.
    pub fn references_at(
        &self,
        position: SourcePosition,
        include_declaration: bool,
    ) -> Vec<PawnReferenceLocation> {
        if let Some(symbol) = self.local_symbol_at(position) {
            return self.local_references(symbol, include_declaration);
        }

        if let Some(resolution) = self
            .semantic
            .external_resolutions
            .iter()
            .find(|resolution| resolution.reference_range.contains(position))
        {
            return self.external_references(
                &resolution.name,
                &resolution.definition_uri,
                resolution.definition_range,
                include_declaration,
            );
        }

        Vec::new()
    }

    fn local_references(
        &self,
        symbol: &Symbol,
        include_declaration: bool,
    ) -> Vec<PawnReferenceLocation> {
        let mut result = Vec::new();

        if include_declaration {
            for range in &symbol.declarations {
                result.push(PawnReferenceLocation {
                    uri: self.uri.clone(),
                    range: *range,
                    is_declaration: true,
                    is_external: false,
                });
            }
        }

        for reference in self.symbols.table.references_to(symbol.id) {
            result.push(PawnReferenceLocation {
                uri: self.uri.clone(),
                range: reference.range,
                is_declaration: false,
                is_external: false,
            });
        }

        sort_references(&mut result);

        result
    }

    fn external_references(
        &self,
        name: &str,
        definition_uri: &str,
        definition_range: SourceRange,
        include_declaration: bool,
    ) -> Vec<PawnReferenceLocation> {
        let mut result = Vec::new();

        if include_declaration {
            result.push(PawnReferenceLocation {
                uri: definition_uri.to_string(),
                range: definition_range,
                is_declaration: true,
                is_external: true,
            });
        }

        for resolution in &self.semantic.external_resolutions {
            if resolution.name != name
                || resolution.definition_uri != definition_uri
                || resolution.definition_range != definition_range
            {
                continue;
            }

            result.push(PawnReferenceLocation {
                uri: self.uri.clone(),
                range: resolution.reference_range,
                is_declaration: false,
                is_external: false,
            });
        }

        sort_references(&mut result);

        result
    }
}

fn sort_references(references: &mut Vec<PawnReferenceLocation>) {
    references.sort_by(|left, right| {
        left.uri
            .cmp(&right.uri)
            .then_with(|| left.range.start.cmp(&right.range.start))
    });

    references.dedup_by(|left, right| left.uri == right.uri && left.range == right.range);
}

// ============================================================================
// HOVER
// ============================================================================

impl PawnAnalysisResult {
    /// Возвращает информацию о символе под курсором.
    pub fn hover_at(&self, position: SourcePosition) -> Option<PawnHoverInfo> {
        if let Some(symbol) = self.local_symbol_at(position) {
            let definition = self.local_definition(symbol);

            return Some(PawnHoverInfo {
                name: symbol.name.clone(),
                contents: self
                    .local_symbol_detail(symbol)
                    .unwrap_or_else(|| format_symbol_kind(symbol.kind)),
                range: self.symbol_range(symbol),
                definition: Some(definition),
            });
        }

        if let Some(resolution) = self
            .semantic
            .external_resolutions
            .iter()
            .find(|resolution| resolution.reference_range.contains(position))
        {
            let symbol = self
                .includes
                .find_external_symbols(&resolution.name)
                .find(|(_, symbol)| {
                    symbol.source_file.to_string_lossy() == resolution.definition_uri
                        && symbol.range == resolution.definition_range
                })
                .map(|(_, symbol)| symbol);

            let contents = symbol
                .map(format_indexed_symbol)
                .unwrap_or_else(|| format_symbol_kind(resolution.kind));

            let definition = PawnDefinitionLocation {
                name: resolution.name.clone(),
                uri: resolution.definition_uri.clone(),
                range: resolution.definition_range,
                kind: Some(resolution.kind),
                is_external: true,
            };

            return Some(PawnHoverInfo {
                name: resolution.name.clone(),
                contents,
                range: resolution.reference_range,
                definition: Some(definition),
            });
        }

        // Hover для #define.
        let token = self.lex.tokens.iter().find(|token| {
            token.kind == super::lexer::TokenKind::Identifier && token.range.contains(position)
        })?;

        let macro_decl = self.includes.lookup_macro(&token.lexeme)?;

        Some(PawnHoverInfo {
            name: macro_decl.name.clone(),
            contents: format!(
                "#define {}{} {}",
                macro_decl.name,
                macro_decl
                    .parameters
                    .as_ref()
                    .map(|parameters| format!("({parameters})"))
                    .unwrap_or_default(),
                macro_decl.value
            ),
            range: token.range,
            definition: Some(PawnDefinitionLocation {
                name: macro_decl.name.clone(),
                uri: macro_decl.source_file.to_string_lossy().to_string(),
                range: macro_decl.range,
                kind: None,
                is_external: true,
            }),
        })
    }

    fn symbol_range(&self, symbol: &Symbol) -> SourceRange {
        symbol
            .definition
            .or_else(|| symbol.declaration_range())
            .unwrap_or_else(|| SourceRange::empty(SourcePosition::zero()))
    }

    fn local_symbol_detail(&self, symbol: &Symbol) -> Option<String> {
        let signature = self.local_function_signature(&symbol.name);

        if let Some(signature) = signature {
            return Some(signature);
        }

        let mut parts = vec![format_symbol_kind(symbol.kind)];

        if let Some(tag) = &symbol.tag {
            parts.push(format!("tag: {tag}"));
        }

        if symbol.dimensions > 0 {
            parts.push(format!("array dimensions: {}", symbol.dimensions));
        }

        if symbol.modifiers.is_const {
            parts.push("const".to_string());
        }

        if symbol.modifiers.is_public {
            parts.push("public".to_string());
        }

        if symbol.modifiers.is_static {
            parts.push("static".to_string());
        }

        if symbol.modifiers.is_stock {
            parts.push("stock".to_string());
        }

        Some(parts.join(" · "))
    }

    fn local_function_signature(&self, name: &str) -> Option<String> {
        for declaration in &self.parse.program.declarations {
            let prototype = match declaration {
                Declaration::Function(function) => Some(&function.prototype),
                Declaration::Prototype(prototype) => Some(&prototype.prototype),
                Declaration::Variable(_) | Declaration::Enum(_) => None,
            }?;

            if prototype.name == name {
                return Some(format_prototype(prototype));
            }
        }

        None
    }
}

// ============================================================================
// COMPLETION
// ============================================================================

impl PawnAnalysisResult {
    /// Возвращает доступные элементы автодополнения в позиции курсора.
    ///
    /// Учитывает:
    /// - локальные переменные;
    /// - параметры;
    /// - глобальные символы;
    /// - родительские Scope;
    /// - внешние символы из Include Index;
    /// - макросы.
    pub fn completions_at(
        &self,
        position: SourcePosition,
        prefix: Option<&str>,
    ) -> Vec<PawnCompletionItem> {
        let mut result = Vec::new();
        let mut names = HashSet::new();

        let scope_id = self.scope_at(position);

        // ------------------------------------------------------------
        // 1. Локальные и глобальные символы с учётом Scope.
        // ------------------------------------------------------------

        let mut current_scope = Some(scope_id);

        while let Some(scope_id) = current_scope {
            if let Some(scope) = self.symbols.table.scope(scope_id) {
                for symbol_id in scope.symbols.values() {
                    let Some(symbol) = self.symbols.table.symbol(*symbol_id) else {
                        continue;
                    };

                    if !names.insert(symbol.name.clone()) {
                        continue;
                    }

                    result.push(completion_from_local(symbol, self));
                }

                current_scope = scope.parent;
            } else {
                break;
            }
        }

        // ------------------------------------------------------------
        // 2. Внешние символы из Include Index.
        // ------------------------------------------------------------

        for file in &self.includes.files {
            if file.is_root {
                continue;
            }

            for symbol in &file.symbols {
                if !names.insert(symbol.name.clone()) {
                    continue;
                }

                result.push(completion_from_external(symbol));
            }

            // --------------------------------------------------------
            // 3. Макросы.
            // --------------------------------------------------------

            for macro_decl in &file.macros {
                if !names.insert(macro_decl.name.clone()) {
                    continue;
                }

                result.push(PawnCompletionItem {
                    label: macro_decl.name.clone(),
                    kind: PawnCompletionKind::Macro,
                    detail: Some(format!("#define {}", macro_decl.value)),
                    insert_text: macro_decl.name.clone(),
                    is_external: true,
                });
            }
        }

        // ------------------------------------------------------------
        // 4. Prefix filtering.
        // ------------------------------------------------------------

        if let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty()) {
            result.retain(|item| item.label.starts_with(prefix));
        }

        result.sort_by(|left, right| {
            left.label
                .cmp(&right.label)
                .then_with(|| left.is_external.cmp(&right.is_external))
        });

        result
    }

    /// Определяет наиболее вложенный Scope в позиции курсора.
    fn scope_at(&self, position: SourcePosition) -> ScopeId {
        self.symbols
            .table
            .scopes()
            .iter()
            .filter(|scope| {
                scope.kind != super::symbols::ScopeKind::Global && scope.range.contains(position)
            })
            .max_by(|left, right| {
                left.range
                    .start
                    .cmp(&right.range.start)
                    .then_with(|| right.range.end.cmp(&left.range.end))
            })
            .map(|scope| scope.id)
            .unwrap_or_else(|| self.symbols.table.root_scope())
    }
}

// ============================================================================
// FORMATTING
// ============================================================================

fn format_symbol_kind(kind: SymbolKind) -> String {
    match kind {
        SymbolKind::Variable => "Pawn variable".to_string(),
        SymbolKind::Constant => "Pawn constant".to_string(),
        SymbolKind::Function => "Pawn function".to_string(),
        SymbolKind::Native => "Pawn native function".to_string(),
        SymbolKind::Forward => "Pawn forward declaration".to_string(),
        SymbolKind::Parameter => "Pawn parameter".to_string(),
        SymbolKind::Enum => "Pawn enum".to_string(),
        SymbolKind::EnumMember => "Pawn enum member".to_string(),
        SymbolKind::Label => "Pawn label".to_string(),
    }
}

fn format_prototype(prototype: &FunctionPrototype) -> String {
    let mut result = String::new();

    for modifier in &prototype.modifiers {
        result.push_str(match modifier {
            super::ast::FunctionModifier::Public => "public ",
            super::ast::FunctionModifier::Static => "static ",
            super::ast::FunctionModifier::Stock => "stock ",
            super::ast::FunctionModifier::Native => "native ",
            super::ast::FunctionModifier::Forward => "forward ",
        });
    }

    if let Some(tag) = &prototype.return_tag {
        result.push_str(tag);
        result.push(':');
    }

    result.push_str(&prototype.name);
    result.push('(');

    for (index, parameter) in prototype.parameters.iter().enumerate() {
        if index > 0 {
            result.push_str(", ");
        }

        if parameter.is_const {
            result.push_str("const ");
        }

        if let Some(tag) = &parameter.tag {
            result.push_str(tag);
            result.push(':');
        }

        if parameter.is_reference {
            result.push('&');
        }

        result.push_str(&parameter.name);

        for _ in &parameter.dimensions {
            result.push_str("[]");
        }

        if parameter.is_variadic {
            result.push_str("...");
        }

        if parameter.default_value.is_some() {
            result.push_str(" = ...");
        }
    }

    result.push(')');

    result
}

fn format_indexed_symbol(symbol: &IndexedPawnSymbol) -> String {
    if matches!(
        symbol.kind,
        SymbolKind::Function | SymbolKind::Native | SymbolKind::Forward
    ) {
        let mut result = String::new();

        if let Some(tag) = &symbol.tag {
            result.push_str(tag);
            result.push(':');
        }

        result.push_str(&symbol.name);
        result.push('(');

        for (index, parameter) in symbol.parameters.iter().enumerate() {
            if index > 0 {
                result.push_str(", ");
            }

            if parameter.is_const {
                result.push_str("const ");
            }

            if let Some(tag) = &parameter.tag {
                result.push_str(tag);
                result.push(':');
            }

            if parameter.is_reference {
                result.push('&');
            }

            result.push_str(&parameter.name);

            for _ in 0..parameter.dimensions {
                result.push_str("[]");
            }

            if parameter.is_variadic {
                result.push_str("...");
            }

            if parameter.has_default {
                result.push_str(" = ...");
            }
        }

        result.push(')');

        return result;
    }

    let mut result = format!("{} {}", format_symbol_kind(symbol.kind), symbol.name);

    if let Some(tag) = &symbol.tag {
        result.push_str(&format!(" · tag: {tag}"));
    }

    if symbol.dimensions > 0 {
        result.push_str(&format!(" · dimensions: {}", symbol.dimensions));
    }

    result
}

fn completion_kind(kind: SymbolKind) -> PawnCompletionKind {
    match kind {
        SymbolKind::Variable => PawnCompletionKind::Variable,
        SymbolKind::Constant => PawnCompletionKind::Constant,
        SymbolKind::Function => PawnCompletionKind::Function,
        SymbolKind::Native => PawnCompletionKind::Native,
        SymbolKind::Forward => PawnCompletionKind::Forward,
        SymbolKind::Parameter => PawnCompletionKind::Parameter,
        SymbolKind::Enum => PawnCompletionKind::Enum,
        SymbolKind::EnumMember => PawnCompletionKind::EnumMember,
        SymbolKind::Label => PawnCompletionKind::Label,
    }
}

fn completion_from_local(symbol: &Symbol, analysis: &PawnAnalysisResult) -> PawnCompletionItem {
    let detail = analysis.local_function_signature(&symbol.name).or_else(|| {
        let mut parts = vec![format_symbol_kind(symbol.kind)];

        if let Some(tag) = &symbol.tag {
            parts.push(format!("tag: {tag}"));
        }

        if symbol.dimensions > 0 {
            parts.push(format!("dimensions: {}", symbol.dimensions));
        }

        Some(parts.join(" · "))
    });

    PawnCompletionItem {
        label: symbol.name.clone(),
        kind: completion_kind(symbol.kind),
        detail,
        insert_text: symbol.name.clone(),
        is_external: false,
    }
}

fn completion_from_external(symbol: &IndexedPawnSymbol) -> PawnCompletionItem {
    PawnCompletionItem {
        label: symbol.name.clone(),
        kind: completion_kind(symbol.kind),
        detail: Some(format_indexed_symbol(symbol)),
        insert_text: symbol.name.clone(),
        is_external: true,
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

    use crate::diagnostics::SourcePosition;
    use crate::pawn::{
        IncludeIndexOptions, PawnAnalysisOptions, PawnAnalysisSession, SemanticAnalysisOptions,
    };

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
                "samp_engine_language_services_{}_{}_{}",
                std::process::id(),
                timestamp,
                id
            ));

            fs::create_dir_all(root.join("include")).unwrap();

            Self { root }
        }

        fn include_dir(&self) -> PathBuf {
            self.root.join("include")
        }

        fn root_file(&self) -> PathBuf {
            self.root.join("main.pwn")
        }

        fn uri(&self) -> String {
            self.root_file().to_string_lossy().to_string()
        }

        fn write_include(&self, source: &str) {
            fs::write(self.include_dir().join("api.inc"), source).unwrap();
        }

        fn options(&self) -> PawnAnalysisOptions {
            PawnAnalysisOptions {
                include_index: IncludeIndexOptions {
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

    fn analyze<'a>(
        project: &TestProject,
        session: &'a mut PawnAnalysisSession,
        source: &str,
    ) -> crate::pawn::PawnAnalysisResult {
        session.analyze(source, project.uri(), project.root_file())
    }

    fn position(line: u32, character: u32) -> SourcePosition {
        SourcePosition::new(line, character)
    }

    // ------------------------------------------------------------------------
    // DOCUMENT SYMBOLS
    // ------------------------------------------------------------------------

    #[test]
    fn returns_document_symbols() {
        let project = TestProject::new();

        let source = r#"
            new globalHealth = 100;
            const MAX_PLAYERS = 100;

            public OnGameModeInit()
            {
                new localValue = 10;
                return 1;
            }
        "#;

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let symbols = result.document_symbols();

        assert!(symbols.iter().any(|symbol| symbol.name == "globalHealth"));
        assert!(symbols.iter().any(|symbol| symbol.name == "MAX_PLAYERS"));
        assert!(symbols.iter().any(|symbol| symbol.name == "OnGameModeInit"));
        assert!(symbols.iter().any(|symbol| symbol.name == "localValue"));
    }

    #[test]
    fn document_symbols_are_sorted_by_source_position() {
        let project = TestProject::new();

        let source = r#"
            new zebra;
            new alpha;
            new middle;
        "#;

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let symbols = result.document_symbols();

        let names: Vec<_> = symbols.iter().map(|symbol| symbol.name.as_str()).collect();

        let zebra = names.iter().position(|name| *name == "zebra").unwrap();
        let alpha = names.iter().position(|name| *name == "alpha").unwrap();
        let middle = names.iter().position(|name| *name == "middle").unwrap();

        assert!(zebra < alpha);
        assert!(alpha < middle);
    }

    // ------------------------------------------------------------------------
    // DEFINITION
    // ------------------------------------------------------------------------

    #[test]
    fn resolves_local_definition_from_reference() {
        let project = TestProject::new();

        let source =
            "new health = 100;\npublic OnGameModeInit()\n{\n    health = 50;\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        // health на второй строке.
        let definition = result.definition_at(position(3, 5)).unwrap();

        assert_eq!(definition.name, "health");
        assert!(!definition.is_external);
        assert_eq!(definition.uri, project.uri());
        assert_eq!(definition.range.start.line, 0);
    }

    #[test]
    fn resolves_external_definition_from_include() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native GivePlayerMoney(playerid, money);
            "#,
        );

        let source = "#include <api>\npublic OnGameModeInit()\n{\n    GivePlayerMoney(0, 100);\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let definition = result.definition_at(position(3, 8)).unwrap();

        assert_eq!(definition.name, "GivePlayerMoney");
        assert!(definition.is_external);
        assert!(definition.uri.ends_with("api.inc"));
    }

    // ------------------------------------------------------------------------
    // REFERENCES
    // ------------------------------------------------------------------------

    #[test]
    fn finds_local_references_and_declarations() {
        let project = TestProject::new();

        let source = "new health = 100;\npublic OnGameModeInit()\n{\n    health = 50;\n    health++;\n    return health;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let references = result.references_at(position(3, 5), true);

        assert_eq!(references.len(), 4);
        assert!(references.iter().any(|reference| reference.is_declaration));
        assert!(references.iter().any(|reference| !reference.is_declaration));
        assert!(references.iter().all(|reference| !reference.is_external));
    }

    #[test]
    fn finds_external_references() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native GivePlayerMoney(playerid, money);
            "#,
        );

        let source = "#include <api>\npublic OnGameModeInit()\n{\n    GivePlayerMoney(0, 100);\n    GivePlayerMoney(1, 200);\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let references = result.references_at(position(3, 8), true);

        assert_eq!(references.len(), 3);
        assert!(references.iter().any(|reference| reference.is_declaration));
        assert_eq!(
            references
                .iter()
                .filter(|reference| !reference.is_declaration)
                .count(),
            2
        );
    }

    // ------------------------------------------------------------------------
    // HOVER
    // ------------------------------------------------------------------------

    #[test]
    fn hover_returns_local_symbol_information() {
        let project = TestProject::new();

        let source =
            "new Float:health;\npublic OnGameModeInit()\n{\n    health = 50.0;\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let hover = result.hover_at(position(3, 5)).unwrap();

        assert_eq!(hover.name, "health");
        assert!(hover.contents.contains("Float"));
        assert!(hover.definition.is_some());
    }

    #[test]
    fn hover_returns_external_function_signature() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native GivePlayerMoney(playerid, money);
            "#,
        );

        let source = "#include <api>\npublic OnGameModeInit()\n{\n    GivePlayerMoney(0, 100);\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let hover = result.hover_at(position(3, 8)).unwrap();

        assert_eq!(hover.name, "GivePlayerMoney");
        assert!(hover.contents.contains("GivePlayerMoney"));
        assert!(hover.contents.contains("playerid"));
        assert!(hover.contents.contains("money"));
        assert!(hover.definition.unwrap().is_external);
    }

    // ------------------------------------------------------------------------
    // COMPLETION
    // ------------------------------------------------------------------------

    #[test]
    fn completion_returns_global_and_local_symbols() {
        let project = TestProject::new();

        let source = "new globalHealth;\npublic OnGameModeInit()\n{\n    new localHealth;\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let completions = result.completions_at(position(4, 4), None);

        assert!(completions.iter().any(|item| item.label == "globalHealth"));
        assert!(completions.iter().any(|item| item.label == "localHealth"));
        assert!(completions
            .iter()
            .any(|item| item.label == "OnGameModeInit"));
    }

    #[test]
    fn completion_includes_external_symbols_and_macros() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native GivePlayerMoney(playerid, money);
            #define MAX_PLAYERS 100
            "#,
        );

        let source = "#include <api>\npublic OnGameModeInit()\n{\n    return 1;\n}\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let completions = result.completions_at(position(3, 4), None);

        assert!(completions
            .iter()
            .any(|item| { item.label == "GivePlayerMoney" && item.is_external }));

        assert!(completions.iter().any(|item| {
            item.label == "MAX_PLAYERS" && item.kind == super::PawnCompletionKind::Macro
        }));
    }

    #[test]
    fn completion_filters_by_prefix() {
        let project = TestProject::new();

        let source = "new health;\nnew height;\nnew money;\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let completions = result.completions_at(position(0, 0), Some("he"));

        assert!(completions.iter().any(|item| item.label == "health"));
        assert!(completions.iter().any(|item| item.label == "height"));
        assert!(!completions.iter().any(|item| item.label == "money"));
    }

    #[test]
    fn completion_does_not_return_duplicate_names() {
        let project = TestProject::new();

        project.write_include(
            r#"
            native SharedName(value);
            "#,
        );

        let source = "#include <api>\nnew SharedName;\n";

        let mut session = PawnAnalysisSession::new(project.options());
        let result = analyze(&project, &mut session, source);

        let completions = result.completions_at(position(1, 0), None);

        assert_eq!(
            completions
                .iter()
                .filter(|item| item.label == "SharedName")
                .count(),
            1
        );
    }
}
