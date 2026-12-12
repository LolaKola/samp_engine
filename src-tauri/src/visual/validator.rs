use std::path::Path;

use crate::diagnostics::{Diagnostic, DiagnosticCode, DiagnosticSeverity, DiagnosticSource};

use crate::{
    MAX_VISUAL_GRAPH_CONNECTIONS, MAX_VISUAL_GRAPH_FUNCTIONS, MAX_VISUAL_GRAPH_ID_BYTES,
    MAX_VISUAL_GRAPH_NODES, MAX_VISUAL_GRAPH_PINS, MAX_VISUAL_GRAPH_STRING_BYTES,
    MAX_VISUAL_GRAPH_VARIABLES,
};

pub const MAX_VISUAL_GRAPH_BYTES: usize = 8 * 1024 * 1024;

/// Машинные коды диагностики Visual Validator.
pub const VISUAL_EXTENSION_DIAGNOSTIC_CODE: &str = "VISUAL_GRAPH_EXTENSION_INVALID";
pub const VISUAL_CONTENT_DIAGNOSTIC_CODE: &str = "VISUAL_GRAPH_CONTENT_INVALID";
pub const VISUAL_TARGET_DIAGNOSTIC_CODE: &str = "VISUAL_GRAPH_TARGET_INVALID";

/// Создаёт структурированную диагностику Visual Validator.
///
/// Все коды здесь являются статическими константами,
/// поэтому создание DiagnosticCode не должно завершаться ошибкой.
fn create_visual_diagnostic(code: &str, message: impl Into<String>) -> Diagnostic {
    let code = DiagnosticCode::new(code).expect("static visual diagnostic code must be valid");

    Diagnostic::new(
        DiagnosticSeverity::Error,
        DiagnosticSource::Visual,
        code,
        message,
    )
}

/// Извлекает необязательный ID графа из JSON.
///
/// ID используется только как дополнительный контекст диагностики.
/// Мы не считаем его обязательным полем старой схемы VisualProject.
///
/// Перед разбором проверяется размер, чтобы не выполнять повторный
/// разбор потенциально слишком большого пользовательского JSON.
fn extract_visual_graph_id(content: &str) -> Option<String> {
    if content.len() > MAX_VISUAL_GRAPH_BYTES {
        return None;
    }

    let value: serde_json::Value = serde_json::from_str(content).ok()?;

    let graph_id = value.get("id")?.as_str()?;

    if graph_id.trim().is_empty() || graph_id.len() > MAX_VISUAL_GRAPH_ID_BYTES {
        return None;
    }

    Some(graph_id.to_owned())
}

pub fn validate_visual_graph_extension(path: &Path) -> Result<(), String> {
    let is_json = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));

    if !is_json {
        return Err("Ожидается JSON-файл визуального графа".into());
    }

    Ok(())
}

/// Структурированная версия проверки расширения Visual Graph.
///
/// Старая функция validate_visual_graph_extension продолжает
/// возвращать Result<(), String> для обратной совместимости.
pub fn validate_visual_graph_extension_diagnostic(path: &Path) -> Result<(), Diagnostic> {
    validate_visual_graph_extension(path)
        .map_err(|message| create_visual_diagnostic(VISUAL_EXTENSION_DIAGNOSTIC_CODE, message))
}

fn visual_graph_field<'a>(
    value: &'a serde_json::Value,
    key: &str,
    context: &str,
) -> Result<&'a serde_json::Value, String> {
    if !value.is_object() {
        return Err(format!("{context} должен быть JSON-объектом"));
    }

    value
        .get(key)
        .ok_or_else(|| format!("Отсутствует обязательное поле {context}.{key}"))
}

fn visual_graph_string_field<'a>(
    value: &'a serde_json::Value,
    key: &str,
    context: &str,
    max_bytes: usize,
    allow_empty: bool,
) -> Result<&'a str, String> {
    let field = visual_graph_field(value, key, context)?;

    let text = field
        .as_str()
        .ok_or_else(|| format!("{context}.{key} должен быть строкой"))?;

    if text.len() > max_bytes || (!allow_empty && text.trim().is_empty()) {
        return Err(format!("Недопустимое значение {context}.{key}"));
    }

    Ok(text)
}

fn visual_graph_optional_string_field(
    value: &serde_json::Value,
    key: &str,
    context: &str,
    max_bytes: usize,
) -> Result<(), String> {
    if value.get(key).is_some() {
        visual_graph_string_field(value, key, context, max_bytes, true)?;
    }

    Ok(())
}

