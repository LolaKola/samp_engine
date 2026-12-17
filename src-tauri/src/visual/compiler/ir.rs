use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::visual::model::{PinContainerKind, PinDirection, PinType, VisualNode};

/// Уникальная идентичность операции Visual IR.
///
/// OperationId используется для:
/// - идентификации операции в IR;
/// - связывания SourceMap;
/// - трассировки сгенерированного Pawn-кода;
/// - передачи mapping-информации через Tauri.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    Rotator,
    Transform,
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
            PinType::Rotator => Self::Rotator,
            PinType::Transform => Self::Transform,
            // Lowering ниже заменяет Wildcard типом подключённого Output.
            PinType::Wildcard => Self::String,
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

/// Логические операции Blueprint Boolean Nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogicOperation {
    And,
    Or,
    Not,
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
    /// Индексный цикл с включительной границей Last Index.
    ForLoop,

    NativeCall {
        symbol: String,
    },

    /// Вызов обычной Pawn-функции из внешнего .inc.
    ///
    /// В отличие от FunctionCall, внешняя функция не имеет
    /// Function ID внутри VisualProject.
    ExternalFunctionCall {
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

    /// Добавляет scalar/string элемент в bounded Blueprint Array.
    ArrayAdd,
    /// Удаляет элемент по логическому индексу.
    ArrayRemoveAt,
    /// Сбрасывает runtime length без очистки физического хранилища.
    ArrayClear,
    /// Возвращает текущую логическую длину bounded Array.
    ArrayLength,
    /// Проверяет индекс относительно текущей логической длины.
    ArrayIsValidIndex,
    /// Ищет scalar/string значение в логической части массива.
    ArrayContains,
    /// Читает scalar/string элемент по логическому индексу.
    ArrayGet,
    /// Записывает scalar/string элемент по логическому индексу.
    ArraySet,
    /// Добавляет scalar/string значение, только если его ещё нет.
    ArrayAddUnique,
    /// Возвращает случайный логический индекс или -1 для пустого массива.
    ArrayRandomIndex,
    /// Вставляет элемент по индексу с безопасным сдвигом.
    ArrayInsert,
    /// Меняет местами два логических элемента.
    ArraySwap,
    /// Разворачивает логическую часть массива.
    ArrayReverse,
    /// Возвращает индекс первого совпадения или -1.
    ArrayFindIndex,
    /// Удаляет первое совпадение значения.
    ArrayRemoveValue,
    /// Перемешивает логическую часть массива алгоритмом Fisher–Yates.
    ArrayShuffle,
    /// Обходит bounded Array с Loop Body / Completed и data outputs.
    ArrayForEach,
    /// Array For Each с отдельным Break Exec Input.
    ArrayForEachWithBreak,
    /// Немедленно завершает ближайший активный цикл.
    LoopBreak,
    /// Переходит к следующей итерации ближайшего активного цикла.
    LoopContinue,

    Arithmetic(ArithmeticOperation),
    Compare(ComparisonOperation),
    Logic(LogicOperation),

    /// Преобразование Integer -> Float.
    ToFloat,

    /// Преобразование Float -> Integer.
    ToInteger,

    MakeVector3,
    BreakVector3,
    MakeVector2,
    BreakVector2,
    MakeRotator,
    BreakRotator,
    MakeTransform,
    BreakTransform,

    Delay,

    /// Расширяемая операция Visual Graph.
    ///
    /// Поддерживаемые domain-specific kinds обрабатываются соответствующими
    /// lowering/backend dispatchers; неизвестные kinds получают диагностику.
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
            "for_loop" => Self::ForLoop,

            "call" if node.subtitle.as_deref() == Some("native") => Self::NativeCall {
                symbol: node.title.clone(),
            },

            "call"
                if node.subtitle.as_deref() == Some("function") && node.function_id.is_none() =>
            {
                Self::ExternalFunctionCall {
                    symbol: node.title.clone(),
                }
            }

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

            "array_add" => Self::ArrayAdd,
            "array_remove_at" => Self::ArrayRemoveAt,
            "array_clear" => Self::ArrayClear,
            "array_length" => Self::ArrayLength,
            "array_is_valid_index" => Self::ArrayIsValidIndex,
            "array_contains" => Self::ArrayContains,
            "array_get" => Self::ArrayGet,
            "array_set" => Self::ArraySet,
            "array_add_unique" => Self::ArrayAddUnique,
            "array_random_index" => Self::ArrayRandomIndex,
            "array_insert" => Self::ArrayInsert,
            "array_swap" => Self::ArraySwap,
            "array_reverse" => Self::ArrayReverse,
            "array_find_index" => Self::ArrayFindIndex,
            "array_remove_value" => Self::ArrayRemoveValue,
            "array_shuffle" => Self::ArrayShuffle,
            "array_for_each" => Self::ArrayForEach,
            "array_for_each_with_break" => Self::ArrayForEachWithBreak,
            "loop_break" => Self::LoopBreak,
            "loop_continue" => Self::LoopContinue,

            // -----------------------------------------------------------------
            // INTEGER / FLOAT ARITHMETIC
            // -----------------------------------------------------------------
            "add_int" | "add_float" => Self::Arithmetic(ArithmeticOperation::Add),

            "sub_int" | "sub_float" => Self::Arithmetic(ArithmeticOperation::Subtract),

            "mul_int" | "mul_float" => Self::Arithmetic(ArithmeticOperation::Multiply),

            "div_int" | "div_float" => Self::Arithmetic(ArithmeticOperation::Divide),

            // -----------------------------------------------------------------
            // INTEGER / FLOAT COMPARISON
            // -----------------------------------------------------------------
            "eq_int" | "eq_float" => Self::Compare(ComparisonOperation::Equal),

            "neq_int" | "neq_float" => Self::Compare(ComparisonOperation::NotEqual),

            "lt_int" | "lt_float" => Self::Compare(ComparisonOperation::Less),

            "lte_int" | "lte_float" => Self::Compare(ComparisonOperation::LessOrEqual),

            "gt_int" | "gt_float" => Self::Compare(ComparisonOperation::Greater),

            "gte_int" | "gte_float" => Self::Compare(ComparisonOperation::GreaterOrEqual),

            // -----------------------------------------------------------------
            // BOOLEAN LOGIC
            // -----------------------------------------------------------------
            "and_bool" => Self::Logic(LogicOperation::And),

            "or_bool" => Self::Logic(LogicOperation::Or),

            "not_bool" => Self::Logic(LogicOperation::Not),

            // -----------------------------------------------------------------
            // NUMERIC CONVERSIONS
            // -----------------------------------------------------------------
            "to_float" => Self::ToFloat,

            "to_integer" => Self::ToInteger,

            "make_vector" => Self::MakeVector3,
            "break_vector" => Self::BreakVector3,

            "make_vector2d" => Self::MakeVector2,
            "break_vector2d" => Self::BreakVector2,
            "make_rotator" => Self::MakeRotator,
            "break_rotator" => Self::BreakRotator,
            "make_transform" => Self::MakeTransform,
            "break_transform" => Self::BreakTransform,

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
    /// Тип контейнерной ссылки сохраняется после Lowering.
    pub container_kind: Option<PinContainerKind>,
    /// ID Blueprint Struct для Structure Handle.
    pub structure_id: Option<String>,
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
    Literal { value: String },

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

/// Стабильный идентификатор значения, произведённого выходным Data Pin.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IrValueId {
    pub graph_id: String,
    pub node_id: String,
    pub pin_id: String,
}

