use std::collections::BTreeMap;

use crate::visual::model::{PinDirection, PinType, VisualNode};

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OperationId {
    pub graph_id: String,
    pub node_id: String,
    pub ordinal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrType {
    Execution,
    Boolean,
    Integer,
    Float,
    String,
    Vector3,
    Vector2,
}

impl From<PinType> for IrType {
    fn from(value: PinType) -> Self {
        match value {
            PinType::Exec => Self::Execution,
            PinType::Boolean => Self::Boolean,
            PinType::Integer => Self::Integer,
            PinType::Float => Self::Float,
            PinType::String => Self::String,
            PinType::Vector => Self::Vector3,
            PinType::Vector2d => Self::Vector2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrPinDirection {
    Input,
    Output,
}

impl From<PinDirection> for IrPinDirection {
    fn from(value: PinDirection) -> Self {
        match value {
            PinDirection::Input => Self::Input,
            PinDirection::Output => Self::Output,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithmeticOperation {
    Add,
    Subtract,
    Multiply,
    Divide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComparisonOperation {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrOpcode {
    Event {
        kind: String,
    },

    Entry,
    Return,
    Branch,
    Sequence,

    NativeCall {
        symbol: String,
    },

    FunctionCall {
        function_id: Option<String>,
        symbol: String,
    },

    Print,
    SendClientMessage,
    SetPlayerPosition,
    GetPlayerName,

    GetVariable,
    SetVariable,

    Arithmetic(ArithmeticOperation),
    Compare(ComparisonOperation),

    MakeVector3,
    BreakVector3,
    MakeVector2,
    BreakVector2,

    Delay,

    /// Узел пока не имеет реализации в Pawn Backend.
    ///
    /// Мы сохраняем его тип и не теряем информацию.
    /// Backend сможет выдать точную диагностику.
    Custom {
        kind: String,
    },
}

impl IrOpcode {
    pub fn from_visual_node(node: &VisualNode) -> Self {
        match node.kind.as_str() {
            kind if kind.starts_with("event_") => Self::Event {
                kind: kind.to_string(),
            },

            "entry" => Self::Entry,
            "return" => Self::Return,
            "branch" => Self::Branch,
            "sequence" => Self::Sequence,

            "call" if node.subtitle.as_deref() == Some("native") => Self::NativeCall {
                symbol: node.title.clone(),
            },

            "call" => Self::FunctionCall {
                function_id: node.function_id.clone(),
                symbol: node.title.clone(),
            },

            "print" => Self::Print,
            "send_message" => Self::SendClientMessage,
            "set_pos" => Self::SetPlayerPosition,
            "get_name" => Self::GetPlayerName,

            "var_get" => Self::GetVariable,
            "var_set" => Self::SetVariable,

            "add_int" | "add_float" => Self::Arithmetic(ArithmeticOperation::Add),

            "sub_int" => Self::Arithmetic(ArithmeticOperation::Subtract),

            "mul_int" => Self::Arithmetic(ArithmeticOperation::Multiply),

            "div_int" => Self::Arithmetic(ArithmeticOperation::Divide),

            "eq_int" => Self::Compare(ComparisonOperation::Equal),

            "neq_int" => Self::Compare(ComparisonOperation::NotEqual),

            "lt_int" => Self::Compare(ComparisonOperation::Less),

            "lte_int" => Self::Compare(ComparisonOperation::LessOrEqual),

            "gt_int" => Self::Compare(ComparisonOperation::Greater),

            "gte_int" => Self::Compare(ComparisonOperation::GreaterOrEqual),

            "make_vector" => Self::MakeVector3,
            "break_vector" => Self::BreakVector3,

            "make_vector2d" => Self::MakeVector2,
            "break_vector2d" => Self::BreakVector2,

            "delay" => Self::Delay,

            kind => Self::Custom {
                kind: kind.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrPin {
    pub id: String,
    pub name: String,
    pub data_type: IrType,
    pub direction: IrPinDirection,
}


/// Источник значения входного Data Pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrDataInputSource {
    /// Значение приходит от другого узла.
    Connection {
        source_node_id: String,
        source_pin_id: String,
    },

    /// Значение задано непосредственно в Visual Graph.
    Literal {
        value: String,
    },

    /// Вход пока не подключён и не имеет значения по умолчанию.
    Unbound,
}

/// Типизированный входной операнд операции.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrDataInput {
    pub target_pin_id: String,
    pub data_type: IrType,
    pub source: IrDataInputSource,
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IrEdgeKind {
    Execution,
    Data,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrEdge {
    pub id: String,
    pub from_node: String,
    pub from_pin: String,
    pub to_node: String,
    pub to_pin: String,
    pub kind: IrEdgeKind,
}


#[derive(Debug, Clone, PartialEq)]
pub struct IrOperation {
    pub id: OperationId,
    pub source_node_id: String,
    pub opcode: IrOpcode,
    pub title: String,

    pub pins: Vec<IrPin>,

    /// Типизированные источники значений входных Data Pins.
    pub data_inputs: Vec<IrDataInput>,

    pub pin_values: BTreeMap<String, String>,

    pub variable_id: Option<String>,
    pub function_id: Option<String>,
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrGraphKind {
    Event,
    Function { function_id: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct IrGraph {
    pub id: String,
    pub kind: IrGraphKind,
    pub operations: Vec<IrOperation>,
    pub edges: Vec<IrEdge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrVariableScope {
    Global,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrVariable {
    pub id: String,
    pub name: String,
    pub data_type: IrType,
    pub scope: IrVariableScope,
    pub owner_function_id: Option<String>,
    pub default_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrFunction {
    pub id: String,
    pub name: String,
    pub inputs: Vec<IrPin>,
    pub outputs: Vec<IrPin>,
    pub local_variables: Vec<IrVariable>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VisualIr {
    pub source_version: u32,
    pub project_id: Option<String>,
    pub project_name: String,

    pub globals: Vec<IrVariable>,
    pub functions: Vec<IrFunction>,
    pub graphs: Vec<IrGraph>,
}
