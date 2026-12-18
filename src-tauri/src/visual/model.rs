use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinType {
    Exec,
    Boolean,
    Integer,
    Float,
    String,
    Vector,

    #[serde(rename = "vector2d")]
    Vector2d,
    Rotator,
    Transform,
    Wildcard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinDirection {
    Input,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariableScope {
    Global,
    Local,
}

/// Тип контейнерной ссылки, которую передаёт Data Pin.
/// Single остаётся legacy-значением без containerKind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinContainerKind {
    Array,
    Structure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualPin {
    pub id: String,
    pub name: String,

    #[serde(rename = "type")]
    pub pin_type: PinType,

    pub direction: PinDirection,

    /// Контракт ссылки на контейнер; отсутствует у обычных scalar-пинов.
    #[serde(default, rename = "containerKind", skip_serializing_if = "Option::is_none")]
    pub container_kind: Option<PinContainerKind>,

    /// Тип Blueprint Struct, передаваемый Structure Handle.
    #[serde(default, rename = "structureId", skip_serializing_if = "Option::is_none")]
    pub structure_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualNode {
    pub id: String,
    pub kind: String,
    pub title: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,

    pub x: f64,
    pub y: f64,

    pub pins: Vec<VisualPin>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub var_id: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_id: Option<String>,

    /// Значения пинов и стабильные ссылки Struct Field: __structFieldId:<pinId>.
    #[serde(default)]
    pub pin_values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualConnection {
    pub id: String,
    pub from_node: String,
    pub from_pin: String,
    pub to_node: String,
    pub to_pin: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualGraph {
    pub nodes: Vec<VisualNode>,
    pub connections: Vec<VisualConnection>,
}

/// Тип хранения Blueprint Variable.
/// Single хранит одно значение, Array — ограниченный массив элементов.
/// Structure может хранить один экземпляр или bounded-массив экземпляров.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariableContainerKind {
    #[default]
    Single,
    Array,
    Map,
    Structure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualVariable {
    pub id: String,
    pub name: String,

    #[serde(rename = "type")]
    pub data_type: PinType,

    pub scope: VariableScope,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_id: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,

    /// Явный контейнер переменной; старые проекты мигрируют по array_capacity.
    #[serde(default)]
    pub container_kind: VariableContainerKind,

    /// Ёмкость legacy bounded Blueprint Array; тип переменной задаёт тип элемента.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub array_capacity: Option<usize>,

    /// Значения по умолчанию Array, индекс совпадает с позицией элемента.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub array_default_values: Vec<String>,

    /// Тип ключа Map; поддержка Pawn ABI подключается отдельным этапом.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_key_type: Option<PinType>,

    /// ID Blueprint Struct для контейнера Structure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualFunction {
    pub id: String,
    pub name: String,

    /// Pure Function не имеет Exec-пинов на Call Nodes.
    ///
    /// Старые VisualProject без этого поля остаются совместимыми.
    #[serde(default)]
    pub pure: bool,

    pub inputs: Vec<VisualPin>,
    pub outputs: Vec<VisualPin>,

    pub nodes: Vec<VisualNode>,
    pub connections: Vec<VisualConnection>,

    #[serde(default)]
    pub local_variables: Vec<VisualVariable>,
}

/// Описание поля пользовательской Blueprint Struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualStructField {
    pub id: String,
    pub name: String,

    #[serde(rename = "type")]
    pub field_type: PinType,
}

/// Типизированная структура проекта Blueprint.
///
/// Хранит декларацию полей, используемую Typed IR и enum-indexed Pawn storage.
/// Struct Get/Set, Make и Break ссылаются на поля через стабильные Field ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualStruct {
    pub id: String,
    pub name: String,
    pub fields: Vec<VisualStructField>,
}

/// Самостоятельный переиспользуемый Macro Asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualMacro {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub pure: bool,
    pub inputs: Vec<VisualPin>,
    pub outputs: Vec<VisualPin>,
    pub nodes: Vec<VisualNode>,
    pub connections: Vec<VisualConnection>,
    #[serde(default)]
    pub local_variables: Vec<VisualVariable>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualProject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,

    pub version: u32,
    pub name: String,

    pub globals: Vec<VisualVariable>,

    /// Пользовательские Blueprint Structs.
    /// Отсутствующее поле в старых проектах трактуется как пустой список.
    #[serde(default)]
    pub structs: Vec<VisualStruct>,

    /// Переиспользуемые Macro Assets; старые проекты остаются совместимыми.
    #[serde(default)]
    pub macros: Vec<VisualMacro>,

    pub event_graph: VisualGraph,
    pub functions: Vec<VisualFunction>,
}