fn visual_graph_array_field<'a>(
    value: &'a serde_json::Value,
    key: &str,
    context: &str,
    max_items: usize,
) -> Result<&'a [serde_json::Value], String> {
    let field = visual_graph_field(value, key, context)?;

    let items = field
        .as_array()
        .ok_or_else(|| format!("{context}.{key} должен быть массивом"))?;

    if items.len() > max_items {
        return Err(format!("Слишком много элементов в {context}.{key}"));
    }

    Ok(items)
}

fn validate_visual_graph_pin(
    pin: &serde_json::Value,
    context: &str,
) -> Result<(String, String, String), String> {
    let id = visual_graph_string_field(pin, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    visual_graph_string_field(pin, "name", context, 256, false)?;

    let pin_type = visual_graph_string_field(pin, "type", context, 32, false)?;

    if !matches!(
        pin_type,
        "exec" | "boolean" | "integer" | "float" | "string" | "vector" | "vector2d"
    ) {
        return Err(format!("Неизвестный тип пина: {context}"));
    }

    let direction = visual_graph_string_field(pin, "direction", context, 16, false)?;

    if !matches!(direction, "input" | "output") {
        return Err(format!("Недопустимое направление пина: {context}"));
    }

    Ok((id.to_string(), pin_type.to_string(), direction.to_string()))
}

fn validate_visual_graph_pin_array(
    value: &serde_json::Value,
    key: &str,
    context: &str,
) -> Result<(), String> {
    let pins = visual_graph_array_field(value, key, context, MAX_VISUAL_GRAPH_PINS)?;

    let mut ids = std::collections::HashSet::new();

    for (index, pin) in pins.iter().enumerate() {
        let pin_context = format!("{context}.{key}[{index}]");
        let (id, _, _) = validate_visual_graph_pin(pin, &pin_context)?;

        if !ids.insert(id) {
            return Err(format!("Повторяющийся ID пина: {pin_context}"));
        }
    }

    Ok(())
}

fn validate_visual_graph_variable(
    variable: &serde_json::Value,
    context: &str,
    expected_scope: &str,
    variable_ids: &mut std::collections::HashSet<String>,
) -> Result<(), String> {
    let id = visual_graph_string_field(variable, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    if !variable_ids.insert(id.to_string()) {
        return Err(format!("Повторяющийся ID переменной: {context}"));
    }

    visual_graph_string_field(variable, "name", context, 256, false)?;

    let variable_type = visual_graph_string_field(variable, "type", context, 32, false)?;

    if !matches!(
        variable_type,
        "exec" | "boolean" | "integer" | "float" | "string" | "vector" | "vector2d"
    ) {
        return Err(format!("Неизвестный тип переменной: {context}"));
    }

    let scope = visual_graph_string_field(variable, "scope", context, 16, false)?;

    if scope != expected_scope {
        return Err(format!("Недопустимая область переменной: {context}"));
    }

    visual_graph_optional_string_field(variable, "functionId", context, MAX_VISUAL_GRAPH_ID_BYTES)?;

    visual_graph_optional_string_field(
        variable,
        "defaultValue",
        context,
        MAX_VISUAL_GRAPH_STRING_BYTES,
    )?;

    Ok(())
}

fn validate_visual_graph_graph(
    graph: &serde_json::Value,
    context: &str,
    total_nodes: &mut usize,
    total_connections: &mut usize,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    *total_nodes = total_nodes
        .checked_add(nodes.len())
        .ok_or_else(|| "Слишком много узлов визуального графа".to_string())?;

    if *total_nodes > MAX_VISUAL_GRAPH_NODES {
        return Err("Превышено общее количество узлов визуального графа".into());
    }

    let mut node_index = std::collections::HashMap::<
        String,
        std::collections::HashMap<String, (String, String)>,
    >::new();

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let id =
            visual_graph_string_field(node, "id", &node_context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        visual_graph_string_field(&node, "kind", &node_context, 128, false)?;
        visual_graph_string_field(&node, "title", &node_context, 256, false)?;

        visual_graph_optional_string_field(
            node,
            "subtitle",
            &node_context,
            MAX_VISUAL_GRAPH_STRING_BYTES,
        )?;

        for coordinate in ["x", "y"] {
            let field = visual_graph_field(node, coordinate, &node_context)?;

            let number = field
                .as_f64()
                .ok_or_else(|| format!("{node_context}.{coordinate} должен быть числом"))?;

            if !number.is_finite() {
                return Err(format!(
                    "{node_context}.{coordinate} содержит некорректное число"
                ));
            }
        }

        visual_graph_optional_string_field(
            node,
            "varId",
            &node_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
        )?;

        visual_graph_optional_string_field(
            node,
            "functionId",
            &node_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
        )?;

        let pins = visual_graph_array_field(node, "pins", &node_context, MAX_VISUAL_GRAPH_PINS)?;

        let mut pin_index = std::collections::HashMap::new();

        for (pin_number, pin) in pins.iter().enumerate() {
            let pin_context = format!("{node_context}.pins[{pin_number}]");
            let (pin_id, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

            if pin_index.insert(pin_id, (pin_type, direction)).is_some() {
                return Err(format!("Повторяющийся ID пина: {pin_context}"));
            }
        }

        if let Some(pin_values) = node.get("pinValues") {
            let values = pin_values
                .as_object()
                .ok_or_else(|| format!("{node_context}.pinValues должен быть объектом"))?;

            if values.len() > MAX_VISUAL_GRAPH_PINS {
                return Err(format!("Слишком много значений пинов: {node_context}"));
            }

            for (pin_id, pin_value) in values {
                if pin_id.is_empty() || pin_id.len() > MAX_VISUAL_GRAPH_ID_BYTES {
                    return Err(format!("Недопустимый ID в {node_context}.pinValues"));
                }

                // Значение может принадлежать только реально существующему пину.
                if !pin_index.contains_key(pin_id) {
                    return Err(format!(
                        "Значение ссылается на неизвестный пин: {node_context}.pinValues"
                    ));
                }

                let text = pin_value
                    .as_str()
                    .ok_or_else(|| format!("Значение пина должно быть строкой: {node_context}"))?;

                if text.len() > MAX_VISUAL_GRAPH_STRING_BYTES {
                    return Err(format!("Слишком длинное значение пина: {node_context}"));
                }
            }
        }

        if node_index.insert(id.to_string(), pin_index).is_some() {
            return Err(format!("Повторяющийся ID узла: {node_context}"));
        }
    }

    let connections =
        visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;

    *total_connections = total_connections
        .checked_add(connections.len())
        .ok_or_else(|| "Слишком много связей визуального графа".to_string())?;

    if *total_connections > MAX_VISUAL_GRAPH_CONNECTIONS {
        return Err("Превышено общее количество связей визуального графа".into());
    }

    let mut connection_ids = std::collections::HashSet::new();

    // Один входной пин может иметь только одно подключение.
    // Это соответствует правилам Frontend tryConnect().
    let mut connected_inputs = std::collections::HashSet::<(String, String)>::new();

    for (index, connection) in connections.iter().enumerate() {
        let connection_context = format!("{context}.connections[{index}]");

        let id = visual_graph_string_field(
            connection,
            "id",
            &connection_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        if !connection_ids.insert(id.to_string()) {
            return Err(format!("Повторяющийся ID связи: {connection_context}"));
        }

        let from_node = visual_graph_string_field(
            connection,
            "fromNode",
            &connection_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let from_pin = visual_graph_string_field(
            connection,
            "fromPin",
            &connection_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let to_node = visual_graph_string_field(
            connection,
            "toNode",
            &connection_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let to_pin = visual_graph_string_field(
            connection,
            "toPin",
            &connection_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        // Соединение узла с самим собой не поддерживается Visual Graph.
        if from_node == to_node {
            return Err(format!(
                "Узел не может соединяться сам с собой: {connection_context}"
            ));
        }

        let source_pins = node_index
            .get(from_node)
            .ok_or_else(|| format!("Не найден исходный узел: {connection_context}"))?;

        let target_pins = node_index
            .get(to_node)
            .ok_or_else(|| format!("Не найден целевой узел: {connection_context}"))?;

        let source = source_pins
            .get(from_pin)
            .ok_or_else(|| format!("Не найден исходный пин: {connection_context}"))?;

        let target = target_pins
            .get(to_pin)
            .ok_or_else(|| format!("Не найден целевой пин: {connection_context}"))?;

        if source.1 != "output" || target.1 != "input" {
            return Err(format!(
                "Неверное направление пинов связи: {connection_context}"
            ));
        }

        if source.0 != target.0 {
            return Err(format!(
                "Типы пинов связи не совпадают: {connection_context}"
            ));
        }

        // Каждый входной пин принимает максимум одно соединение.
        // Иначе JSON сможет содержать состояние, которое Frontend
        // не позволяет создать через tryConnect().
        let input_key = (to_node.to_string(), to_pin.to_string());

        if !connected_inputs.insert(input_key) {
            return Err(format!(
                "Входной пин имеет несколько соединений: {connection_context}"
            ));
        }
    }

    Ok(())
}

// ============================================================================
// GRAPH REFERENCES
// ============================================================================

/// Проверяет ссылки узлов на переменные и функции.
///
/// Правила:
/// - Event Graph может обращаться только к глобальным переменным;
/// - Function Graph может обращаться к глобальным и собственным локальным
///   переменным;
/// - локальные переменные другой функции недоступны;
/// - var_get / var_set обязаны иметь varId;
/// - functionId должен указывать на существующую функцию;
/// - пользовательский Function Call обязан иметь functionId;
/// - нативный вызов subtitle="native" может не иметь functionId.
fn validate_graph_node_references(
    graph: &serde_json::Value,
    context: &str,
    current_function_id: Option<&str>,
    global_variable_ids: &std::collections::HashSet<String>,
    local_variable_owners: &std::collections::HashMap<String, String>,
    function_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(
        graph,
        "nodes",
        context,
        MAX_VISUAL_GRAPH_NODES,
    )?;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let kind = visual_graph_string_field(
            node,
            "kind",
            &node_context,
            128,
            false,
        )?;

        // --------------------------------------------------------------------
        // VARIABLE REFERENCES
        // --------------------------------------------------------------------

        match node.get("varId") {
            Some(value) => {
                let variable_id = value
                    .as_str()
                    .ok_or_else(|| {
                        format!(
                            "{node_context}.varId должен быть строкой"
                        )
                    })?;

                if variable_id.trim().is_empty() {
                    return Err(format!(
                        "{node_context}.varId не может быть пустым"
                    ));
                }

                if !matches!(kind, "var_get" | "var_set") {
                    return Err(format!(
                        "Узел {node_context} содержит varId, \
                         но не является Get/Set Variable"
                    ));
                }

                // Глобальные переменные доступны из любого графа.
                if global_variable_ids.contains(variable_id) {
                    // Ссылка корректна.
                } else if let Some(owner_function_id) =
                    local_variable_owners.get(variable_id)
                {
                    // Локальная переменная доступна только в своём графе.
                    if current_function_id != Some(owner_function_id.as_str()) {
                        return Err(format!(
                            "Локальная переменная {variable_id} \
                             недоступна из {node_context}"
                        ));
                    }
                } else {
                    return Err(format!(
                        "Неизвестная переменная {variable_id}: {node_context}"
                    ));
                }
            }

            None if matches!(kind, "var_get" | "var_set") => {
                return Err(format!(
                    "Узел {node_context} не содержит обязательный varId"
                ));
            }

            None => {}
        }

        // --------------------------------------------------------------------
        // FUNCTION REFERENCES
        // --------------------------------------------------------------------

        match node.get("functionId") {
            Some(value) => {
                let function_id = value
                    .as_str()
                    .ok_or_else(|| {
                        format!(
                            "{node_context}.functionId должен быть строкой"
                        )
                    })?;

                if function_id.trim().is_empty() {
                    return Err(format!(
                        "{node_context}.functionId не может быть пустым"
                    ));
                }

                if kind != "call" {
                    return Err(format!(
                        "Узел {node_context} содержит functionId, \
                         но не является Function Call"
                    ));
                }

                if !function_ids.contains(function_id) {
                    return Err(format!(
                        "Неизвестная функция {function_id}: {node_context}"
                    ));
                }
            }

            // Нативный Pawn-вызов создаётся через addNativeCall()
            // и имеет subtitle="native", но не имеет functionId.
            //
            // Обычный Function Call обязан ссылаться на функцию проекта.
            None if kind == "call" => {
                let subtitle = node
                    .get("subtitle")
                    .and_then(serde_json::Value::as_str);

                if subtitle != Some("native") {
                    return Err(format!(
                        "Function Call {node_context} \
                         не содержит обязательный functionId"
                    ));
                }
            }

            None => {}
        }
    }

    Ok(())
}

pub fn validate_visual_graph_content(content: &str) -> Result<(), String> {
    if content.len() > MAX_VISUAL_GRAPH_BYTES {
        return Err("Размер визуального графа превышает 8 MiB".into());
    }

    let value: serde_json::Value =
        serde_json::from_str(content).map_err(|e| format!("Некорректный JSON: {e}"))?;

    if !value.is_object() || value.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err("Неподдерживаемый формат визуального графа".into());
    }

    visual_graph_string_field(&value, "name", "project", 256, false)?;

    let mut variable_ids = std::collections::HashSet::new();
    let mut function_ids = std::collections::HashSet::new();

    let mut total_variables = 0usize;

    let globals =
        visual_graph_array_field(&value, "globals", "project", MAX_VISUAL_GRAPH_VARIABLES)?;

    for (index, variable) in globals.iter().enumerate() {
        validate_visual_graph_variable(
            variable,
            &format!("project.globals[{index}]"),
            "global",
            &mut variable_ids,
        )?;

        total_variables += 1;
    }

    let mut total_nodes = 0usize;
    let mut total_connections = 0usize;

    let event_graph = visual_graph_field(&value, "eventGraph", "project")?;

    validate_visual_graph_graph(
        event_graph,
        "project.eventGraph",
        &mut total_nodes,
        &mut total_connections,
    )?;

    let functions =
        visual_graph_array_field(&value, "functions", "project", MAX_VISUAL_GRAPH_FUNCTIONS)?;

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let id =
            visual_graph_string_field(function, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        if !function_ids.insert(id.to_string()) {
            return Err(format!("Повторяющийся ID функции: {context}"));
        }

        visual_graph_string_field(&function, "name", &context, 256, false)?;

        validate_visual_graph_pin_array(&function, "inputs", &context)?;
        validate_visual_graph_pin_array(&function, "outputs", &context)?;

        validate_visual_graph_graph(function, &context, &mut total_nodes, &mut total_connections)?;

        let local_variables = visual_graph_array_field(
            function,
            "localVariables",
            &context,
            MAX_VISUAL_GRAPH_VARIABLES,
        )?;

        total_variables = total_variables
            .checked_add(local_variables.len())
            .ok_or_else(|| "Слишком много переменных".to_string())?;

        if total_variables > MAX_VISUAL_GRAPH_VARIABLES {
            return Err("Превышено общее количество переменных".into());
        }

        for (variable_index, variable) in local_variables.iter().enumerate() {
            validate_visual_graph_variable(
                variable,
                &format!("{context}.localVariables[{variable_index}]"),
                "local",
                &mut variable_ids,
            )?;
        }
    }

    // ------------------------------------------------------------------------
    // 7. BUILD VARIABLE OWNERSHIP INDEX
    // ------------------------------------------------------------------------

    // Глобальные переменные разрешены во всех графах.
    let mut global_variable_ids =
        std::collections::HashSet::<String>::new();

    for (index, variable) in globals.iter().enumerate() {
        let context = format!("project.globals[{index}]");

        let variable_id = visual_graph_string_field(
            variable,
            "id",
            &context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        global_variable_ids.insert(variable_id.to_string());
    }

    // Для каждой локальной переменной запоминаем владельца.
    //
    // variable_id -> function_id
    //
    // Это не позволяет обращаться к локальным переменным
    // из Event Graph и других Function Graph.
    let mut local_variable_owners =
        std::collections::HashMap::<String, String>::new();

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let function_id = visual_graph_string_field(
            function,
            "id",
            &context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let local_variables = visual_graph_array_field(
            function,
            "localVariables",
            &context,
            MAX_VISUAL_GRAPH_VARIABLES,
        )?;

        for (variable_index, variable) in local_variables.iter().enumerate() {
            let variable_context =
                format!("{context}.localVariables[{variable_index}]");

            let variable_id = visual_graph_string_field(
                variable,
                "id",
                &variable_context,
                MAX_VISUAL_GRAPH_ID_BYTES,
                false,
            )?;

            // functionId у локальной переменной необязателен
            // для старой JSON-схемы, но если присутствует,
            // обязан совпадать с реальным владельцем.
            if let Some(owner_value) = variable.get("functionId") {
                let owner_id = owner_value
                    .as_str()
                    .ok_or_else(|| {
                        format!(
                            "{variable_context}.functionId должен быть строкой"
                        )
                    })?;

                if owner_id != function_id {
                    return Err(format!(
                        "Локальная переменная {variable_id} \
                         ссылается на другую функцию: {variable_context}"
                    ));
                }
            }

            local_variable_owners.insert(
                variable_id.to_string(),
                function_id.to_string(),
            );
        }
    }

    // ------------------------------------------------------------------------
    // 8. VALIDATE EVENT GRAPH REFERENCES
    // ------------------------------------------------------------------------

    validate_graph_node_references(
        event_graph,
        "project.eventGraph",
        None,
        &global_variable_ids,
        &local_variable_owners,
        &function_ids,
    )?;

    // ------------------------------------------------------------------------
    // 9. VALIDATE FUNCTION GRAPH REFERENCES
    // ------------------------------------------------------------------------

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let function_id = visual_graph_string_field(
            function,
            "id",
            &context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        validate_graph_node_references(
            function,
            &context,
            Some(function_id),
            &global_variable_ids,
            &local_variable_owners,
            &function_ids,
        )?;
    }

    Ok(())
}

/// Структурированная версия проверки содержимого Visual Graph.
///
/// Преобразует старую строковую ошибку в Diagnostic.
///
/// Существующая проверка сохраняет своё поведение:
/// - тот же формат JSON;
/// - те же ограничения;
/// - те же проверки соединений;
/// - тот же текст ошибок.
///
/// Позиция исходного кода намеренно не создаётся:
/// текущий валидатор не хранит source mapping и не знает
/// точное расположение ошибки внутри исходного JSON.
pub fn validate_visual_graph_content_diagnostic(content: &str) -> Result<(), Diagnostic> {
    validate_visual_graph_content(content).map_err(|message| {
        let diagnostic = create_visual_diagnostic(VISUAL_CONTENT_DIAGNOSTIC_CODE, message);

        match extract_visual_graph_id(content) {
            Some(graph_id) => diagnostic.with_graph_context(graph_id, None),
            None => diagnostic,
        }
    })
}

pub fn validate_visual_graph_target(path: &Path, allow_missing: bool) -> Result<(), String> {
    validate_visual_graph_extension(path)?;

    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                return Err("Символические ссылки для JSON-графов запрещены".into());
            }

            if !metadata.is_file() {
                return Err("Путь JSON-графа должен быть обычным файлом".into());
            }

            Ok(())
        }
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Не удалось проверить JSON-граф: {error}")),
    }
}

/// Структурированная версия проверки целевого файла Visual Graph.
///
/// Поддерживает те же правила:
/// - JSON расширение;
/// - запрет символических ссылок;
/// - проверка обычного файла;
/// - возможность разрешить отсутствующий файл.
pub fn validate_visual_graph_target_diagnostic(
    path: &Path,
    allow_missing: bool,
) -> Result<(), Diagnostic> {
    validate_visual_graph_target(path, allow_missing)
        .map_err(|message| create_visual_diagnostic(VISUAL_TARGET_DIAGNOSTIC_CODE, message))
}

#[cfg(test)]
mod visual_graph_io_tests {
    use super::*;

    fn valid_visual_graph() -> String {
        serde_json::json!({
            "version": 1,
            "name": "Test Graph",
            "globals": [],
            "eventGraph": {
                "nodes": [
                    {
                        "id": "node_out",
                        "kind": "event_init",
                        "title": "Init",
                        "x": 80.0,
                        "y": 80.0,
                        "pins": [
                            {
                                "id": "pin_out",
                                "name": "Then",
                                "type": "exec",
                                "direction": "output"
                            }
                        ],
                        "pinValues": {}
                    },
                    {
                        "id": "node_in",
                        "kind": "custom",
                        "title": "Target",
                        "x": 200.0,
                        "y": 80.0,
                        "pins": [
                            {
                                "id": "pin_in",
                                "name": "In",
                                "type": "exec",
                                "direction": "input"
                            }
                        ]
                    }
                ],
                "connections": [
                    {
                        "id": "connection_1",
                        "fromNode": "node_out",
                        "fromPin": "pin_out",
                        "toNode": "node_in",
                        "toPin": "pin_in"
                    }
                ]
            },
            "functions": []
        })
        .to_string()
    }

    /// Валидный проект с одной функцией и локальной переменной.
    fn graph_with_local_variable() -> serde_json::Value {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["functions"] = serde_json::json!([
            {
                "id": "fn_test",
                "name": "TestFunction",
                "inputs": [],
                "outputs": [],
                "nodes": [
                    {
                        "id": "node_local_get",
                        "kind": "var_get",
                        "title": "Get",
                        "subtitle": "score",
                        "x": 240.0,
                        "y": 80.0,
                        "varId": "var_score",
                        "pins": [
                            {
                                "id": "pin_score",
                                "name": "score",
                                "type": "integer",
                                "direction": "output"
                            }
                        ],
                        "pinValues": {}
                    }
                ],
                "connections": [],
                "localVariables": [
                    {
                        "id": "var_score",
                        "name": "score",
                        "type": "integer",
                        "scope": "local",
                        "functionId": "fn_test",
                        "defaultValue": "0"
                    }
                ]
            }
        ]);

        value
    }

    #[test]
    fn accepts_json_graph_extension_case_insensitive() {
        assert!(validate_visual_graph_extension(Path::new("graph.json")).is_ok());
        assert!(validate_visual_graph_extension(Path::new("graph.JSON")).is_ok());
    }

    #[test]
    fn rejects_non_json_graph_extension() {
        assert!(validate_visual_graph_extension(Path::new("graph.txt")).is_err());
        assert!(validate_visual_graph_extension(Path::new("graph.exe")).is_err());
    }

    #[test]
    fn accepts_supported_visual_graph_version() {
        assert!(validate_visual_graph_content(&valid_visual_graph()).is_ok());
    }

    #[test]
    fn rejects_missing_graph_arrays() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"] = serde_json::json!("not-an-array");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_invalid_pin_type() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["pins"][0]["type"] = serde_json::json!("unknown");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_duplicate_node_ids() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][1]["id"] = serde_json::json!("node_out");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_dangling_connections() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["connections"][0]["toNode"] = serde_json::json!("missing_node");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_self_connected_nodes() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["connections"][0]["toNode"] = serde_json::json!("node_out");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(result.is_err(), "Узел не должен соединяться сам с собой");
    }

    #[test]
    fn rejects_multiple_connections_to_same_input_pin() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        let mut duplicate = value["eventGraph"]["connections"][0].clone();

        duplicate["id"] = serde_json::json!("connection_2");

        value["eventGraph"]["connections"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Один входной пин не должен принимать несколько соединений"
        );
    }

    #[test]
    fn rejects_pin_values_referencing_unknown_pins() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["pinValues"] = serde_json::json!({
            "missing_pin": "123"
        });

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "pinValues не должен ссылаться на отсутствующие пины"
        );
    }

    #[test]
    fn rejects_connections_with_wrong_pin_direction() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][1]["pins"][0]["direction"] = serde_json::json!("output");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_connections_with_incompatible_pin_types() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][1]["pins"][0]["type"] = serde_json::json!("string");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_invalid_node_coordinates() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["x"] = serde_json::json!("not-a-number");

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn accepts_bundled_default_graph() {
        assert!(validate_visual_graph_content(include_str!("../default_graph.json")).is_ok());
    }

    #[test]
    fn rejects_invalid_visual_graph_json() {
        assert!(validate_visual_graph_content("{invalid json").is_err());
        assert!(validate_visual_graph_content(r#"{"version":2}"#).is_err());
        assert!(validate_visual_graph_content("[]").is_err());
    }

    #[test]
    fn rejects_oversized_visual_graph() {
        let content = " ".repeat(MAX_VISUAL_GRAPH_BYTES + 1);

        assert!(validate_visual_graph_content(&content).is_err());
    }

    // ---------------------------------------------------------
    // Graph reference integrity tests
    // ---------------------------------------------------------

    #[test]
    fn accepts_local_variable_reference_inside_owner_function() {
        let value = graph_with_local_variable();

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Функция должна иметь доступ к собственной локальной переменной"
        );
    }

    #[test]
    fn rejects_local_variable_reference_from_event_graph() {
        let mut value = graph_with_local_variable();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("var_get");

        value["eventGraph"]["nodes"][0]["varId"] =
            serde_json::json!("var_score");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Event Graph не должен иметь доступ к локальным переменным"
        );
    }

    #[test]
    fn rejects_local_variable_reference_from_another_function() {
        let mut value = graph_with_local_variable();

        value["functions"].as_array_mut().unwrap().push(
            serde_json::json!({
                "id": "fn_second",
                "name": "SecondFunction",
                "inputs": [],
                "outputs": [],
                "nodes": [
                    {
                        "id": "node_foreign_get",
                        "kind": "var_get",
                        "title": "Get",
                        "subtitle": "score",
                        "x": 240.0,
                        "y": 80.0,
                        "varId": "var_score",
                        "pins": [
                            {
                                "id": "pin_foreign_score",
                                "name": "score",
                                "type": "integer",
                                "direction": "output"
                            }
                        ],
                        "pinValues": {}
                    }
                ],
                "connections": [],
                "localVariables": []
            }),
        );

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Одна функция не должна использовать локальную переменную другой функции"
        );
    }

    #[test]
    fn accepts_global_variable_reference_from_event_graph() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_global",
                "name": "globalScore",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("var_get");

        value["eventGraph"]["nodes"][0]["varId"] =
            serde_json::json!("var_global");

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Event Graph должен иметь доступ к глобальным переменным"
        );
    }

    #[test]
    fn rejects_unknown_variable_reference() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("var_get");

        value["eventGraph"]["nodes"][0]["varId"] =
            serde_json::json!("missing_variable");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Нельзя ссылаться на несуществующую переменную"
        );
    }

    #[test]
    fn rejects_variable_node_without_variable_id() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("var_get");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Get Variable обязан содержать varId"
        );
    }

    #[test]
    fn rejects_local_variable_with_foreign_owner_id() {
        let mut value = graph_with_local_variable();

        value["functions"][0]["localVariables"][0]["functionId"] =
            serde_json::json!("fn_somewhere_else");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "functionId локальной переменной должен совпадать с владельцем"
        );
    }

    #[test]
    fn accepts_valid_function_reference() {
        let mut value = graph_with_local_variable();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] =
            serde_json::json!("Function");

        value["eventGraph"]["nodes"][0]["functionId"] =
            serde_json::json!("fn_test");

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Function Call должен принимать ссылку на существующую функцию"
        );
    }

    #[test]
    fn rejects_unknown_function_reference() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] =
            serde_json::json!("Function");

        value["eventGraph"]["nodes"][0]["functionId"] =
            serde_json::json!("missing_function");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Нельзя вызывать функцию, которой нет в проекте"
        );
    }

    #[test]
    fn rejects_function_call_without_function_id() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] =
            serde_json::json!("Function");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Обычный Function Call обязан иметь functionId"
        );
    }

    #[test]
    fn accepts_native_call_without_function_id() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] =
            serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] =
            serde_json::json!("native");

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Нативные Pawn-вызовы не обязаны иметь functionId"
        );
    }

    #[test]
    fn rejects_function_reference_on_non_call_node() {
        let mut value = graph_with_local_variable();

        value["eventGraph"]["nodes"][0]["functionId"] =
            serde_json::json!("fn_test");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "functionId разрешён только для Function Call"
        );
    }

    // ---------------------------------------------------------
    // Diagnostics adapter tests
    // ---------------------------------------------------------

    #[test]
    fn diagnostic_adapter_accepts_valid_graph() {
        assert!(validate_visual_graph_content_diagnostic(&valid_visual_graph()).is_ok());
    }

    #[test]
    fn diagnostic_adapter_converts_invalid_json() {
        let diagnostic = validate_visual_graph_content_diagnostic("{invalid json").unwrap_err();

        assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);

        assert_eq!(diagnostic.source, DiagnosticSource::Visual);

        assert_eq!(diagnostic.code.as_str(), VISUAL_CONTENT_DIAGNOSTIC_CODE);

        assert!(
            diagnostic.message.starts_with("Некорректный JSON:"),
            "Получено неожиданное сообщение: {}",
            diagnostic.message
        );

        assert!(diagnostic.location.is_none());
    }

    #[test]
    fn diagnostic_adapter_converts_invalid_graph_structure() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["x"] = serde_json::json!("not-a-number");

        let diagnostic = validate_visual_graph_content_diagnostic(&value.to_string()).unwrap_err();

        assert_eq!(diagnostic.code.as_str(), VISUAL_CONTENT_DIAGNOSTIC_CODE);

        assert!(
            diagnostic.message.contains("должен быть числом"),
            "Получено неожиданное сообщение: {}",
            diagnostic.message
        );
    }

    #[test]
    fn diagnostic_adapter_attaches_graph_id() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["id"] = serde_json::json!("graph_123");

        value["eventGraph"]["nodes"][0]["x"] = serde_json::json!("invalid");

        let diagnostic = validate_visual_graph_content_diagnostic(&value.to_string()).unwrap_err();

        assert!(diagnostic.belongs_to_graph("graph_123"));
        assert!(diagnostic.node_id.is_none());
    }

    #[test]
    fn diagnostic_adapter_ignores_invalid_graph_id() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["id"] = serde_json::json!("A".repeat(MAX_VISUAL_GRAPH_ID_BYTES + 1));

        value["eventGraph"]["nodes"][0]["x"] = serde_json::json!("invalid");

        let diagnostic = validate_visual_graph_content_diagnostic(&value.to_string()).unwrap_err();

        assert!(diagnostic.graph_id.is_none());
    }

    #[test]
    fn diagnostic_adapter_does_not_parse_oversized_graph_for_id() {
        let content = " ".repeat(MAX_VISUAL_GRAPH_BYTES + 1);

        let diagnostic = validate_visual_graph_content_diagnostic(&content).unwrap_err();

        assert_eq!(diagnostic.code.as_str(), VISUAL_CONTENT_DIAGNOSTIC_CODE);

        assert!(diagnostic.message.contains("превышает 8 MiB"));

        assert!(diagnostic.graph_id.is_none());
    }

    #[test]
    fn extension_diagnostic_adapter_returns_structured_error() {
        let diagnostic =
            validate_visual_graph_extension_diagnostic(Path::new("graph.txt")).unwrap_err();

        assert_eq!(diagnostic.source, DiagnosticSource::Visual);

        assert_eq!(diagnostic.code.as_str(), VISUAL_EXTENSION_DIAGNOSTIC_CODE);

        assert!(diagnostic.message.contains("JSON"));
    }

    #[test]
    fn target_diagnostic_adapter_returns_structured_error() {
        let diagnostic =
            validate_visual_graph_target_diagnostic(Path::new("graph.txt"), false).unwrap_err();

        assert_eq!(diagnostic.source, DiagnosticSource::Visual);

        assert_eq!(diagnostic.code.as_str(), VISUAL_TARGET_DIAGNOSTIC_CODE);

        assert!(diagnostic.message.contains("JSON"));
    }
}
