//! Pawn Language Engine.
//!
//! Здесь будет размещаться языковая инфраструктура Pawn:
//! - Lexer;
//! - Parser и AST;
//! - Symbol Table и Scope;
//! - Semantic Analysis;
//! - References и Diagnostics;
//! - Include Index;
//! - Language Server features.
//!
//! Модуль не зависит от Tauri и Frontend.

pub mod ast;
pub mod lexer;
pub mod parser;
pub mod semantic;
pub mod symbols;
pub mod include_index;

pub use lexer::{
    lex, LexResult, Lexer, OperatorKind, PawnKeyword, PreprocessorDirective, PunctuationKind,
    Token, TokenKind,
};

pub use parser::{parse, parse_source, ParseResult, Parser};

pub use symbols::{
    build_symbol_table, Scope, ScopeId, ScopeKind, Symbol, SymbolId, SymbolKind, SymbolModifiers,
    SymbolReference, SymbolTable, SymbolTableBuildResult,
};

pub use semantic::{
    analyze_semantics, analyze_semantics_with_options, InferredPawnType, SemanticAnalysisOptions,
    SemanticAnalysisResult,
};

pub use include_index::{
    build_include_index,
    IncludeDependency,
    IncludeDirective,
    IncludeDirectiveKind,
    IncludeIndexCache,
    IncludeIndexOptions,
    IncludeIndexResult,
    IncludePathStyle,
    IncludeResolutionStatus,
    IndexedPawnFile,
    IndexedPawnMacro,
    IndexedPawnParameter,
    IndexedPawnSymbol,
};