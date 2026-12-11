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

pub use lexer::{
    lex, LexResult, Lexer, OperatorKind, PawnKeyword, PreprocessorDirective, PunctuationKind,
    Token, TokenKind,
};

pub use parser::{parse, parse_source, ParseResult, Parser};
