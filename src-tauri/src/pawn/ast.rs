//! Abstract Syntax Tree для языка Pawn.
//!
//! AST не зависит от Tauri, Frontend, файловой системы или Parser.
//! Узлы сохраняют SourceRange для Diagnostics, LSP и Source Mapping.

use crate::diagnostics::SourceRange;

// ============================================================================
// PROGRAM
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub declarations: Vec<Declaration>,
    pub range: SourceRange,
}

impl Program {
    pub fn new(declarations: Vec<Declaration>, range: SourceRange) -> Self {
        Self {
            declarations,
            range,
        }
    }
}

// ============================================================================
// DECLARATIONS
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declaration {
    Function(FunctionDeclaration),
    Prototype(FunctionPrototypeDeclaration),
    Variable(VariableDeclaration),
    Enum(EnumDeclaration),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionDeclaration {
    pub prototype: FunctionPrototype,
    pub body: BlockStatement,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionPrototypeDeclaration {
    pub kind: PrototypeKind,
    pub prototype: FunctionPrototype,
    pub range: SourceRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypeKind {
    Native,
    Forward,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionPrototype {
    pub modifiers: Vec<FunctionModifier>,
    pub return_tag: Option<String>,
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FunctionModifier {
    Public,
    Static,
    Stock,
    Native,
    Forward,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub tag: Option<String>,
    pub is_const: bool,
    pub is_reference: bool,
    pub is_variadic: bool,
    pub dimensions: Vec<Option<Expression>>,
    pub default_value: Option<Expression>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableDeclaration {
    pub is_const: bool,
    pub modifiers: Vec<FunctionModifier>,
    pub tag: Option<String>,
    pub declarators: Vec<VariableDeclarator>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableDeclarator {
    pub name: String,
    pub dimensions: Vec<Option<Expression>>,
    pub initializer: Option<Expression>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDeclaration {
    pub name: Option<String>,
    pub entries: Vec<EnumEntry>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumEntry {
    pub name: String,
    pub value: Option<Expression>,
    pub range: SourceRange,
}

// ============================================================================
// STATEMENTS
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockStatement {
    pub statements: Vec<Statement>,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub kind: StatementKind,
    pub range: SourceRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatementKind {
    Block(BlockStatement),

    Variable(VariableDeclaration),

    If {
        condition: Expression,
        then_branch: Box<Statement>,
        else_branch: Option<Box<Statement>>,
    },

    While {
        condition: Expression,
        body: Box<Statement>,
    },

    DoWhile {
        body: Box<Statement>,
        condition: Expression,
    },

    For {
        initializer: Option<ForInitializer>,
        condition: Option<Expression>,
        increment: Option<Expression>,
        body: Box<Statement>,
    },

    Switch {
        expression: Expression,
        cases: Vec<SwitchCase>,
    },

    Return(Option<Expression>),

    Break,

    Continue,

    Goto(String),

    Label {
        name: String,
        statement: Option<Box<Statement>>,
    },

    Expression(Expression),

    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForInitializer {
    Variable(VariableDeclaration),
    Expression(Expression),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchCase {
    /// None означает default.
    pub value: Option<Expression>,
    pub statements: Vec<Statement>,
    pub range: SourceRange,
}

// ============================================================================
// EXPRESSIONS
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expression {
    pub kind: ExpressionKind,
    pub range: SourceRange,
}

impl Expression {
    pub fn new(kind: ExpressionKind, range: SourceRange) -> Self {
        Self { kind, range }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpressionKind {
    Identifier(String),

    Literal {
        kind: LiteralKind,
        value: String,
    },

    Boolean(bool),

    Unary {
        operator: UnaryOperator,
        operand: Box<Expression>,
    },

    Binary {
        operator: BinaryOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },

    Assignment {
        operator: AssignmentOperator,
        target: Box<Expression>,
        value: Box<Expression>,
    },

    Conditional {
        condition: Box<Expression>,
        then_value: Box<Expression>,
        else_value: Box<Expression>,
    },

    Call {
        callee: Box<Expression>,
        arguments: Vec<Expression>,
    },

    Index {
        target: Box<Expression>,
        index: Box<Expression>,
    },

    Member {
        target: Box<Expression>,
        member: String,
        pointer_access: bool,
    },

    Postfix {
        operator: PostfixOperator,
        operand: Box<Expression>,
    },

    TagCast {
        tag: String,
        expression: Box<Expression>,
    },

    ArrayInitializer(Vec<Expression>),

    Intrinsic {
        name: String,
        operand: Box<Expression>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiteralKind {
    Integer,
    Float,
    String,
    Character,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOperator {
    Plus,
    Minus,
    LogicalNot,
    BitwiseNot,
    AddressOf,
    PrefixIncrement,
    PrefixDecrement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostfixOperator {
    Increment,
    Decrement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,

    Equal,
    NotEqual,

    Less,
    LessEqual,
    Greater,
    GreaterEqual,

    LogicalAnd,
    LogicalOr,

    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,

    ShiftLeft,
    ShiftRight,
    ShiftRightUnsigned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignmentOperator {
    Assign,
    AddAssign,
    SubtractAssign,
    MultiplyAssign,
    DivideAssign,
    ModuloAssign,

    BitwiseAndAssign,
    BitwiseOrAssign,
    BitwiseXorAssign,

    ShiftLeftAssign,
    ShiftRightAssign,
    ShiftRightUnsignedAssign,
}
