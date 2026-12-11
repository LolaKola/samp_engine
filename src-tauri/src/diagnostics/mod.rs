//! Общая модель диагностики Backend.
//!
//! Модуль не зависит от Tauri, UI, файловой системы
//! или конкретного языка программирования.
//!
//! Используется как единый формат ошибок и предупреждений
//! для Pawn Language Engine, Compiler, Visual Scripting,
//! Project, Workspace и Debugger.

mod diagnostic;
mod location;
mod severity;

pub use diagnostic::{
    Diagnostic, DiagnosticCode, DiagnosticSource, RelatedInformation, MAX_DIAGNOSTIC_CODE_LENGTH,
};

pub use location::{SourceLocation, SourcePosition, SourceRange};

pub use severity::DiagnosticSeverity;
