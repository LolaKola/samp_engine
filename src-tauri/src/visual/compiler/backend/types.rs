use super::super::ir::{IrFunction, IrPin, IrPinDirection, IrType, IrVariable};

use super::arrays::PawnArrayLayout;
use super::backend_diagnostic;

use crate::diagnostics::Diagnostic;

/// Стандартный размер строкового буфера старого Codegen.
///
/// Пока сохраняем совместимость с существующим генератором.
/// В будущем размер можно будет вынести в настройки Backend.
pub const PAWN_STRING_CAPACITY: usize = 144;

/// Тип значения в Pawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawnType {
    Cell,
    Boolean,
    Float,
    String,
    Vector3,
    Vector2,
    Rotator,
    Transform,
}

impl PawnType {
    /// Преобразует тип Visual IR в Pawn Type.
    ///
    /// Execution не является типом значения Pawn.
    pub fn from_ir(data_type: IrType) -> Option<Self> {
        match data_type {
            IrType::Execution => None,
            IrType::Boolean => Some(Self::Boolean),
            IrType::Integer => Some(Self::Cell),
            IrType::Float => Some(Self::Float),
            IrType::String => Some(Self::String),
            IrType::Vector3 => Some(Self::Vector3),
            IrType::Vector2 => Some(Self::Vector2),
            IrType::Rotator => Some(Self::Rotator),
            IrType::Transform => Some(Self::Transform),
        }
    }

    /// Pawn tag для скалярного значения.
    pub fn tag_prefix(self) -> &'static str {
        match self {
            Self::Cell => "",
            Self::Boolean => "bool:",
            Self::Float | Self::Vector3 | Self::Vector2 | Self::Rotator | Self::Transform => "Float:",
            Self::String => "",
        }
    }

    /// Является ли тип массивом в Pawn.
    pub fn is_array(self) -> bool {
        matches!(self, Self::String | Self::Vector3 | Self::Vector2 | Self::Rotator | Self::Transform)
    }

    /// Длина массива, если тип является массивом.
    pub fn array_length(self) -> Option<usize> {
        match self {
            Self::String => Some(PAWN_STRING_CAPACITY),
            Self::Vector3 => Some(3),
            Self::Vector2 => Some(2),
            Self::Rotator => Some(3),
            Self::Transform => Some(9),
            _ => None,
        }
    }
}

/// Проверяет Pawn identifier.
///
/// Это дополнительная защита Backend:
/// Visual IR может поступить не только из JSON Lowering,
/// но и быть создан вручную другим Rust-модулем.
///
/// Pawn регистронезависим для идентификаторов.
pub fn validate_pawn_identifier(identifier: &str) -> Result<(), Diagnostic> {
    let mut chars = identifier.chars();

    let valid_start = chars
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic() || character == '_');

    let valid_rest = chars.all(|character| character.is_ascii_alphanumeric() || character == '_');

    if !valid_start || !valid_rest {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_IDENTIFIER",
            format!("Недопустимый Pawn identifier: {}", identifier),
        ));
    }

    let normalized = identifier.to_ascii_lowercase();

    let reserved = matches!(
        normalized.as_str(),
        "and"
            | "assert"
            | "break"
            | "case"
            | "char"
            | "const"
            | "continue"
            | "default"
            | "defined"
            | "do"
            | "else"
            | "enum"
            | "exit"
            | "for"
            | "forward"
            | "goto"
            | "if"
            | "ifnot"
            | "include"
            | "native"
            | "new"
            | "not"
            | "operator"
            | "or"
            | "public"
            | "return"
            | "sizeof"
            | "sleep"
            | "state"
            | "static"
            | "stock"
            | "switch"
            | "tagof"
            | "while"
            | "xor"
    );

    if reserved {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_RESERVED_IDENTIFIER",
            format!("Имя {} является зарезервированным словом Pawn", identifier),
        ));
    }

    Ok(())
}