/// Операнд Expression IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrExpressionOperand {
    Value(IrValueId),

    Literal { data_type: IrType, value: String },

    Unbound { data_type: IrType },
}

/// Семантика выражения.
#[derive(Debug, Clone, PartialEq)]
pub enum IrExpressionKind {
    /// Значение, переданное событием.
    EventParameter {
        event_kind: String,
        parameter_name: String,
    },

    /// Входной параметр пользовательской Pawn-функции.
    ///
    /// Значение параметра доступно в теле функции как обычная
    /// Pawn-переменная с тем же именем.
    ///
    /// function_id фиксирует владельца значения и не позволяет
    /// случайно использовать параметр другой функции.
    EntryParameter {
        function_id: String,
        parameter_name: String,
    },

    /// Чтение переменной.
    VariableRead { variable_id: Option<String> },

    /// Вычисляемая операция.
    Operation {
        opcode: IrOpcode,
        operands: Vec<IrExpressionOperand>,
    },

    /// Константный результат безопасно свёрнутой операции.
    ///
    /// Исходный opcode и операнды сохраняются для аудита происхождения
    /// значения, а IrValueId остаётся неизменным для SourceMap и ссылок.
    Constant {
        value: String,
        opcode: IrOpcode,
        operands: Vec<IrExpressionOperand>,
    },
}

