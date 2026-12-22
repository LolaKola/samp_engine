//! Pawn Language Engine.
//!
//! Здесь будет размещаться языковая инфраструктура Pawn:
//! - Lexer;
//! - Parser и AST;
//! - Symbol Table и Scope;
//! - Semantic Analysis;
//! - References и Diagnostics;
//! - Include Index;
//! - Unified Analysis Pipeline;
//! - Language Server features.
//!
//! Модуль не зависит от Tauri и Frontend.

pub mod analysis;
pub mod amx;
pub mod debugger;
pub mod ast;
pub mod include_index;
pub mod language_services;
pub mod lexer;
pub mod parser;
pub mod semantic;
pub mod symbols;
pub mod workspace;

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
    analyze_semantics, analyze_semantics_with_include_index,
    analyze_semantics_with_include_index_and_options, analyze_semantics_with_options,
    ExternalSymbolResolution, InferredPawnType, SemanticAnalysisOptions, SemanticAnalysisResult,
};

pub use include_index::{
    build_include_index, IncludeDependency, IncludeDirective, IncludeDirectiveKind,
    IncludeIndexCache, IncludeIndexOptions, IncludeIndexResult, IncludePathStyle,
    IncludeResolutionStatus, IndexedPawnFile, IndexedPawnMacro, IndexedPawnParameter,
    IndexedPawnSymbol,
};

pub use analysis::{
    analyze_pawn_document, PawnAnalysisOptions, PawnAnalysisResult, PawnAnalysisSession,
    PawnAnalysisStats,
};

pub use language_services::{
    PawnCompletionItem, PawnCompletionKind, PawnDefinitionLocation, PawnDocumentSymbol,
    PawnHoverInfo, PawnReferenceLocation,
};

pub use workspace::{
    scan_pawn_project, PawnProjectFile, PawnProjectIndexReport, PawnProjectIndexer,
    PawnProjectScanError, PawnProjectScanIssue, PawnProjectScanIssueKind, PawnProjectScanOptions,
    PawnProjectScanResult, PawnProjectWatcher, PawnWorkspaceIndex, WorkspaceDependencyGraph,
    WorkspaceDocument, WorkspaceDocumentKind, WorkspaceError, WorkspaceReference,
    WorkspaceReferenceIndex, WorkspaceReferenceLocation, WorkspaceSymbol, WorkspaceSymbolId,
    WorkspaceSymbolIndex, WorkspaceSymbolKind, WorkspaceSymbolLocation, WorkspaceUpdate,
};