/// Проверяет, является ли строка уже корректной заключённой в кавычки
/// Pawn-строковой константой.
///
/// Если значение не является готовой константой, оно будет безопасно
/// экранировано как обычный текст.
fn is_quoted_pawn_string(value: &str) -> bool {
    let bytes = value.as_bytes();

    if bytes.len() < 2 || bytes.first() != Some(&b'"') || bytes.last() != Some(&b'"') {
        return false;
    }

    let mut index = 1;

    while index < bytes.len() - 1 {
        match bytes[index] {
            b'\\' => {
                index += 1;

                if index >= bytes.len() - 1 {
                    return false;
                }

                index += 1;
            }

            b'"' | b'\n' | b'\r' => {
                return false;
            }

            _ => {
                index += 1;
            }
        }
    }

    true
}

/// Форматирует строку как Pawn string literal.
fn format_string_literal(raw: &str) -> String {
    if is_quoted_pawn_string(raw) {
        return raw.to_string();
    }

    let mut result = String::with_capacity(raw.len() + 2);

    result.push('"');

    for character in raw.chars() {
        match character {
            '\\' => result.push_str("\\\\"),
            '"' => result.push_str("\\\""),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\0' => result.push_str("\\0"),
            _ => result.push(character),
        }
    }

    result.push('"');

    result
}

/// Проверяет и нормализует Pawn integer literal.
fn normalize_integer_literal(raw: &str) -> Result<String, Diagnostic> {
    let value = raw.trim();

    if value.is_empty() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_LITERAL",
            "Integer literal не может быть пустым",
        ));
    }

    let hexadecimal = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"));

    if let Some(digits) = hexadecimal {
        let valid = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit());

        if valid {
            return Ok(value.to_string());
        }
    }

    if value.parse::<i32>().is_ok() {
        return Ok(value.to_string());
    }

    Err(backend_diagnostic(
        "VISUAL_BACKEND_INVALID_LITERAL",
        format!("Недопустимый Pawn Integer literal: {}", value),
    ))
}

/// Проверяет и нормализует Pawn float literal.
///
/// Использует каноническое представление разобранного f64,
/// чтобы Rust и TypeScript выдавали одинаковый результат.
///
/// Примеры:
/// 12       -> 12.0
/// .5       -> 0.5
/// -.5      -> -0.5
/// 1e-3     -> 0.001
/// 12.50    -> 12.5
fn normalize_float_literal(raw: &str) -> Result<String, Diagnostic> {
    let value = raw.trim();

    if value.is_empty() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_LITERAL",
            "Float literal не может быть пустым",
        ));
    }

    let parsed = value.parse::<f64>().map_err(|_| {
        backend_diagnostic(
            "VISUAL_BACKEND_INVALID_LITERAL",
            format!("Недопустимый Pawn Float literal: {}", value),
        )
    })?;

    if !parsed.is_finite() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_LITERAL",
            format!("Pawn Float literal должен быть конечным числом: {}", value),
        ));
    }

    // Важно: форматируем parsed, а не исходный value.
    // Это нормализует scientific notation и лишние нули.
    let mut normalized = parsed.to_string();

    if normalized.starts_with("-.") {
        normalized.insert(1, '0');
    } else if normalized.starts_with("+.") {
        normalized.insert(1, '0');
    } else if normalized.starts_with('.') {
        normalized.insert(0, '0');
    }

    if normalized.ends_with('.') {
        normalized.push('0');
    } else if !normalized.contains('.') && !normalized.contains('e') && !normalized.contains('E') {
        normalized.push_str(".0");
    }

    Ok(normalized)
}

/// Форматирует Vector literal.
///
/// Недостающие компоненты дополняются нулями,
/// но лишние или пустые компоненты запрещены.
fn format_vector_literal(raw: &str, components: usize) -> Result<String, Diagnostic> {
    let value = raw.trim();

    let mut parts = if value.is_empty() {
        Vec::new()
    } else {
        value.split(',').collect::<Vec<_>>()
    };

    if parts.len() > components {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_LITERAL",
            format!(
                "Вектор ожидает {} компонента, получено {}",
                components,
                parts.len()
            ),
        ));
    }

    let mut normalized = Vec::with_capacity(components);

    for part in parts.drain(..) {
        let component = normalize_float_literal(part)?;

        normalized.push(component);
    }

    while normalized.len() < components {
        normalized.push("0.0".to_string());
    }

    Ok(format!("{{{}}}", normalized.join(", ")))
}