/// Самостоятельное типизированное выражение.
#[derive(Debug, Clone, PartialEq)]
pub struct IrExpression {
    pub id: IrValueId,
    pub data_type: IrType,
    pub kind: IrExpressionKind,
}

/// Граф выражений одного Visual Graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IrExpressionGraph {
    pub expressions: Vec<IrExpression>,
}

/// Идентификатор Basic Block.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IrBlockId {
    pub graph_id: String,
    pub node_id: String,
}

/// Цель перехода.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrBlockTarget {
    pub block_id: IrBlockId,
    /// Exec Output, с которого начался переход.
    pub source_pin_id: String,
    /// Exec Input, в который направлено ребро (нужно для семантики Break Input).
    pub target_pin_id: String,
}

/// Терминальная инструкция Basic Block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrTerminator {
    /// Безусловный переход.
    Jump { target: IrBlockTarget },

    /// Условный переход.
    Branch {
        condition: IrExpressionOperand,
        then_target: Option<IrBlockTarget>,
        else_target: Option<IrBlockTarget>,
    },

    /// Последовательное выполнение нескольких выходов.
    ///
    /// Порядок targets соответствует порядку выходных Exec Pins.
    Sequence { targets: Vec<IrBlockTarget> },

    /// Возврат из функции.
    Return,

    /// Конец пути исполнения.
    Exit,

    /// Цикл bounded Array: body исполняется до возврата в узел цикла.
    ForEach { body_target: Option<IrBlockTarget>, completed_target: Option<IrBlockTarget> },
    /// Индексный For Loop с отдельными Loop Body / Completed переходами.
    ForLoop { body_target: Option<IrBlockTarget>, completed_target: Option<IrBlockTarget> },
    /// Array For Each с дополнительным входом Break.
    ForEachWithBreak { body_target: Option<IrBlockTarget>, completed_target: Option<IrBlockTarget> },
    /// Выход из ближайшего цикла.
    LoopBreak,
    /// Переход к следующей итерации ближайшего цикла.
    LoopContinue,
    /// Несколько независимых выходов.
    Dispatch { targets: Vec<IrBlockTarget> },
}

/// Basic Block, связанный с исходной операцией.
#[derive(Debug, Clone, PartialEq)]
pub struct IrBasicBlock {
    pub id: IrBlockId,
    pub operation_id: OperationId,
    pub terminator: IrTerminator,
}

/// Граф управления исполнением.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IrControlFlowGraph {
    pub entry_blocks: Vec<IrBlockId>,
    pub blocks: Vec<IrBasicBlock>,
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

    /// Низкоуровневые операции Visual Graph.
    pub operations: Vec<IrOperation>,

    /// Исходные типизированные рёбра.
    pub edges: Vec<IrEdge>,

    /// Типизированные выражения и Data Flow.
    pub expressions: IrExpressionGraph,

    /// Структура исполнения и переходов.
    pub control_flow: IrControlFlowGraph,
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
    /// Физическая ёмкость bounded Blueprint Array; None означает scalar.
    pub array_capacity: Option<usize>,
    /// Типизированные начальные элементы; порядок соответствует Pawn indices.
    pub array_default_values: Vec<String>,
    /// ID Blueprint Struct для Structure Variable.
    pub structure_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrFunction {
    pub id: String,

    pub name: String,

    /// Pure является частью семантического контракта Function IR.
    pub pure: bool,

    pub inputs: Vec<IrPin>,

    pub outputs: Vec<IrPin>,

    pub local_variables: Vec<IrVariable>,
}

/// Типизированное поле пользовательской Blueprint Struct в IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrStructField {
    pub id: String,
    pub name: String,
    pub data_type: IrType,
}

/// Определение Blueprint Struct, сохранённое в промежуточном представлении.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrStruct {
    pub id: String,
    pub name: String,
    pub fields: Vec<IrStructField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VisualIr {
    pub source_version: u32,
    pub project_id: Option<String>,
    pub project_name: String,

    pub globals: Vec<IrVariable>,
    pub structs: Vec<IrStruct>,
    pub functions: Vec<IrFunction>,
    pub graphs: Vec<IrGraph>,
}