/// Форматирует типизированный операнд в Pawn literal.
///
/// Эта функция не генерирует выражения и не выполняет
/// преобразования типов между разными IR-типами.
pub fn format_pawn_literal(data_type: IrType, raw: &str) -> Result<String, Diagnostic> {
    match data_type {
        IrType::Execution => Err(backend_diagnostic(
            "VISUAL_BACKEND_UNSUPPORTED_TYPE",
            "Execution не может использоваться как Pawn value literal",
        )),

        IrType::Boolean => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Ok("true".to_string()),
            "false" | "0" => Ok("false".to_string()),

            value => Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_LITERAL",
                format!("Недопустимый Boolean literal: {}", value),
            )),
        },

        IrType::Integer => normalize_integer_literal(raw),

        IrType::Float => normalize_float_literal(raw),

        IrType::String => Ok(format_string_literal(raw)),

        IrType::Vector3 => format_vector_literal(raw, 3),

        IrType::Vector2 => format_vector_literal(raw, 2),
        IrType::Rotator => format_vector_literal(raw, 3),
        IrType::Transform => format_vector_literal(raw, 9),
    }
}

/// Формирует Pawn parameter declaration.
///
/// Массивы Pawn передаются через ref автоматически,
/// поэтому перед ними не добавляется символ &.
fn pawn_parameter_declaration(pin: &IrPin, by_reference: bool) -> Result<String, Diagnostic> {
    validate_pawn_identifier(&pin.name)?;

    let pawn_type = PawnType::from_ir(pin.data_type).ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_UNSUPPORTED_TYPE",
            format!(
                "Пин {} не может иметь тип Execution в параметрах Pawn",
                pin.name
            ),
        )
    })?;

    let declaration = match pawn_type {
        PawnType::String => format!("{}[]", pin.name),

        PawnType::Vector3 => {
            format!("Float:{}[3]", pin.name)
        }

        PawnType::Vector2 => {
            format!("Float:{}[2]", pin.name)
        }

        PawnType::Rotator => {
            format!("Float:{}[3]", pin.name)
        }

        PawnType::Transform => {
            format!("Float:{}[9]", pin.name)
        }

        PawnType::Cell | PawnType::Boolean | PawnType::Float => {
            let reference = if by_reference { "&" } else { "" };

            format!("{}{}{}", reference, pawn_type.tag_prefix(), pin.name)
        }
    };

    Ok(declaration)
}

/// Создаёт Pawn signature для Visual Function.
///
/// Соглашение:
/// - outputs[0] — обычный return value;
/// - outputs[1..] — ref/out параметры.
///
/// Строки и векторы не могут быть обычным return value Pawn.
pub fn emit_function_signature(function: &IrFunction) -> Result<String, Diagnostic> {
    validate_pawn_identifier(&function.name)?;

    let mut params = Vec::new();

    for pin in &function.inputs {
        if pin.direction != IrPinDirection::Input {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_FUNCTION_ABI",
                format!(
                    "Входной параметр {} функции {} имеет неправильное направление",
                    pin.name, function.name
                ),
            ));
        }

        params.push(pawn_parameter_declaration(pin, false)?);
    }

    let return_pin = function.outputs.first();

    let return_tag = if let Some(pin) = return_pin {
        if pin.direction != IrPinDirection::Output {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_FUNCTION_ABI",
                format!(
                    "Return Pin функции {} имеет неправильное направление",
                    function.name
                ),
            ));
        }

        let pawn_type = PawnType::from_ir(pin.data_type).ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_UNSUPPORTED_TYPE",
                format!("Функция {} не может возвращать Execution", function.name),
            )
        })?;

        if pawn_type.is_array() {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_RETURN_ABI",
                format!(
                    "Pawn не поддерживает массивный return type {:?} функции {}. \
                     Используй ref/out-параметр.",
                    pawn_type, function.name
                ),
            ));
        }

        pawn_type.tag_prefix()
    } else {
        ""
    };

    for pin in function.outputs.iter().skip(1) {
        if pin.direction != IrPinDirection::Output {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_INVALID_FUNCTION_ABI",
                format!(
                    "Ref/out параметр {} функции {} имеет неправильное направление",
                    pin.name, function.name
                ),
            ));
        }

        params.push(pawn_parameter_declaration(pin, true)?);
    }

    Ok(format!(
        "stock {}{}({})",
        return_tag,
        function.name,
        params.join(", ")
    ))
}

/// Генерирует объявление Pawn переменной.
///
/// Используется для Globals и Local Variables.
pub fn emit_variable_declaration(variable: &IrVariable) -> Result<String, Diagnostic> {
    validate_pawn_identifier(&variable.name)?;

    // Bounded Array использует статическое хранилище и отдельный runtime count.
    // Начальная длина равна нулю; scalar defaultValue для всего массива неоднозначен.
    if let Some(capacity) = variable.array_capacity {
        if variable.default_value.is_some() {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_DEFAULT_UNSUPPORTED",
                format!("Массив {} нельзя инициализировать одним scalar defaultValue", variable.name),
            ));
        }
        if variable.array_default_values.len() > capacity {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_ARRAY_DEFAULT_CAPACITY_OVERFLOW",
                format!("Массив {} содержит {} начальных элементов при Capacity {}", variable.name, variable.array_default_values.len(), capacity),
            ));
        }
        let layout = PawnArrayLayout::new(variable.data_type, capacity)?;
        let values = variable.array_default_values.iter()
            .map(|value| format_pawn_literal(variable.data_type, value))
            .collect::<Result<Vec<_>, _>>()?;
        let declaration = layout.emit_declaration(&variable.name)?;
        let declaration = if values.is_empty() {
            declaration
        } else {
            format!("{} = {{{}}};", declaration.trim_end_matches(';'), values.join(", "))
        };
        return Ok(format!(
            "{}\n{}",
            declaration,
            layout.emit_count_declaration_with_value(&variable.name, values.len())?
        ));
    }

    let pawn_type = PawnType::from_ir(variable.data_type).ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_UNSUPPORTED_TYPE",
            format!("Переменная {} не может иметь тип Execution", variable.name),
        )
    })?;

    let default_value = variable
        .default_value
        .as_deref()
        .unwrap_or(match pawn_type {
            PawnType::Cell => "0",
            PawnType::Boolean => "false",
            PawnType::Float => "0.0",
            PawnType::String => "",
            PawnType::Vector3 | PawnType::Rotator => "0.0, 0.0, 0.0",
            PawnType::Vector2 => "0.0, 0.0",
            PawnType::Transform => "0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0",
        });

    let initializer = format_pawn_literal(variable.data_type, default_value)?;

    let declaration = match pawn_type {
        PawnType::Cell => {
            format!("new {} = {};", variable.name, initializer)
        }

        PawnType::Boolean => {
            format!("new bool:{} = {};", variable.name, initializer)
        }

        PawnType::Float => {
            format!("new Float:{} = {};", variable.name, initializer)
        }

        PawnType::String => {
            format!(
                "new {}[{}] = {};",
                variable.name, PAWN_STRING_CAPACITY, initializer
            )
        }

        PawnType::Vector3 => {
            format!("new Float:{}[3] = {};", variable.name, initializer)
        }

        PawnType::Vector2 => {
            format!("new Float:{}[2] = {};", variable.name, initializer)
        }

        PawnType::Rotator => {
            format!("new Float:{}[3] = {};", variable.name, initializer)
        }

        PawnType::Transform => {
            format!("new Float:{}[9] = {};", variable.name, initializer)
        }
    };

    Ok(declaration)
}

#[cfg(test)]
mod tests {
    use super::{
        emit_function_signature, emit_variable_declaration, format_pawn_literal,
        validate_pawn_identifier,
    };

    use crate::visual::compiler::ir::{
        IrFunction, IrPin, IrPinDirection, IrType, IrVariable, IrVariableScope,
    };

    const PAWN_LITERAL_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/pawn-literal-parity.json");

    const PAWN_FUNCTION_ABI_FIXTURE: &str =
        include_str!("../../../../../tests/fixtures/pawn-function-abi-parity.json");

    fn parse_fixture_type(type_name: &str) -> IrType {
        match type_name {
            "exec" => IrType::Execution,
            "boolean" => IrType::Boolean,
            "integer" => IrType::Integer,
            "float" => IrType::Float,
            "string" => IrType::String,
            "vector" => IrType::Vector3,
            "vector2d" => IrType::Vector2,
            "rotator" => IrType::Rotator,
            "transform" => IrType::Transform,

            unknown => {
                panic!("Неизвестный тип в Pawn literal fixture: {}", unknown);
            }
        }
    }

    fn parse_abi_pins(value: &serde_json::Value, default_direction: IrPinDirection) -> Vec<IrPin> {
        value
            .as_array()
            .expect("ABI pins должны быть JSON array")
            .iter()
            .enumerate()
            .map(|(index, pin)| {
                let name = pin["name"]
                    .as_str()
                    .expect("ABI pin должен содержать name")
                    .to_string();

                let type_name = pin["type"].as_str().expect("ABI pin должен содержать type");

                let direction = match pin.get("direction").and_then(|value| value.as_str()) {
                    Some("input") => IrPinDirection::Input,
                    Some("output") => IrPinDirection::Output,
                    None => default_direction,

                    Some(unknown) => {
                        panic!("Неизвестное направление ABI pin: {}", unknown);
                    }
                };

                let id = pin["id"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("pin_{}", index));

                IrPin {
                    id,
                    name,
                    data_type: parse_fixture_type(type_name),
                    direction,
                
                    container_kind: None,
                    structure_id: None,}
            })
            .collect()
    }

    fn parse_abi_function(value: &serde_json::Value) -> IrFunction {
        let name = value["name"]
            .as_str()
            .expect("ABI function должен содержать name")
            .to_string();

        IrFunction {
            id: format!("fixture_{}", name),
            name,
            // Тестовые ABI fixtures по умолчанию описывают Impure-функции.
            pure: value
                .get("pure")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            inputs: parse_abi_pins(&value["inputs"], IrPinDirection::Input),
            outputs: parse_abi_pins(&value["outputs"], IrPinDirection::Output),
            local_variables: Vec::new(),
        }
    }

    fn parse_abi_variable(value: &serde_json::Value) -> IrVariable {
        let name = value["name"]
            .as_str()
            .expect("ABI variable должен содержать name")
            .to_string();

        let type_name = value["type"]
            .as_str()
            .expect("ABI variable должен содержать type");

        IrVariable {
            id: format!("fixture_{}", name),
            name,
            data_type: parse_fixture_type(type_name),
            scope: IrVariableScope::Local,
            owner_function_id: Some("fixture_function".to_string()),
            default_value: value
                .get("defaultValue")
                .and_then(|value| value.as_str())
                .map(str::to_string),
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: None,
        }
    }

    // =========================================================================
    // SHARED RUST / TYPESCRIPT FUNCTION ABI PARITY
    // =========================================================================

    #[test]
    fn matches_shared_pawn_function_abi_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(PAWN_FUNCTION_ABI_FIXTURE)
            .expect("Pawn Function ABI fixture должен быть корректным JSON");

        let valid_functions = fixture["validFunctions"]
            .as_array()
            .expect("Fixture должен содержать validFunctions");

        for (index, sample) in valid_functions.iter().enumerate() {
            let function = parse_abi_function(sample);

            let expected = sample["expected"]
                .as_str()
                .expect("Valid function должен содержать expected");

            let actual = emit_function_signature(&function).unwrap_or_else(|diagnostic| {
                panic!(
                    "Valid Function ABI #{} отклонён Rust Backend: {:?}",
                    index, diagnostic
                );
            });

            assert_eq!(
                actual, expected,
                "Rust Function ABI mismatch: {}",
                function.name
            );
        }

        let invalid_functions = fixture["invalidFunctions"]
            .as_array()
            .expect("Fixture должен содержать invalidFunctions");

        for (index, sample) in invalid_functions.iter().enumerate() {
            let function = parse_abi_function(sample);

            assert!(
                emit_function_signature(&function).is_err(),
                "Invalid Function ABI #{} должна отклоняться: {}",
                index,
                function.name
            );
        }
    }

    // =========================================================================
    // SHARED RUST / TYPESCRIPT VARIABLE ABI PARITY
    // =========================================================================

    #[test]
    fn matches_shared_pawn_variable_declaration_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(PAWN_FUNCTION_ABI_FIXTURE)
            .expect("Pawn Function ABI fixture должен быть корректным JSON");

        let valid_variables = fixture["validVariables"]
            .as_array()
            .expect("Fixture должен содержать validVariables");

        for (index, sample) in valid_variables.iter().enumerate() {
            let variable = parse_abi_variable(sample);

            let expected = sample["expected"]
                .as_str()
                .expect("Valid variable должен содержать expected");

            let actual = emit_variable_declaration(&variable).unwrap_or_else(|diagnostic| {
                panic!(
                    "Valid Variable ABI #{} отклонён Rust Backend: {:?}",
                    index, diagnostic
                );
            });

            assert_eq!(
                actual, expected,
                "Rust Variable ABI mismatch: {}",
                variable.name
            );
        }

        let invalid_variables = fixture["invalidVariables"]
            .as_array()
            .expect("Fixture должен содержать invalidVariables");

        for (index, sample) in invalid_variables.iter().enumerate() {
            let variable = parse_abi_variable(sample);

            assert!(
                emit_variable_declaration(&variable).is_err(),
                "Invalid Variable ABI #{} должна отклоняться: {}",
                index,
                variable.name
            );
        }
    }

    #[test]
    fn matches_shared_pawn_literal_parity_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(PAWN_LITERAL_FIXTURE)
            .expect("Pawn literal parity fixture должен быть корректным JSON");

        let valid_cases = fixture["valid"]
            .as_array()
            .expect("Fixture должен содержать valid array");

        for (index, case) in valid_cases.iter().enumerate() {
            let type_name = case["type"]
                .as_str()
                .expect("У valid case должен быть type");

            let raw = case["raw"].as_str().expect("У valid case должен быть raw");

            let expected = case["expected"]
                .as_str()
                .expect("У valid case должен быть expected");

            let data_type = parse_fixture_type(type_name);

            let actual = format_pawn_literal(data_type, raw).unwrap_or_else(|diagnostic| {
                panic!(
                    "Valid case #{} отклонён Rust Backend: {:?}",
                    index, diagnostic
                );
            });

            assert_eq!(
                actual, expected,
                "Rust literal parity mismatch: type={}, raw={:?}",
                type_name, raw
            );
        }

        let invalid_cases = fixture["invalid"]
            .as_array()
            .expect("Fixture должен содержать invalid array");

        for (index, case) in invalid_cases.iter().enumerate() {
            let type_name = case["type"]
                .as_str()
                .expect("У invalid case должен быть type");

            let raw = case["raw"]
                .as_str()
                .expect("У invalid case должен быть raw");

            let data_type = parse_fixture_type(type_name);

            assert!(
                format_pawn_literal(data_type, raw).is_err(),
                "Invalid case #{} должен отклоняться Rust Backend: type={}, raw={:?}",
                index,
                type_name,
                raw
            );
        }
    }

    #[test]
    fn formats_boolean_literals() {
        assert_eq!(
            format_pawn_literal(IrType::Boolean, "true").unwrap(),
            "true"
        );

        assert_eq!(format_pawn_literal(IrType::Boolean, "0").unwrap(), "false");

        assert!(format_pawn_literal(IrType::Boolean, "yes").is_err());
    }

    #[test]
    fn formats_integer_and_float_literals() {
        assert_eq!(format_pawn_literal(IrType::Integer, "42").unwrap(), "42");

        assert_eq!(
            format_pawn_literal(IrType::Integer, "0xFF").unwrap(),
            "0xFF"
        );

        assert_eq!(format_pawn_literal(IrType::Float, "12").unwrap(), "12.0");

        assert_eq!(format_pawn_literal(IrType::Float, "-0.5").unwrap(), "-0.5");

        assert_eq!(format_pawn_literal(IrType::Float, "1e-3").unwrap(), "0.001");

        assert_eq!(
            format_pawn_literal(IrType::Float, "1e-7").unwrap(),
            "0.0000001"
        );

        assert_eq!(format_pawn_literal(IrType::Float, "12.50").unwrap(), "12.5");

        assert_eq!(format_pawn_literal(IrType::Float, ".5").unwrap(), "0.5");

        assert_eq!(format_pawn_literal(IrType::Float, "-.5").unwrap(), "-0.5");

        assert!(format_pawn_literal(IrType::Float, "NaN").is_err());
    }

    #[test]
    fn safely_formats_string_literals() {
        assert_eq!(
            format_pawn_literal(IrType::String, "Welcome to \"Samp Engine\"").unwrap(),
            r#""Welcome to \"Samp Engine\"""#
        );

        assert_eq!(
            format_pawn_literal(IrType::String, r#""Already escaped\" text""#).unwrap(),
            r#""Already escaped\" text""#
        );
    }

    #[test]
    fn formats_vector_literals() {
        assert_eq!(
            format_pawn_literal(IrType::Vector3, "1, 2, 3").unwrap(),
            "{1.0, 2.0, 3.0}"
        );

        assert_eq!(
            format_pawn_literal(IrType::Vector3, "1.5, 2").unwrap(),
            "{1.5, 2.0, 0.0}"
        );

        assert_eq!(
            format_pawn_literal(IrType::Vector2, "5, 7").unwrap(),
            "{5.0, 7.0}"
        );

        assert!(format_pawn_literal(IrType::Vector2, "1, 2, 3").is_err());
    }

    #[test]
    fn rejects_invalid_and_reserved_identifiers() {
        assert!(validate_pawn_identifier("player_score").is_ok());
        assert!(validate_pawn_identifier("_temp42").is_ok());

        assert!(validate_pawn_identifier("player-score").is_err());
        assert!(validate_pawn_identifier("42player").is_err());
        assert!(validate_pawn_identifier("return").is_err());
    }

    #[test]
    fn emits_bounded_blueprint_array_storage_and_runtime_count() {
        let array = IrVariable {
            id: "var_inventory".to_string(),
            name: "inventory".to_string(),
            data_type: IrType::Integer,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: None,
            array_capacity: Some(32),
            array_default_values: Vec::new(),
            structure_id: None,
        };
        assert_eq!(
            emit_variable_declaration(&array).unwrap(),
            "new inventory[32];\nnew inventory_count = 0;"
        );

        let strings = IrVariable {
            id: "var_names".to_string(),
            name: "names".to_string(),
            data_type: IrType::String,
            scope: IrVariableScope::Local,
            owner_function_id: Some("fn_names".to_string()),
            default_value: None,
            array_capacity: Some(8),
            array_default_values: Vec::new(),
            structure_id: None,
        };
        assert_eq!(
            emit_variable_declaration(&strings).unwrap(),
            "new names[8][144];\nnew names_count = 0;"
        );

        // Начальные значения попадают в Pawn storage, а runtime count
        // отражает только реально заданные элементы.
        let mut initialized = array.clone();
        initialized.array_default_values = vec!["4".into(), "8".into(), "15".into()];
        assert_eq!(
            emit_variable_declaration(&initialized).unwrap(),
            "new inventory[32] = {4, 8, 15};\nnew inventory_count = 3;"
        );

        let mut initialized_strings = strings.clone();
        initialized_strings.array_default_values = vec!["Ada".into(), "Grace".into()];
        assert_eq!(
            emit_variable_declaration(&initialized_strings).unwrap(),
            "new names[8][144] = {\"Ada\", \"Grace\"};\nnew names_count = 2;"
        );

        let mut initialized_vectors = array.clone();
        initialized_vectors.data_type = IrType::Vector3;
        initialized_vectors.array_capacity = Some(2);
        initialized_vectors.array_default_values = vec!["1, 2, 3".into(), "4, 5, 6".into()];
        assert_eq!(
            emit_variable_declaration(&initialized_vectors).unwrap(),
            "new Float:inventory[2][3] = {{1.0, 2.0, 3.0}, {4.0, 5.0, 6.0}};\nnew inventory_count = 2;"
        );

        let mut invalid_literal = array.clone();
        invalid_literal.array_default_values = vec!["not-an-integer".into()];
        assert!(emit_variable_declaration(&invalid_literal).is_err());

        let mut overflow = array.clone();
        overflow.array_capacity = Some(2);
        overflow.array_default_values = vec!["1".into(), "2".into(), "3".into()];
        assert!(emit_variable_declaration(&overflow).is_err());

        let mut invalid = array.clone();
        invalid.array_capacity = Some(4097);
        assert!(emit_variable_declaration(&invalid).is_err());
        invalid.array_capacity = Some(0);
        assert!(emit_variable_declaration(&invalid).is_err());
        invalid.array_capacity = Some(4);
        invalid.default_value = Some("1".to_string());
        assert!(emit_variable_declaration(&invalid).is_err());
    }

    #[test]
    fn emits_scalar_and_array_variable_declarations() {
        let integer = IrVariable {
            id: "var_score".to_string(),
            name: "score".to_string(),
            data_type: IrType::Integer,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: Some("5".to_string()),
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: None,
        };

        assert_eq!(
            emit_variable_declaration(&integer).unwrap(),
            "new score = 5;"
        );

        let vector = IrVariable {
            id: "var_position".to_string(),
            name: "position".to_string(),
            data_type: IrType::Vector3,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: Some("1, 2, 3".to_string()),
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: None,
        };

        assert_eq!(
            emit_variable_declaration(&vector).unwrap(),
            "new Float:position[3] = {1.0, 2.0, 3.0};"
        );
    }

    #[test]
    fn emits_function_signature_with_ref_outputs() {
        let function = IrFunction {
            id: "fn_calculate".to_string(),
            name: "CalculateScore".to_string(),
            // Тест проверяет обычную Impure-функцию.
            pure: false,

            inputs: vec![IrPin {
                id: "input_base".to_string(),
                name: "base".to_string(),
                data_type: IrType::Integer,
                direction: IrPinDirection::Input,
            
                container_kind: None,
                structure_id: None,}],

            outputs: vec![
                IrPin {
                    id: "output_result".to_string(),
                    name: "result".to_string(),
                    data_type: IrType::Integer,
                    direction: IrPinDirection::Output,
                
                    container_kind: None,
                    structure_id: None,},
                IrPin {
                    id: "output_bonus".to_string(),
                    name: "bonus".to_string(),
                    data_type: IrType::Integer,
                    direction: IrPinDirection::Output,
                
                    container_kind: None,
                    structure_id: None,},
            ],

            local_variables: Vec::new(),
        };

        assert_eq!(
            emit_function_signature(&function).unwrap(),
            "stock CalculateScore(base, &bonus)"
        );
    }

    #[test]
    fn rejects_array_return_type() {
        let function = IrFunction {
            id: "fn_invalid".to_string(),
            name: "InvalidReturn".to_string(),
            // Тестируемая функция не является Pure.
            pure: false,

            inputs: Vec::new(),

            outputs: vec![IrPin {
                id: "return_string".to_string(),
                name: "result".to_string(),
                data_type: IrType::String,
                direction: IrPinDirection::Output,
            
                container_kind: None,
                structure_id: None,}],

            local_variables: Vec::new(),
        };

        assert!(
            emit_function_signature(&function).is_err(),
            "Pawn не должен возвращать массив как scalar return value"
        );
    }

    #[test]
    fn formats_rotator_and_transform_literals() {
        assert_eq!(
            format_pawn_literal(IrType::Rotator, "10, 20, 30").unwrap(),
            "{10.0, 20.0, 30.0}"
        );

        assert_eq!(
            format_pawn_literal(
                IrType::Transform,
                "1, 2, 3, 10, 20, 30, 1, 1, 1"
            ).unwrap(),
            "{1.0, 2.0, 3.0, 10.0, 20.0, 30.0, 1.0, 1.0, 1.0}"
        );

        assert!(format_pawn_literal(IrType::Rotator, "1, 2, 3, 4").is_err());
        assert!(format_pawn_literal(IrType::Transform, "1, 2, 3").is_ok());
    }

    #[test]
    fn emits_rotator_and_transform_variable_storage() {
        let rotator = IrVariable {
            id: "var_rotation".to_string(),
            name: "rotation".to_string(),
            data_type: IrType::Rotator,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: None,
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: None,
        };

        assert_eq!(
            emit_variable_declaration(&rotator).unwrap(),
            "new Float:rotation[3] = {0.0, 0.0, 0.0};"
        );

        let transform = IrVariable {
            id: "var_transform".to_string(),
            name: "transform".to_string(),
            data_type: IrType::Transform,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: None,
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: None,
        };

        assert_eq!(
            emit_variable_declaration(&transform).unwrap(),
            "new Float:transform[9] = {0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0};"
        );
    }

}
