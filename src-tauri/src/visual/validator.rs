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

    if pin_type == "wildcard" && !context.contains(".nodes[") {
        return Err(format!("Wildcard запрещён в сигнатурах и переменных: {context}"));
    }

    if !matches!(
        pin_type,
        "exec" | "boolean" | "integer" | "float" | "string" | "vector" | "vector2d" | "rotator" | "transform" | "wildcard"
    ) {
        return Err(format!("Неизвестный тип пина: {context}"));
    }

    let direction = visual_graph_string_field(pin, "direction", context, 16, false)?;

    if !matches!(direction, "input" | "output") {
        return Err(format!("Недопустимое направление пина: {context}"));
    }

    // Container Kind — часть ABI Data Pin, а не визуальная подсказка.
    // Старые проекты без поля сохраняют scalar-контракт.
    if let Some(container_kind) = pin.get("containerKind") {
        let container_kind = container_kind
            .as_str()
            .ok_or_else(|| format!("containerKind пина должен быть строкой: {context}"))?;
        if !matches!(container_kind, "array" | "structure") {
            return Err(format!("Недопустимый containerKind Data Pin: {context}"));
        }
        if pin_type == "exec" {
            return Err(format!("Exec Pin не может передавать контейнерную ссылку: {context}"));
        }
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

/// Проверяет Macro ABI как единую сигнатуру, а не два независимых списка.
/// ID уникальны точно, а имена — без учёта регистра между входами и выходами.
fn validate_visual_macro_signature(
    macro_asset: &serde_json::Value,
    context: &str,
) -> Result<(), String> {
    let inputs = visual_graph_array_field(macro_asset, "inputs", context, MAX_VISUAL_GRAPH_PINS)?;
    let outputs = visual_graph_array_field(macro_asset, "outputs", context, MAX_VISUAL_GRAPH_PINS)?;
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();

    for (key, pins, expected_direction) in [
        ("inputs", inputs, "input"),
        ("outputs", outputs, "output"),
    ] {
        for (index, pin) in pins.iter().enumerate() {
            let pin_context = format!("{context}.{key}[{index}]");
            let (id, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;
            let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

            if pin_type == "exec" {
                return Err(format!("Exec не допускается в Macro Data ABI: {pin_context}"));
            }
            if direction != expected_direction {
                return Err(format!("Неверное направление Macro ABI пина: {pin_context}"));
            }
            if !ids.insert(id.to_string()) {
                return Err(format!("Повторяющийся ID Macro ABI пина: {pin_context}"));
            }
            if !names.insert(name.to_ascii_lowercase()) {
                return Err(format!("Повторяющееся имя Macro ABI пина: {pin_context}"));
            }
        }
    }

    let pure = macro_asset
        .get("pure")
        .map(|value| value.as_bool().ok_or_else(|| format!("{context}.pure должен быть boolean")))
        .transpose()?
        .unwrap_or(false);
    if pure && outputs.is_empty() {
        return Err(format!("Pure Macro должен иметь минимум один выход: {context}"));
    }

    Ok(())
}

fn validate_visual_graph_variable(
    variable: &serde_json::Value,
    context: &str,
    expected_scope: &str,
    variable_ids: &mut std::collections::HashSet<String>,
    known_struct_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let id = visual_graph_string_field(variable, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    if !variable_ids.insert(id.to_string()) {
        return Err(format!("Повторяющийся ID переменной: {context}"));
    }

    visual_graph_string_field(variable, "name", context, 256, false)?;

    let variable_type = visual_graph_string_field(variable, "type", context, 32, false)?;

    if !matches!(
        variable_type,
        "exec" | "boolean" | "integer" | "float" | "string" | "vector" | "vector2d" | "rotator" | "transform"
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

    // Старые проекты без containerKind мигрируют по наличию arrayCapacity.
    let container_kind = variable
        .get("containerKind")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| {
            if variable.get("arrayCapacity").is_some() { "array" } else { "single" }
        });

    if !matches!(container_kind, "single" | "array" | "map" | "structure") {
        return Err(format!("Неизвестный тип контейнера Blueprint Variable: {context}"));
    }

    if container_kind == "single" && variable.get("arrayCapacity").is_some() {
        return Err(format!("Single Variable не может содержать arrayCapacity: {context}"));
    }

    if container_kind == "array" && variable.get("arrayCapacity").is_none() {
        return Err(format!("Array Variable должен иметь arrayCapacity для текущего Pawn ABI: {context}"));
    }

    if container_kind == "structure" {
        let structure_id = visual_graph_string_field(variable, "structureId", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
        if !known_struct_ids.contains(structure_id) {
            return Err(format!("Structure Variable ссылается на неизвестную Blueprint Struct: {context}"));
        }
        if variable.get("defaultValue").is_some()
            || variable.get("arrayDefaultValues").and_then(serde_json::Value::as_array).is_some_and(|values| !values.is_empty())
        {
            return Err(format!("Structure Variable содержит несовместимые scalar defaults: {context}"));
        }
        if let Some(capacity) = variable.get("arrayCapacity") {
            let capacity = capacity.as_u64().ok_or_else(|| format!("arrayCapacity должен быть положительным целым числом: {context}"))?;
            if capacity == 0 || capacity > 4096 {
                return Err(format!("Capacity массива Blueprint Struct должна находиться в диапазоне 1..=4096: {context}"));
            }
        }
    } else if variable.get("structureId").is_some() {
        return Err(format!("structureId допустим только для Structure Variable: {context}"));
    }

    if let Some(key_type) = variable.get("mapKeyType") {
        let key_type = key_type.as_str().ok_or_else(|| format!("mapKeyType должен быть строкой: {context}"))?;
        if !matches!(key_type, "boolean" | "integer" | "float" | "string") {
            return Err(format!("Недопустимый тип ключа Map: {context}"));
        }
    }

    // Map имеет отдельный bounded-контракт и не может смешивать metadata
    // с Array/Structure/Scalar defaults.
    if container_kind == "map" {
        let key_type = variable.get("mapKeyType")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("Map Variable должен содержать mapKeyType: {context}"))?;
        if !matches!(key_type, "boolean" | "integer" | "float" | "string") {
            return Err(format!("Недопустимый тип ключа Map: {context}"));
        }

        let capacity = variable.get("mapCapacity")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| format!("Map Variable должен содержать положительный mapCapacity: {context}"))?;
        if capacity == 0 || capacity > 4096 {
            return Err(format!("mapCapacity должен находиться в диапазоне 1..=4096: {context}"));
        }

        if !matches!(variable_type, "boolean" | "integer" | "float" | "string") {
            return Err(format!("Map Value Type должен быть Boolean, Integer, Float или String: {context}"));
        }

        if variable.get("arrayCapacity").is_some()
            || variable.get("arrayDefaultValues").is_some()
            || variable.get("structureId").is_some()
            || variable.get("defaultValue").is_some()
        {
            return Err(format!("Map Variable содержит несовместимые Array/Structure/Scalar metadata: {context}"));
        }

        // Конфигурация Map уже валидируется, но Pawn Codegen не включаем,
        // пока backend не генерирует Key/Value storage и операции целиком.
        return Err(format!("Контейнер 'map' пока не поддерживается Pawn Codegen: {context}"));
    }

    if variable.get("mapCapacity").is_some() || variable.get("mapKeyType").is_some() {
        return Err(format!("mapCapacity и mapKeyType допустимы только для Map Variable: {context}"));
    }

    if let Some(structure_id) = variable.get("structureId") {
        let structure_id = structure_id.as_str().ok_or_else(|| format!("structureId должен быть строкой: {context}"))?;
        if structure_id.trim().is_empty() || structure_id.len() > MAX_VISUAL_GRAPH_ID_BYTES {
            return Err(format!("Недопустимый structureId: {context}"));
        }
    }

    if let Some(defaults) = variable.get("arrayDefaultValues") {
        let defaults = defaults.as_array().ok_or_else(|| format!("arrayDefaultValues должен быть массивом: {context}"))?;
        if defaults.len() > 4096 || defaults.iter().any(|value| value.as_str().is_none_or(|value| value.len() > MAX_VISUAL_GRAPH_STRING_BYTES)) {
            return Err(format!("Недопустимые значения arrayDefaultValues: {context}"));
        }
    }

    // Если arrayCapacity задана, тип переменной становится типом элемента.
    if let Some(capacity) = variable.get("arrayCapacity") {
        let capacity = capacity.as_u64().ok_or_else(|| {
            format!("arrayCapacity должен быть положительным целым числом: {context}")
        })?;
        if capacity == 0 || capacity > 4096 {
            return Err(format!("arrayCapacity должен находиться в диапазоне 1..=4096: {context}"));
        }
        if !matches!(
            variable_type,
            "boolean" | "integer" | "float" | "string" | "vector"
                | "vector2d" | "rotator" | "transform"
        ) {
            return Err(format!("Недопустимый тип элемента Blueprint Array: {context}"));
        }
        if variable.get("defaultValue").is_some() {
            return Err(format!("Blueprint Array не поддерживает scalar defaultValue: {context}"));
        }
        if let Some(defaults) = variable.get("arrayDefaultValues").and_then(serde_json::Value::as_array) {
            if defaults.len() > capacity as usize {
                return Err(format!("arrayDefaultValues превышает Capacity массива: {context}"));
            }
        }
    } else if variable.get("arrayDefaultValues").and_then(serde_json::Value::as_array).is_some_and(|values| !values.is_empty()) {
        return Err(format!("arrayDefaultValues допустим только для Array Variable: {context}"));
    }

    Ok(())
}

/// Проверяет декларации пользовательских Blueprint Struct.
fn validate_visual_graph_structs(
    structs: &[serde_json::Value],
) -> Result<std::collections::HashSet<String>, String> {
    if structs.len() > MAX_VISUAL_GRAPH_VARIABLES {
        return Err("Превышено количество Blueprint Struct".into());
    }

    let mut struct_ids = std::collections::HashSet::<String>::new();
    let mut struct_names = std::collections::HashSet::<String>::new();

    for (index, structure) in structs.iter().enumerate() {
        let context = format!("project.structs[{index}]");
        let id = visual_graph_string_field(
            structure,
            "id",
            &context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;
        let name = visual_graph_string_field(structure, "name", &context, 256, false)?;

        if !struct_ids.insert(id.to_string()) {
            return Err(format!("Повторяющийся ID Blueprint Struct: {context}"));
        }

        insert_visual_symbol_name(
            &mut struct_names,
            name,
            &context,
            "Blueprint Struct",
        )?;

        let fields = visual_graph_array_field(
            structure,
            "fields",
            &context,
            MAX_VISUAL_GRAPH_PINS,
        )?;

        let mut field_ids = std::collections::HashSet::<String>::new();
        let mut field_names = std::collections::HashSet::<String>::new();

        for (field_index, field) in fields.iter().enumerate() {
            let field_context = format!("{context}.fields[{field_index}]");
            let field_id = visual_graph_string_field(
                field,
                "id",
                &field_context,
                MAX_VISUAL_GRAPH_ID_BYTES,
                false,
            )?;
            let field_name =
                visual_graph_string_field(field, "name", &field_context, 256, false)?;
            let field_type =
                visual_graph_string_field(field, "type", &field_context, 32, false)?;

            if !field_ids.insert(field_id.to_string()) {
                return Err(format!("Повторяющийся ID поля Blueprint Struct: {field_context}"));
            }

            insert_visual_symbol_name(
                &mut field_names,
                field_name,
                &field_context,
                "поля Blueprint Struct",
            )?;

            if !matches!(
                field_type,
                "boolean" | "integer" | "float" | "string" | "vector"
                    | "vector2d" | "rotator" | "transform"
            ) {
                return Err(format!(
                    "Недопустимый тип поля Blueprint Struct {field_type}: {field_context}"
                ));
            }
        }
    }

    Ok(struct_ids)
}

/// Сравнивает типовую идентичность Structure Handle.
/// Legacy-графы без structureId остаются совместимыми, но если ID
/// указан хотя бы с одной стороны, обе стороны обязаны совпадать.
fn validate_structure_handle_identity(
    source_structure_id: Option<&str>,
    target_structure_id: Option<&str>,
) -> Result<(), &'static str> {
    match (source_structure_id, target_structure_id) {
        (None, None) => Ok(()),
        (Some(source), Some(target)) if source == target => Ok(()),
        (Some(_), Some(_)) => Err("Structure Handle ссылаются на разные Blueprint Struct"),
        _ => Err("Structure Handle должен иметь одинаковый structureId с обеих сторон"),
    }
}

fn validate_visual_graph_graph(
    graph: &serde_json::Value,
    context: &str,
    known_struct_ids: &std::collections::HashSet<String>,
    total_nodes: &mut usize,
    total_connections: &mut usize,
    depth: usize,
) -> Result<(), String> {
    const MAX_NESTED_GRAPH_DEPTH: usize = 64;
    if depth > MAX_NESTED_GRAPH_DEPTH {
        return Err(format!("{context}: превышена максимальная глубина вложенных Macro/Collapsed Graph"));
    }

    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    *total_nodes = total_nodes
        .checked_add(nodes.len())
        .ok_or_else(|| "Слишком много узлов визуального графа".to_string())?;

    if *total_nodes > MAX_VISUAL_GRAPH_NODES {
        return Err("Превышено общее количество узлов визуального графа".into());
    }

    let mut node_index = std::collections::HashMap::<
        String,
        std::collections::HashMap<String, (String, String, String)>,
    >::new();
    let mut node_kinds = std::collections::HashMap::<String, String>::new();
    // Идентичность Struct хранится отдельно, чтобы не менять legacy tuple pin-index.
    let mut structure_pin_ids = std::collections::HashMap::<(String, String), String>::new();

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let id =
            visual_graph_string_field(node, "id", &node_context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        let node_kind = visual_graph_string_field(&node, "kind", &node_context, 128, false)?;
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

        visual_graph_optional_string_field(
            node,
            "macroId",
            &node_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
        )?;
        if node.get("macroId").is_some() && node_kind != "macro_call" {
            return Err(format!("Узел {node_context} содержит macroId, но не является Macro Call"));
        }

        let pins = visual_graph_array_field(node, "pins", &node_context, MAX_VISUAL_GRAPH_PINS)?;

        let mut pin_index = std::collections::HashMap::new();

        for (pin_number, pin) in pins.iter().enumerate() {
            let pin_context = format!("{node_context}.pins[{pin_number}]");
            let (pin_id, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

            if pin_type == "wildcard"
                && !((node_kind == "format_string" && direction == "input")
                    || node_kind.starts_with("array_")
                    || matches!(node_kind, "collapsed_nodes" | "macro"))
            {
                return Err(format!(
                    "Wildcard разрешён только на входных аргументах Format String и Array Operations: {pin_context}"
                ));
            }

            let container_kind = pin
                .get("containerKind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if !container_kind.is_empty() && !matches!(container_kind, "array" | "structure") {
                return Err(format!("Неизвестный containerKind пина: {pin_context}"));
            }
            if container_kind == "array" {
                let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;
                let valid_array_pin =
                    (node_kind.starts_with("array_") && direction == "input" && name.eq_ignore_ascii_case("array"))
                    || (matches!(node_kind, "var_get" | "var_set") && pin_type != "exec")
                    || matches!(node_kind, "collapsed_nodes" | "macro");
                if !valid_array_pin {
                    return Err(format!("containerKind=array недопустим для этого пина: {pin_context}"));
                }
            }

            if container_kind == "structure" {
                let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;
                let valid_structure_pin =
                    (matches!(node_kind, "var_get" | "var_set") && pin_type != "exec")
                    || (node_kind.starts_with("struct_") && pin_type != "exec" && !name.is_empty())
                    || matches!(node_kind, "collapsed_nodes" | "macro");
                if !valid_structure_pin {
                    return Err(format!("containerKind=structure недопустим для этого пина: {pin_context}"));
                }
            }

            if pin.get("structureId").is_some() {
                if container_kind != "structure" {
                    return Err(format!("structureId разрешён только для Structure Handle: {pin_context}"));
                }
                let structure_id = visual_graph_string_field(
                    pin,
                    "structureId",
                    &pin_context,
                    MAX_VISUAL_GRAPH_ID_BYTES,
                    false,
                )?;
                if !known_struct_ids.contains(structure_id) {
                    return Err(format!(
                        "Structure Handle ссылается на неизвестную Blueprint Struct: {pin_context}"
                    ));
                }
                structure_pin_ids.insert((id.to_string(), pin_id.clone()), structure_id.to_string());
            }

            if pin_index.insert(pin_id, (pin_type, direction, container_kind.to_string())).is_some() {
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
                let Some((_, _, container_kind)) = pin_index.get(pin_id) else {
                    return Err(format!(
                        "Значение ссылается на неизвестный пин: {node_context}.pinValues"
                    ));
                };
                if !container_kind.is_empty() {
                    return Err(format!(
                        "Container handle не может содержать literal pinValue: {node_context}.pinValues"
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

        // Macro Graph и Collapse to Nodes обязаны иметь проверяемый вложенный граф.
        // Валидация рекурсивна: лимиты узлов/связей общие для всего проекта.
        let has_nested_graph = node.get("nestedGraph").is_some();
        let has_nested_mappings = node.get("nestedPinMappings").is_some();
        if matches!(node_kind, "macro" | "collapsed_nodes") {
            let nested_graph = node
                .get("nestedGraph")
                .ok_or_else(|| format!("{node_context}: отсутствует nestedGraph"))?;
            let mappings = node
                .get("nestedPinMappings")
                .and_then(serde_json::Value::as_object)
                .ok_or_else(|| format!("{node_context}: nestedPinMappings должен быть объектом"))?;

            if mappings.len() != pin_index.len() {
                return Err(format!(
                    "{node_context}: каждый внешний пин контейнера должен иметь ровно одно внутреннее соответствие"
                ));
            }

            let nested_nodes = visual_graph_array_field(
                nested_graph,
                "nodes",
                &format!("{node_context}.nestedGraph"),
                MAX_VISUAL_GRAPH_NODES,
            )?;
            let mut mapped_inner_pins = std::collections::HashSet::<(String, String)>::new();

            for (outer_pin_id, mapping) in mappings {
                let Some((outer_type, outer_direction, outer_container)) = pin_index.get(outer_pin_id) else {
                    return Err(format!("{node_context}: mapping ссылается на неизвестный внешний пин"));
                };
                let inner_node_id = mapping
                    .get("nodeId")
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("{node_context}: mapping.nodeId должен быть непустой строкой"))?;
                let inner_pin_id = mapping
                    .get("pinId")
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("{node_context}: mapping.pinId должен быть непустой строкой"))?;

                if !mapped_inner_pins.insert((inner_node_id.to_string(), inner_pin_id.to_string())) {
                    return Err(format!("{node_context}: один внутренний пин назначен нескольким внешним пинам"));
                }

                let inner_node = nested_nodes.iter().find(|candidate| {
                    candidate.get("id").and_then(serde_json::Value::as_str) == Some(inner_node_id)
                }).ok_or_else(|| format!("{node_context}: mapping ссылается на неизвестную внутреннюю ноду"))?;
                let inner_pins = visual_graph_array_field(
                    inner_node,
                    "pins",
                    &format!("{node_context}.nestedGraph.nodes"),
                    MAX_VISUAL_GRAPH_PINS,
                )?;
                let inner_pin = inner_pins.iter().find(|candidate| {
                    candidate.get("id").and_then(serde_json::Value::as_str) == Some(inner_pin_id)
                }).ok_or_else(|| format!("{node_context}: mapping ссылается на неизвестный внутренний пин"))?;

                let inner_type = inner_pin.get("type").and_then(serde_json::Value::as_str).unwrap_or_default();
                let inner_direction = inner_pin.get("direction").and_then(serde_json::Value::as_str).unwrap_or_default();
                let inner_container = inner_pin.get("containerKind").and_then(serde_json::Value::as_str).unwrap_or_default();
                let outer_pin = pins.iter().find(|candidate| {
                    candidate.get("id").and_then(serde_json::Value::as_str) == Some(outer_pin_id.as_str())
                }).ok_or_else(|| format!("{node_context}: внешний пин отсутствует"))?;
                let outer_structure = outer_pin.get("structureId").and_then(serde_json::Value::as_str);
                let inner_structure = inner_pin.get("structureId").and_then(serde_json::Value::as_str);

                if outer_type != inner_type
                    || outer_direction != inner_direction
                    || outer_container != inner_container
                    || outer_structure != inner_structure
                {
                    return Err(format!("{node_context}: интерфейс Macro/Collapsed Graph не совпадает с внутренним пином"));
                }
            }

            validate_visual_graph_graph(
                nested_graph,
                &format!("{node_context}.nestedGraph"),
                known_struct_ids,
                total_nodes,
                total_connections,
                depth + 1,
            )?;
        } else if has_nested_graph || has_nested_mappings {
            return Err(format!("{node_context}: вложенный граф разрешён только для macro/collapsed_nodes"));
        }

        if node_index.insert(id.to_string(), pin_index).is_some() {
            return Err(format!("Повторяющийся ID узла: {node_context}"));
        }
        node_kinds.insert(id.to_string(), node_kind.to_string());
    }

    let connections =
        visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;

    *total_connections = total_connections
        .checked_add(connections.len())
        .ok_or_else(|| "Слишком много связей визуального графа".to_string())?;

    if *total_connections > MAX_VISUAL_GRAPH_CONNECTIONS {
        return Err("Превышено общее количество связей визуального графа".into());
    }

    // Выводим тип элемента каждого Array Operation из подключённого Array Get.
    // Wildcard Element/Value/Item должен иметь тот же тип в JSON Validator,
    // Frontend Connection Resolver и Rust IR Lowering.
    let mut array_element_types = std::collections::HashMap::<String, String>::new();

    for connection in connections {
        let Some(from_node) = connection.get("fromNode").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(from_pin) = connection.get("fromPin").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(to_node) = connection.get("toNode").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(to_pin) = connection.get("toPin").and_then(serde_json::Value::as_str) else {
            continue;
        };

        let source_kind = node_kinds.get(from_node).map(String::as_str).unwrap_or_default();
        let target_kind = node_kinds.get(to_node).map(String::as_str).unwrap_or_default();
        if source_kind != "var_get" || !target_kind.starts_with("array_") {
            continue;
        }

        let source_pin = node_index.get(from_node).and_then(|pins| pins.get(from_pin));
        let target_pin = node_index.get(to_node).and_then(|pins| pins.get(to_pin));

        if let (Some(source_pin), Some(target_pin)) = (source_pin, target_pin) {
            if source_pin.2 == "array" && target_pin.2 == "array" && source_pin.0 != "exec" && source_pin.0 != "wildcard" {
                array_element_types.insert(to_node.to_string(), source_pin.0.clone());
            }
        }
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

        let source_node_kind = node_kinds
            .get(from_node)
            .map(String::as_str)
            .unwrap_or_default();
        let target_node_kind = node_kinds
            .get(to_node)
            .map(String::as_str)
            .unwrap_or_default();

        // Wildcard Output Array Operation разрешается типом подключённого массива.
        let source_type = if source.0 == "wildcard" && source_node_kind.starts_with("array_") {
            array_element_types
                .get(from_node)
                .map(String::as_str)
                .unwrap_or(source.0.as_str())
        } else {
            source.0.as_str()
        };

        // Item/Value wildcard Input также становится строгим после выбора массива.
        // Сам Array handle остаётся ссылкой на контейнер и не превращается в scalar.
        let target_type = if target.0 == "wildcard"
            && target.2.is_empty()
            && target_node_kind.starts_with("array_")
        {
            array_element_types
                .get(to_node)
                .map(String::as_str)
                .unwrap_or(target.0.as_str())
        } else {
            target.0.as_str()
        };

        let wildcard_input = target_type == "wildcard" && source_type != "exec";

        if source_type != target_type && !wildcard_input {
            return Err(format!(
                "Типы пинов связи не совпадают: {connection_context} ({source_type} -> {target_type})"
            ));
        }

        // Контейнерные ссылки совместимы только с таким же видом handle.
        // Это блокирует случайное соединение Structure/Array со scalar и друг с другом.
        if source.2 != target.2 {
            return Err(format!(
                "Несовместимые container handles ({} -> {}): {connection_context}",
                if source.2.is_empty() { "single" } else { source.2.as_str() },
                if target.2.is_empty() { "single" } else { target.2.as_str() }
            ));
        }

        if source.2 == "structure" {
            let source_structure_id = structure_pin_ids
                .get(&(from_node.to_string(), from_pin.to_string()))
                .map(String::as_str);
            let target_structure_id = structure_pin_ids
                .get(&(to_node.to_string(), to_pin.to_string()))
                .map(String::as_str);
            validate_structure_handle_identity(source_structure_id, target_structure_id)
                .map_err(|message| format!("{message}: {connection_context}"))?;
        }

        if source_type == "wildcard" {
            return Err(format!(
                "Wildcard не может быть источником данных: {connection_context}"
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
/// Проверяет строгий контракт ссылки Array через Data Pin.
/// Legacy varId допускается только как совместимый формат старых графов.
fn validate_array_node_reference(
    graph: &serde_json::Value,
    node: &serde_json::Value,
    context: &str,
    array_variable_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let kind = visual_graph_string_field(node, "kind", context, 128, false)?;
    if !kind.starts_with("array_") {
        return Ok(());
    }

    // Array всегда приходит через Data Pin: varId на самой операции запрещён.
    if node.get("varId").is_some() {
        return Err(format!("{context}: Array Operation не должен хранить прямой Variable ID; подключите Data Pin Array"));
    }

    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;
    let array_pins = pins.iter().filter(|pin| {
        pin.get("name").and_then(serde_json::Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case("array"))
            && pin.get("direction").and_then(serde_json::Value::as_str) == Some("input")
    }).collect::<Vec<_>>();

    if array_pins.len() != 1 {
        return Err(format!("{context}: Array Operation должен иметь ровно один входной Data Pin Array"));
    }
    let array_pin = array_pins[0];
    let array_pin_id = visual_graph_string_field(array_pin, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
    let array_type = visual_graph_string_field(array_pin, "type", context, 32, false)?;
    if array_type == "exec" {
        return Err(format!("{context}: вход Array не может иметь тип Exec"));
    }

    let connections = visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;
    let matching = connections.iter().filter(|edge| {
        edge.get("toNode").and_then(serde_json::Value::as_str)
            == node.get("id").and_then(serde_json::Value::as_str)
            && edge.get("toPin").and_then(serde_json::Value::as_str) == Some(array_pin_id)
    }).collect::<Vec<_>>();

    if matching.len() != 1 {
        return Err(format!("{context}: Array Operation требует ровно одно подключение к входу Array"));
    }

    let edge = matching[0];
    let source_node_id = visual_graph_string_field(edge, "fromNode", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
    let source_pin_id = visual_graph_string_field(edge, "fromPin", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;
    let source = nodes.iter().find(|candidate| {
        candidate.get("id").and_then(serde_json::Value::as_str) == Some(source_node_id)
    }).ok_or_else(|| format!("{context}: источник Array connection не существует"))?;

    if source.get("kind").and_then(serde_json::Value::as_str) != Some("var_get") {
        return Err(format!("{context}: Array должен подключаться непосредственно к Array Variable Get"));
    }
    let source_variable_id =
        visual_graph_string_field(source, "varId", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    if !array_variable_ids.contains(source_variable_id) {
        return Err(format!(
            "{context}: источник {} не является Blueprint Array Variable",
            source_variable_id
        ));
    }

    let source_pins = visual_graph_array_field(source, "pins", context, MAX_VISUAL_GRAPH_PINS)?;
    let source_pin = source_pins.iter().find(|pin| {
        pin.get("id").and_then(serde_json::Value::as_str) == Some(source_pin_id)
    }).ok_or_else(|| format!("{context}: выходной Pin источника Array не существует"))?;

    if source_pin.get("direction").and_then(serde_json::Value::as_str) != Some("output") {
        return Err(format!("{context}: Array должен получать значение с Output Pin"));
    }
    let source_type = source_pin.get("type").and_then(serde_json::Value::as_str).unwrap_or_default();
    if source_type == "exec" || source_type == "wildcard" {
        return Err(format!("{context}: источник Array должен иметь конкретный тип элемента"));
    }
    if array_type != "wildcard" && source_type != array_type {
        return Err(format!("{context}: тип Array Operation не совпадает с типом Array Variable"));
    }

    // Подключённые wildcard-параметры операции обязаны совпадать с типом элементов массива.
    // Неподключённые параметры типизируются Lowering по тому же Array handle.
    for (pin_index, candidate_pin) in pins.iter().enumerate() {
        let candidate_context = format!("{context}.pins[{pin_index}]");
        let candidate_id = visual_graph_string_field(
            candidate_pin,
            "id",
            &candidate_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;
        if candidate_id == array_pin_id {
            continue;
        }

        let candidate_type = visual_graph_string_field(candidate_pin, "type", &candidate_context, 32, false)?;
        let candidate_direction = visual_graph_string_field(candidate_pin, "direction", &candidate_context, 16, false)?;
        if candidate_type != "wildcard" || candidate_direction != "input" {
            continue;
        }

        let Some(element_edge) = connections.iter().find(|edge| {
            edge.get("toNode").and_then(serde_json::Value::as_str)
                == node.get("id").and_then(serde_json::Value::as_str)
                && edge.get("toPin").and_then(serde_json::Value::as_str) == Some(candidate_id)
        }) else {
            continue;
        };

        let element_source_node_id = visual_graph_string_field(
            element_edge,
            "fromNode",
            &candidate_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;
        let element_source_pin_id = visual_graph_string_field(
            element_edge,
            "fromPin",
            &candidate_context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;
        let element_source_node = nodes.iter().find(|candidate| {
            candidate.get("id").and_then(serde_json::Value::as_str) == Some(element_source_node_id)
        }).ok_or_else(|| format!("{candidate_context}: источник элемента Array не существует"))?;
        let element_source_pins = visual_graph_array_field(
            element_source_node,
            "pins",
            &candidate_context,
            MAX_VISUAL_GRAPH_PINS,
        )?;
        let element_source_pin = element_source_pins.iter().find(|pin| {
            pin.get("id").and_then(serde_json::Value::as_str) == Some(element_source_pin_id)
        }).ok_or_else(|| format!("{candidate_context}: выходной пин элемента Array не существует"))?;
        let element_source_type = visual_graph_string_field(
            element_source_pin,
            "type",
            &candidate_context,
            32,
            false,
        )?;

        if element_source_type != source_type {
            return Err(format!(
                "{candidate_context}: тип параметра не совпадает с типом элементов Array"
            ));
        }
    }

    Ok(())
}

fn validate_graph_node_references(
    graph: &serde_json::Value,
    context: &str,
    current_function_id: Option<&str>,
    global_variable_ids: &std::collections::HashSet<String>,
    local_variable_owners: &std::collections::HashMap<String, String>,
    function_ids: &std::collections::HashSet<String>,
    array_variable_ids: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let kind = visual_graph_string_field(node, "kind", &node_context, 128, false)?;

        validate_array_node_reference(graph, node, &node_context, array_variable_ids)?;

        // --------------------------------------------------------------------
        // VARIABLE REFERENCES
        // --------------------------------------------------------------------

        match node.get("varId") {
            Some(value) => {
                let variable_id = value
                    .as_str()
                    .ok_or_else(|| format!("{node_context}.varId должен быть строкой"))?;

                if variable_id.trim().is_empty() {
                    return Err(format!("{node_context}.varId не может быть пустым"));
                }

                if !matches!(kind, "var_get" | "var_set")
                    && !kind.starts_with("array_")
                {
                    return Err(format!(
                        "Узел {node_context} содержит varId, \
                         но не является Variable или Array Node"
                    ));
                }

                // Глобальные переменные доступны из любого графа.
                if global_variable_ids.contains(variable_id) {
                    // Ссылка корректна.
                } else if let Some(owner_function_id) = local_variable_owners.get(variable_id) {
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
                    .ok_or_else(|| format!("{node_context}.functionId должен быть строкой"))?;

                if function_id.trim().is_empty() {
                    return Err(format!("{node_context}.functionId не может быть пустым"));
                }

                if kind != "call" {
                    return Err(format!(
                        "Узел {node_context} содержит functionId, \
                         но не является Function Call"
                    ));
                }

                if !function_ids.contains(function_id) {
                    return Err(format!("Неизвестная функция {function_id}: {node_context}"));
                }
            }

            // Нативный Pawn-вызов создаётся через addNativeCall()
            // и имеет subtitle="native", но не имеет functionId.
            //
            // Обычный Function Call обязан ссылаться на функцию проекта.
            None if kind == "call" => {
                let subtitle = node.get("subtitle").and_then(serde_json::Value::as_str);

                if !matches!(subtitle, Some("native" | "function")) {
                    return Err(format!(
                        "Function Call {node_context} не содержит обязательный functionId"
                    ));
                }
            }

            None => {}
        }
    }

    Ok(())
}

// ============================================================================
// FUNCTION SIGNATURE CONTRACTS
// ============================================================================

/// Описание интерфейса пользовательской функции.
///
/// Сохраняем только данные, необходимые для проверки:
/// - имени функции;
/// - входных параметров;
/// - выходных параметров.
///
/// Pin ID здесь не используется: ID пинов определения функции
/// и ID пинов отдельных Call nodes являются разными сущностями.
#[derive(Debug, Clone)]
struct VisualFunctionContract {
    name: String,

    /// Pure Function не использует Exec Call ABI.
    pure: bool,

    inputs: Vec<(String, String)>,

    outputs: Vec<(String, String)>,
}

/// Читает и проверяет сигнатуру функции.
///
/// expected_direction:
/// - inputs -> input;
/// - outputs -> output.
///
/// Exec-пины не являются параметрами Pawn-функций.
fn read_visual_function_signature(
    function: &serde_json::Value,
    key: &str,
    context: &str,
    expected_direction: &str,
) -> Result<Vec<(String, String)>, String> {
    let pins = visual_graph_array_field(function, key, context, MAX_VISUAL_GRAPH_PINS)?;

    let mut names = std::collections::HashSet::<String>::new();
    let mut result = Vec::with_capacity(pins.len());

    for (index, pin) in pins.iter().enumerate() {
        let pin_context = format!("{context}.{key}[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

        if direction != expected_direction {
            return Err(format!(
                "Неверное направление параметра {pin_context}: \
                 ожидалось {expected_direction}, получено {direction}"
            ));
        }

        if pin_type == "exec" {
            return Err(format!(
                "Exec не может использоваться как параметр Pawn-функции: \
                 {pin_context}"
            ));
        }

        // Pawn не должен получать повторяющиеся имена параметров.
        // Сравниваем без учёта ASCII-регистра.
        let normalized_name = name.to_ascii_lowercase();

        if !names.insert(normalized_name) {
            return Err(format!("Повторяющееся имя параметра {name}: {pin_context}"));
        }

        result.push((name.to_string(), pin_type));
    }

    Ok(result)
}

/// Формирует ожидаемый набор пинов узла.
///
/// Каждая запись:
/// (name, type, direction)
fn expected_visual_node_pin(
    name: &str,
    pin_type: &str,
    direction: &str,
) -> (String, String, String) {
    (
        name.to_string(),
        pin_type.to_string(),
        direction.to_string(),
    )
}

/// Добавляет сигнатуру параметров в ожидаемое описание пинов.
fn append_visual_signature_pins(
    target: &mut Vec<(String, String, String)>,
    signature: &[(String, String)],
    direction: &str,
) {
    for (name, pin_type) in signature {
        target.push(expected_visual_node_pin(name, pin_type, direction));
    }
}

/// Строит ожидаемую структуру Function Call.
///
/// Impure:
/// In -> Inputs -> Then -> Outputs
///
/// Pure:
/// Inputs -> Outputs
fn expected_visual_function_call_pins(
    contract: &VisualFunctionContract,
) -> Vec<(String, String, String)> {
    let mut expected = Vec::new();

    if !contract.pure {
        expected.push(expected_visual_node_pin("In", "exec", "input"));
    }

    append_visual_signature_pins(&mut expected, &contract.inputs, "input");

    if !contract.pure {
        expected.push(expected_visual_node_pin("Then", "exec", "output"));
    }

    append_visual_signature_pins(&mut expected, &contract.outputs, "output");

    expected
}

/// Строит ожидаемую структуру Entry node.
///
/// Entry передаёт входные параметры функции наружу:
/// - Exec Then: output;
/// - каждый входной параметр: output.
fn expected_visual_function_entry_pins(
    contract: &VisualFunctionContract,
) -> Vec<(String, String, String)> {
    let mut expected = Vec::new();

    expected.push(expected_visual_node_pin("Then", "exec", "output"));

    append_visual_signature_pins(&mut expected, &contract.inputs, "output");

    expected
}

/// Строит ожидаемую структуру Return node.
///
/// Return получает выходные значения:
/// - Exec In: input;
/// - каждый выход функции: input.
fn expected_visual_function_return_pins(
    contract: &VisualFunctionContract,
) -> Vec<(String, String, String)> {
    let mut expected = Vec::new();

    expected.push(expected_visual_node_pin("In", "exec", "input"));

    append_visual_signature_pins(&mut expected, &contract.outputs, "input");

    expected
}

/// Проверяет точное соответствие пинов узла ожидаемому интерфейсу.
///
/// Проверяются:
/// - количество пинов;
/// - порядок;
/// - имена;
/// - типы;
/// - направления.
///
/// Порядок важен: Codegen использует порядок параметров
/// при формировании аргументов Pawn-функции.
fn validate_visual_node_pin_layout(
    node: &serde_json::Value,
    context: &str,
    expected: &[(String, String, String)],
) -> Result<(), String> {
    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;

    if pins.len() != expected.len() {
        return Err(format!(
            "Неверное количество пинов {context}: \
             ожидалось {}, получено {}",
            expected.len(),
            pins.len()
        ));
    }

    for (index, (actual, expected)) in pins.iter().zip(expected.iter()).enumerate() {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, actual_type, actual_direction) = validate_visual_graph_pin(actual, &pin_context)?;

        let actual_name = visual_graph_string_field(actual, "name", &pin_context, 256, false)?;

        let (expected_name, expected_type, expected_direction) = expected;

        if actual_name != expected_name.as_str() {
            return Err(format!(
                "Неверное имя пина {pin_context}: \
                 ожидалось {expected_name}, получено {actual_name}"
            ));
        }

        if actual_type.as_str() != expected_type.as_str() {
            return Err(format!(
                "Неверный тип пина {pin_context}: \
                 ожидалось {expected_type}, получено {actual_type}"
            ));
        }

        if actual_direction.as_str() != expected_direction.as_str() {
            return Err(format!(
                "Неверное направление пина {pin_context}: \
                 ожидалось {expected_direction}, получено {actual_direction}"
            ));
        }
    }

    Ok(())
}

/// Проверяет вариативные Math / Logic Nodes.
///
/// Контракт:
/// - минимум два Input Pin;
/// - A и B являются базовыми пинами;
/// - C, D, E... помечаются dynamic = true;
/// - все входы имеют один тип;
/// - последний пин является единственным Output Pin.
///
/// Разрешено максимум восемь входов.
fn validate_visual_variadic_node_pin_layout(
    node: &serde_json::Value,
    context: &str,
    expected_input_type: &str,
    expected_output_type: &str,
    expected_output_name: &str,
) -> Result<(), String> {
    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;

    if !(3..=9).contains(&pins.len()) {
        return Err(format!(
            "Неверное количество пинов вариативной ноды {context}: \
             требуется от двух до восьми входов и один выход"
        ));
    }

    let input_count = pins.len() - 1;

    // ------------------------------------------------------------------------
    // INPUT PINS: A, B, C, D...
    // ------------------------------------------------------------------------

    for (index, pin) in pins.iter().take(input_count).enumerate() {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, actual_type, actual_direction) = validate_visual_graph_pin(pin, &pin_context)?;

        let actual_name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

        let expected_name = char::from(b'A' + index as u8).to_string();

        if actual_name != expected_name {
            return Err(format!(
                "Неверное имя входного пина {pin_context}: \
                 ожидалось {expected_name}, получено {actual_name}"
            ));
        }

        if actual_type != expected_input_type {
            return Err(format!(
                "Неверный тип пина {pin_context}: \
                 ожидалось {expected_input_type}, получено {actual_type}"
            ));
        }

        if actual_direction != "input" {
            return Err(format!("Пин {pin_context} должен иметь направление input"));
        }

        let dynamic = pin
            .get("dynamic")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);

        // A и B нельзя помечать динамическими.
        // Все дополнительные входы обязаны иметь dynamic = true.
        let should_be_dynamic = index >= 2;

        if dynamic != should_be_dynamic {
            return Err(format!("Неверный признак dynamic у пина {pin_context}"));
        }
    }

    // ------------------------------------------------------------------------
    // OUTPUT PIN: RESULT
    // ------------------------------------------------------------------------

    let output_index = pins.len() - 1;

    let output = &pins[output_index];

    let output_context = format!("{context}.pins[{output_index}]");

    let (_, actual_type, actual_direction) = validate_visual_graph_pin(output, &output_context)?;

    let actual_name = visual_graph_string_field(output, "name", &output_context, 256, false)?;

    if actual_name != expected_output_name {
        return Err(format!(
            "Неверное имя Output Pin {output_context}: \
             ожидалось {expected_output_name}, получено {actual_name}"
        ));
    }

    if actual_type != expected_output_type {
        return Err(format!(
            "Неверный тип Output Pin {output_context}: \
             ожидалось {expected_output_type}, получено {actual_type}"
        ));
    }

    if actual_direction != "output" {
        return Err(format!(
            "Output Pin {output_context} должен иметь направление output"
        ));
    }

    Ok(())
}

/// Проверяет имя узла и его соответствие функции.
///
/// TypeScript Codegen использует node.title как имя вызываемой функции.
/// Поэтому устаревшее имя нельзя считать безвредным.
fn validate_visual_function_node_title(
    node: &serde_json::Value,
    context: &str,
    contract: &VisualFunctionContract,
) -> Result<(), String> {
    let title = visual_graph_string_field(node, "title", context, 256, false)?;

    if title != contract.name.as_str() {
        return Err(format!(
            "Имя узла {context} не соответствует функции: \
             ожидалось {}, получено {}",
            contract.name, title
        ));
    }

    Ok(())
}

/// Проверяет структуру native Pawn call.
///
/// Ожидаемый формат:
///
/// In
/// Input arguments...
/// Then
/// Ref/out outputs...
/// ReturnValue / Success
///
/// Native parser создаёт выходные ref/out pins перед синтетическим
/// результатом функции. Порядок является частью Codegen ABI.
fn validate_visual_native_call_node(node: &serde_json::Value, context: &str) -> Result<(), String> {
    let title = visual_graph_string_field(node, "title", context, 256, false)?;

    validate_pawn_identifier(title, context)?;

    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;

    if pins.len() < 2 {
        return Err(format!(
            "Native call не содержит обязательные In/Then pins: {context}"
        ));
    }

    // ------------------------------------------------------------------------
    // FIRST PIN: EXEC INPUT
    // ------------------------------------------------------------------------

    let first = &pins[0];
    let first_context = format!("{context}.pins[0]");

    let (_, first_type, first_direction) = validate_visual_graph_pin(first, &first_context)?;

    let first_name = visual_graph_string_field(first, "name", &first_context, 256, false)?;

    if first_name != "In" || first_type != "exec" || first_direction != "input" {
        return Err(format!(
            "Native call должен начинаться с In / exec / input: {context}"
        ));
    }

    // ------------------------------------------------------------------------
    // FIND EXACTLY ONE EXEC OUTPUT
    // ------------------------------------------------------------------------

    let mut exec_output_index = None;

    for (index, pin) in pins.iter().enumerate().skip(1) {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        if pin_type == "exec" && direction == "output" {
            if exec_output_index.replace(index).is_some() {
                return Err(format!(
                    "Native call содержит несколько Exec output pins: {context}"
                ));
            }
        }
    }

    let exec_output_index = exec_output_index
        .ok_or_else(|| format!("Native call не содержит Exec output Then: {context}"))?;

    let exec_output = &pins[exec_output_index];

    let exec_output_context = format!("{context}.pins[{exec_output_index}]");

    let exec_output_name =
        visual_graph_string_field(exec_output, "name", &exec_output_context, 256, false)?;

    if exec_output_name != "Then" {
        return Err(format!(
            "Native call должен использовать Exec output Then: {context}"
        ));
    }

    // ------------------------------------------------------------------------
    // DATA PIN CONTRACTS
    // ------------------------------------------------------------------------

    let mut parameter_names = std::collections::HashSet::<String>::new();

    let mut result_pin: Option<(String, String, usize)> = None;

    for (index, pin) in pins.iter().enumerate().skip(1) {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        // Exec pins разрешены только на позициях:
        // 0 = In
        // exec_output_index = Then
        if pin_type == "exec" {
            if index != exec_output_index {
                return Err(format!(
                    "Недопустимый дополнительный Exec pin Native Call: \
                     {pin_context}"
                ));
            }

            continue;
        }

        // До Then разрешены только input data pins.
        // После Then разрешены только output data pins.
        let expected_direction = if index < exec_output_index {
            "input"
        } else {
            "output"
        };

        if direction != expected_direction {
            return Err(format!(
                "Неверное направление Native Call pin: \
                 ожидалось {expected_direction}, получено {direction}: \
                 {pin_context}"
            ));
        }

        let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

        validate_pawn_identifier(name, &pin_context)?;

        if !parameter_names.insert(name.to_ascii_lowercase()) {
            return Err(format!(
                "Повторяющееся имя Native Call parameter {name}: {pin_context}"
            ));
        }

        // Synthetic result pin всегда последний.
        if direction == "output" && matches!(name, "ReturnValue" | "Success") {
            if result_pin.is_some() {
                return Err(format!(
                    "Native call содержит несколько result pins: {context}"
                ));
            }

            result_pin = Some((name.to_string(), pin_type, index));
        }
    }

    // ------------------------------------------------------------------------
    // RESULT CONTRACT
    // ------------------------------------------------------------------------

    if let Some((name, pin_type, index)) = result_pin {
        if index != pins.len() - 1 {
            return Err(format!(
                "Native call result pin {name} должен быть последним: {context}"
            ));
        }

        if name == "Success" && pin_type != "integer" {
            return Err(format!(
                "Native call Success должен иметь тип integer: {context}"
            ));
        }

        // Pawn не возвращает массивы обычным return.
        if matches!(pin_type.as_str(), "string" | "vector" | "vector2d") {
            return Err(format!(
                "Native call {name} использует недопустимый массивный \
                 return type {pin_type}: {context}"
            ));
        }
    }

    Ok(())
}

/// Проверяет внешний Pawn Function Call из .inc.
///
/// ABI:
/// In -> Inputs -> Then -> ReturnValue -> ref/out.
///
/// У внешней функции нет Function ID проекта,
/// поэтому проверяем её фактическую структуру пинов.
fn validate_visual_external_function_call_node(
    node: &serde_json::Value,
    context: &str,
) -> Result<(), String> {
    let title = visual_graph_string_field(node, "title", context, 256, false)?;

    validate_pawn_identifier(title, context)?;

    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;

    if pins.len() < 2 {
        return Err(format!(
            "External Function Call не содержит In / Then: {context}"
        ));
    }

    // Первый пин обязан быть Exec In.
    let first_context = format!("{context}.pins[0]");

    let (_, first_type, first_direction) = validate_visual_graph_pin(&pins[0], &first_context)?;

    let first_name = visual_graph_string_field(&pins[0], "name", &first_context, 256, false)?;

    if first_name != "In" || first_type != "exec" || first_direction != "input" {
        return Err(format!(
            "External Function Call должен начинаться с In / exec / input: {context}"
        ));
    }

    // Находим единственный Exec Then.
    let mut then_index = None;

    for (index, pin) in pins.iter().enumerate().skip(1) {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        if pin_type == "exec" && direction == "output" {
            if then_index.replace(index).is_some() {
                return Err(format!(
                    "External Function Call содержит несколько Exec Outputs: {context}"
                ));
            }
        }
    }

    let then_index = then_index
        .ok_or_else(|| format!("External Function Call не содержит Exec Then: {context}"))?;

    let then_context = format!("{context}.pins[{then_index}]");

    let then_name =
        visual_graph_string_field(&pins[then_index], "name", &then_context, 256, false)?;

    if then_name != "Then" {
        return Err(format!(
            "External Function Call должен использовать Then: {context}"
        ));
    }

    let mut parameter_names = std::collections::HashSet::<String>::new();

    let mut output_names = Vec::<(String, String, usize)>::new();

    for (index, pin) in pins.iter().enumerate().skip(1) {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        if pin_type == "exec" {
            if index != then_index {
                return Err(format!(
                    "Недопустимый дополнительный Exec Pin: {pin_context}"
                ));
            }

            continue;
        }

        let expected_direction = if index < then_index {
            "input"
        } else {
            "output"
        };

        if direction != expected_direction {
            return Err(format!(
                "Неверное направление External Function Pin: {pin_context}"
            ));
        }

        let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

        validate_pawn_identifier(name, &pin_context)?;

        if !parameter_names.insert(name.to_ascii_lowercase()) {
            return Err(format!(
                "Повторяющийся параметр External Function {name}: {pin_context}"
            ));
        }

        if direction == "output" {
            output_names.push((name.to_string(), pin_type, index));
        }
    }

    // ReturnValue, если он имеется, обязан быть первым Output Pin.
    if let Some((name, pin_type, index)) = output_names
        .iter()
        .find(|(name, _, _)| name == "ReturnValue")
    {
        let first_output_index = output_names.first().map(|(_, _, index)| *index);

        if first_output_index != Some(*index) {
            return Err(format!(
                "External Function ReturnValue должен быть первым Output Pin: {context}"
            ));
        }

        if matches!(pin_type.as_str(), "string" | "vector" | "vector2d") {
            return Err(format!(
                "Pawn Function {name} не может возвращать массивный тип {pin_type}: {context}"
            ));
        }
    }

    Ok(())
}

/// Проверяет Function Call node относительно контракта функции.
fn validate_visual_function_call_node(
    node: &serde_json::Value,
    context: &str,
    contracts: &std::collections::HashMap<String, VisualFunctionContract>,
) -> Result<(), String> {
    let function_id = match node.get("functionId").and_then(serde_json::Value::as_str) {
        Some(function_id) => function_id,

        // Нативный Pawn-вызов не имеет контракта VisualProject.
        None => {
            // Native Pawn call не имеет functionId VisualProject,
            // но обязан соблюдать собственный ABI-контракт.
            let subtitle = node.get("subtitle").and_then(serde_json::Value::as_str);

            if subtitle == Some("native") {
                return validate_visual_native_call_node(node, context);
            }

            if subtitle == Some("function") {
                return validate_visual_external_function_call_node(node, context);
            }

            if subtitle == Some("function") {
                return validate_visual_external_function_call_node(node, context);
            }

            return Err(format!("Function Call {context} не имеет functionId"));
        }
    };

    let contract = contracts
        .get(function_id)
        .ok_or_else(|| format!("Не найден контракт функции {function_id}: {context}"))?;

    validate_visual_function_node_title(node, context, contract)?;

    let expected = expected_visual_function_call_pins(contract);

    validate_visual_node_pin_layout(node, context, &expected)
}

/// Создаёт контракты всех функций проекта.
fn build_visual_function_contracts(
    functions: &[serde_json::Value],
) -> Result<std::collections::HashMap<String, VisualFunctionContract>, String> {
    let mut contracts = std::collections::HashMap::<String, VisualFunctionContract>::new();

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let id =
            visual_graph_string_field(function, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        let name = visual_graph_string_field(function, "name", &context, 256, false)?;

        // Старые VisualProject без pure автоматически считаются Impure.
        let pure = function
            .get("pure")
            .map(|value| {
                value
                    .as_bool()
                    .ok_or_else(|| format!("{context}.pure должен иметь boolean-тип"))
            })
            .transpose()?
            .unwrap_or(false);

        let inputs = read_visual_function_signature(function, "inputs", &context, "input")?;

        let outputs = read_visual_function_signature(function, "outputs", &context, "output")?;

        // Pure Function обязана иметь хотя бы один Data Output.
        if pure && outputs.is_empty() {
            return Err(format!(
                "Pure Function {name} должна иметь хотя бы один Output Pin"
            ));
        }

        // Pawn возвращает scalar values.
        // Массивные значения должны передаваться через ref/out.
        if let Some((_, return_type)) = outputs.first() {
            if matches!(return_type.as_str(), "string" | "vector" | "vector2d") {
                return Err(format!(
                    "Pawn-функция {name} не может возвращать массивный тип \
                    {return_type}. Используй ref/out параметр."
                ));
            }
        }

        // outputs[0] — возвращаемое значение функции.
        // outputs[1..] — дополнительные ref/out параметры.
        //
        // Pawn-функция не должна получать одинаковые имена
        // у обычных входных и дополнительных выходных параметров.
        let mut parameter_names = std::collections::HashSet::<String>::new();

        for (parameter_name, _) in &inputs {
            parameter_names.insert(parameter_name.to_ascii_lowercase());
        }

        for (parameter_name, _) in outputs.iter().skip(1) {
            if !parameter_names.insert(parameter_name.to_ascii_lowercase()) {
                return Err(format!(
                    "Повторяющееся имя параметра функции {name}: {parameter_name}"
                ));
            }
        }

        contracts.insert(
            id.to_string(),
            VisualFunctionContract {
                name: name.to_string(),
                pure,
                inputs,
                outputs,
            },
        );
    }

    Ok(contracts)
}

/// Проверяет все Function Call nodes в произвольном графе.
fn validate_visual_function_calls_in_graph(
    graph: &serde_json::Value,
    context: &str,
    contracts: &std::collections::HashMap<String, VisualFunctionContract>,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let kind = visual_graph_string_field(node, "kind", &node_context, 128, false)?;

        if kind != "call" {
            continue;
        }

        validate_visual_function_call_node(node, &node_context, contracts)?;
    }

    Ok(())
}

/// Проверяет Entry, Return, Function Call и Pure-семантику.
///
/// Pure разрешает:
/// - Entry;
/// - Return;
/// - Data-only узлы;
/// - вызовы других Pure Functions.
///
/// Pure запрещает:
/// - Native Call;
/// - Impure Function Call;
/// - узлы с Execution Pins, кроме структурных Entry / Return.
fn validate_visual_function_graph_contract(
    function: &serde_json::Value,
    context: &str,
    contract: &VisualFunctionContract,
    contracts: &std::collections::HashMap<String, VisualFunctionContract>,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(function, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    let mut entry_count = 0usize;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let kind = visual_graph_string_field(node, "kind", &node_context, 128, false)?;

        // -------------------------------------------------------------
        // PURE FUNCTION CONTRACT
        // -------------------------------------------------------------

        if contract.pure && !matches!(kind, "entry" | "return") {
            if kind == "call" {
                let target_id = node
                    .get("functionId")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        format!(
                            "Pure Function {context} не может вызывать Native Call: {node_context}"
                        )
                    })?;

                let target = contracts.get(target_id).ok_or_else(|| {
                    format!("Pure Function {context} вызывает неизвестную функцию {target_id}")
                })?;

                if !target.pure {
                    return Err(format!(
                        "Pure Function {context} не может вызывать Impure Function {}",
                        target.name
                    ));
                }
            }

            let pins =
                visual_graph_array_field(node, "pins", &node_context, MAX_VISUAL_GRAPH_PINS)?;

            let has_execution_pin = pins
                .iter()
                .any(|pin| pin.get("type").and_then(serde_json::Value::as_str) == Some("exec"));

            if has_execution_pin {
                return Err(format!(
                    "Pure Function {context} содержит исполнительный узел {node_context}. \
                     Pure допускает только Data Pins вне Entry / Return."
                ));
            }
        }

        // -------------------------------------------------------------
        // FUNCTION ENTRY
        // -------------------------------------------------------------

        match kind {
            "entry" => {
                entry_count += 1;

                if entry_count > 1 {
                    return Err(format!(
                        "Function Graph {context} содержит несколько Entry nodes"
                    ));
                }

                validate_visual_function_node_title(node, &node_context, contract)?;

                let expected = expected_visual_function_entry_pins(contract);

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ---------------------------------------------------------
            // FUNCTION RETURN
            // ---------------------------------------------------------
            "return" => {
                let expected = expected_visual_function_return_pins(contract);

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ---------------------------------------------------------
            // FUNCTION CALL
            // ---------------------------------------------------------
            "call" => {
                validate_visual_function_call_node(node, &node_context, contracts)?;
            }

            _ => {}
        }
    }

    Ok(())
}

/// Проверяет интерфейсы функций и всех узлов, которые их используют.
fn validate_visual_function_interfaces(
    event_graph: &serde_json::Value,
    functions: &[serde_json::Value],
) -> Result<(), String> {
    let contracts = build_visual_function_contracts(functions)?;

    // Вызовы функций из Event Graph.
    validate_visual_function_calls_in_graph(event_graph, "project.eventGraph", &contracts)?;

    // Entry / Return и вызовы из Function Graph.
    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let function_id =
            visual_graph_string_field(function, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        let contract = contracts
            .get(function_id)
            .ok_or_else(|| format!("Не найден контракт функции {function_id}"))?;

        validate_visual_function_graph_contract(function, &context, contract, &contracts)?;
    }

    Ok(())
}

/// Проверяет, соответствует ли имя правилам идентификатора Pawn.
///
/// Pawn чувствителен к ASCII-правилам идентификаторов:
/// - первый символ: A-Z, a-z или _;
/// - остальные символы: A-Z, a-z, 0-9 или _;
/// - пробелы, дефисы и Unicode-символы запрещены.
fn validate_pawn_identifier(name: &str, context: &str) -> Result<(), String> {
    let mut chars = name.chars();

    let Some(first) = chars.next() else {
        return Err(format!("Пустой Pawn-идентификатор: {context}"));
    };

    let valid_first = first.is_ascii_alphabetic() || first == '_';

    if !valid_first {
        return Err(format!("Недопустимый Pawn-идентификатор {name}: {context}"));
    }

    if !chars.all(|character| character.is_ascii_alphanumeric() || character == '_') {
        return Err(format!("Недопустимый Pawn-идентификатор {name}: {context}"));
    }

    // Зарезервированные ключевые слова Pawn.
    //
    // Сравнение без учёта регистра соответствует правилам языка.
    const RESERVED_KEYWORDS: &[&str] = &[
        "assert", "break", "case", "const", "continue", "default", "defined", "do", "else", "enum",
        "exit", "for", "forward", "goto", "if", "native", "new", "operator", "public", "return",
        "sizeof", "state", "stock", "switch", "tagof", "while",
    ];

    if RESERVED_KEYWORDS
        .iter()
        .any(|keyword| name.eq_ignore_ascii_case(keyword))
    {
        return Err(format!(
            "Имя {name} является зарезервированным словом Pawn: {context}"
        ));
    }

    Ok(())
}

/// Добавляет имя в таблицу символов.
///
/// Pawn не различает регистр идентификаторов.
/// Например, PlayerScore и playerscore считаются одним именем.
fn insert_visual_symbol_name(
    names: &mut std::collections::HashSet<String>,
    name: &str,
    context: &str,
    symbol_kind: &str,
) -> Result<(), String> {
    validate_pawn_identifier(name, context)?;

    let normalized = name.to_ascii_lowercase();

    if !names.insert(normalized) {
        return Err(format!("Повторяющееся имя {symbol_kind} {name}: {context}"));
    }

    Ok(())
}

/// Проверяет имена глобальных символов и локальных областей.
///
/// Глобальная область:
/// - глобальные переменные;
/// - пользовательские функции.
///
/// Область конкретной функции:
/// - входные параметры;
/// - ref/out параметры;
/// - локальные переменные.
///
/// outputs[0] — возвращаемое значение, а не аргумент функции.
/// Поэтому в таблицу параметров включаются только outputs[1..].
fn validate_visual_symbol_names(
    globals: &[serde_json::Value],
    functions: &[serde_json::Value],
    structs: &[serde_json::Value],
) -> Result<(), String> {
    let mut global_names = std::collections::HashSet::<String>::new();

    // ------------------------------------------------------------------------
    // GLOBAL VARIABLES
    // ------------------------------------------------------------------------

    for (index, variable) in globals.iter().enumerate() {
        let context = format!("project.globals[{index}]");

        let name = visual_graph_string_field(variable, "name", &context, 256, false)?;

        insert_visual_symbol_name(&mut global_names, name, &context, "глобального символа")?;
    }

    // ------------------------------------------------------------------------
    // FUNCTION NAMES
    // ------------------------------------------------------------------------

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let name = visual_graph_string_field(function, "name", &context, 256, false)?;

        insert_visual_symbol_name(&mut global_names, name, &context, "глобального символа")?;
    }

    // ------------------------------------------------------------------------
    // BLUEPRINT STRUCT NAMES
    // ------------------------------------------------------------------------

    for (index, structure) in structs.iter().enumerate() {
        let context = format!("project.structs[{index}]");
        let name = visual_graph_string_field(structure, "name", &context, 256, false)?;
        insert_visual_symbol_name(
            &mut global_names,
            name,
            &context,
            "глобального символа",
        )?;
    }

    // ------------------------------------------------------------------------
    // FUNCTION LOCAL SYMBOLS
    // ------------------------------------------------------------------------

    for (function_index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{function_index}]");

        let mut local_names = std::collections::HashSet::<String>::new();

        let inputs = visual_graph_array_field(function, "inputs", &context, MAX_VISUAL_GRAPH_PINS)?;

        let outputs =
            visual_graph_array_field(function, "outputs", &context, MAX_VISUAL_GRAPH_PINS)?;

        // Входные параметры функции.
        for (index, pin) in inputs.iter().enumerate() {
            let pin_context = format!("{context}.inputs[{index}]");

            let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

            insert_visual_symbol_name(&mut local_names, name, &pin_context, "параметра функции")?;
        }

        // Первый output — return value.
        // Остальные outputs являются ref/out параметрами.
        //
        // Даже return pin должен иметь корректное имя:
        // Codegen использует его при формировании временной переменной.
        for (index, pin) in outputs.iter().enumerate() {
            let pin_context = format!("{context}.outputs[{index}]");

            let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

            if index == 0 {
                // Возвращаемое значение не является аргументом функции,
                // поэтому не добавляем его в локальную таблицу символов.
                validate_pawn_identifier(name, &pin_context)?;

                continue;
            }

            insert_visual_symbol_name(&mut local_names, name, &pin_context, "параметра функции")?;
        }

        // Локальные переменные не должны конфликтовать
        // с параметрами функции или другими локальными переменными.
        let local_variables = visual_graph_array_field(
            function,
            "localVariables",
            &context,
            MAX_VISUAL_GRAPH_VARIABLES,
        )?;

        for (index, variable) in local_variables.iter().enumerate() {
            let variable_context = format!("{context}.localVariables[{index}]");

            let name = visual_graph_string_field(variable, "name", &variable_context, 256, false)?;

            insert_visual_symbol_name(
                &mut local_names,
                name,
                &variable_context,
                "локального символа",
            )?;
        }
    }

    Ok(())
}

/// Проверяет циклы в исполнительном потоке.
///
/// Текущий Pawn Codegen не генерирует циклы while/for из Visual Graph.
/// При обнаружении цикла генератор может пропустить часть узлов
/// из-за механизма visited.
///
/// Используется алгоритм Кана:
/// O(V + E), без рекурсивного обхода графа.
///
/// Проверяются только связи между Exec-пинами.
/// Циклы в потоках данных здесь не рассматриваются.
fn validate_visual_execution_flow(graph: &serde_json::Value, context: &str) -> Result<(), String> {
    use std::collections::{HashMap, VecDeque};

    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    let connections =
        visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;

    let mut node_index = HashMap::<String, &serde_json::Value>::new();

    let mut adjacency = HashMap::<String, Vec<String>>::new();

    let mut in_degree = HashMap::<String, usize>::new();

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let node_id =
            visual_graph_string_field(node, "id", &node_context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        node_index.insert(node_id.to_string(), node);

        adjacency.entry(node_id.to_string()).or_default();
        in_degree.insert(node_id.to_string(), 0);
    }

    // Строим граф только по Exec-соединениям.
    for (index, connection) in connections.iter().enumerate() {
        let connection_context = format!("{context}.connections[{index}]");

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

        let source_node = node_index.get(from_node).ok_or_else(|| {
            format!("Не найден исходный узел Execution Flow: {connection_context}")
        })?;

        let source_pins = visual_graph_array_field(
            source_node,
            "pins",
            &format!("{context}.nodes.{from_node}"),
            MAX_VISUAL_GRAPH_PINS,
        )?;

        let source_pin = source_pins
            .iter()
            .find(|pin| pin.get("id").and_then(serde_json::Value::as_str) == Some(from_pin))
            .ok_or_else(|| format!("Не найден исходный Exec-пин: {connection_context}"))?;

        let source_type = source_pin
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        // Data-соединения не влияют на Execution Flow.
        if source_type != "exec" {
            continue;
        }

        // Break у For Each — отдельный Exec Input, который завершает
        // структурированный цикл. Если считать его обычным переходом
        // между узлами, корректная ветка Break образует ложный цикл:
        // ForEach -> Body -> ... -> Branch -> ForEach.Break.
        //
        // Исключаем только этот конкретный тип управляющего ребра.
        // Произвольные циклы между обычными Exec-узлами по-прежнему
        // обнаруживаются алгоритмом Кана.
        let target_node = node_index.get(to_node).ok_or_else(|| {
            format!("Не найден целевой узел Execution Flow: {connection_context}")
        })?;
        let target_kind = target_node
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let target_pins = visual_graph_array_field(
            target_node,
            "pins",
            &format!("{context}.nodes.{to_node}"),
            MAX_VISUAL_GRAPH_PINS,
        )?;
        let target_pin = target_pins
            .iter()
            .find(|pin| pin.get("id").and_then(serde_json::Value::as_str) == Some(to_pin))
            .ok_or_else(|| format!("Не найден целевой Exec-пин: {connection_context}"))?;
        let target_pin_name = target_pin
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        if target_kind == "array_for_each_with_break"
            && target_pin_name.eq_ignore_ascii_case("break")
        {
            continue;
        }

        let targets = adjacency.get_mut(from_node).ok_or_else(|| {
            format!("Не найден исходный узел Execution Flow: {connection_context}")
        })?;

        targets.push(to_node.to_string());

        let degree = in_degree.get_mut(to_node).ok_or_else(|| {
            format!("Не найден целевой узел Execution Flow: {connection_context}")
        })?;

        *degree = degree
            .checked_add(1)
            .ok_or_else(|| "Переполнение счётчика Execution Flow".to_string())?;
    }

    // Узлы без входящих Exec-связей — стартовые вершины
    // топологической сортировки.
    let mut queue = VecDeque::<String>::new();

    for (node_id, degree) in &in_degree {
        if *degree == 0 {
            queue.push_back(node_id.clone());
        }
    }

    let mut processed = 0usize;

    while let Some(node_id) = queue.pop_front() {
        processed += 1;

        if let Some(targets) = adjacency.get(&node_id) {
            for target in targets {
                let degree = in_degree
                    .get_mut(target)
                    .ok_or_else(|| format!("Нарушена структура Execution Flow: {context}"))?;

                *degree -= 1;

                if *degree == 0 {
                    queue.push_back(target.clone());
                }
            }
        }
    }

    if processed != nodes.len() {
        return Err(format!(
            "Обнаружен цикл Execution Flow в {context}. \
             Циклы пока не поддерживаются Pawn Codegen"
        ));
    }

    Ok(())
}

/// Проверяет циклы зависимостей между Data-пинами.
///
/// Execution Flow и Data Flow являются разными графами:
///
/// Execution:
///     Event -> Branch -> Print
///
/// Data:
///     Value A -> Math -> Value B
///
/// Data-связи не должны попадать в Execution Flow.
/// Exec-связи не должны попадать в Data Flow.
///
/// Используется алгоритм Кана: O(V + E).
fn validate_visual_data_flow(graph: &serde_json::Value, context: &str) -> Result<(), String> {
    use std::collections::{HashMap, HashSet, VecDeque};

    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    let connections =
        visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;

    let mut node_index = HashMap::<String, &serde_json::Value>::new();

    let mut adjacency = HashMap::<String, HashSet<String>>::new();

    let mut in_degree = HashMap::<String, usize>::new();

    // ---------------------------------------------------------------------
    // BUILD NODE INDEX
    // ---------------------------------------------------------------------

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let node_id =
            visual_graph_string_field(node, "id", &node_context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        node_index.insert(node_id.to_string(), node);

        adjacency.entry(node_id.to_string()).or_default();

        in_degree.insert(node_id.to_string(), 0);
    }

    // ---------------------------------------------------------------------
    // BUILD DATA ADJACENCY
    // ---------------------------------------------------------------------

    for (index, connection) in connections.iter().enumerate() {
        let connection_context = format!("{context}.connections[{index}]");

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

        let source_node = node_index
            .get(from_node)
            .copied()
            .ok_or_else(|| format!("Не найден исходный узел Data Flow: {connection_context}"))?;

        let source_pins = visual_graph_array_field(
            source_node,
            "pins",
            &format!("{context}.nodes.{from_node}"),
            MAX_VISUAL_GRAPH_PINS,
        )?;

        let source_pin = source_pins
            .iter()
            .find(|pin| pin.get("id").and_then(serde_json::Value::as_str) == Some(from_pin))
            .ok_or_else(|| format!("Не найден исходный пин Data Flow: {connection_context}"))?;

        let source_pin_type = source_pin
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        // Execution connections are excluded.
        if source_pin_type == "exec" {
            continue;
        }

        // Several data pins between the same two nodes are
        // one dependency for topological sorting.
        let targets = adjacency.entry(from_node.to_string()).or_default();

        if targets.insert(to_node.to_string()) {
            let degree = in_degree
                .get_mut(to_node)
                .ok_or_else(|| format!("Не найден целевой узел Data Flow: {connection_context}"))?;

            *degree = (*degree)
                .checked_add(1)
                .ok_or_else(|| format!("Переполнение счётчика Data Flow: {context}"))?;
        }
    }

    // ---------------------------------------------------------------------
    // KAHN TOPOLOGICAL SORT
    // ---------------------------------------------------------------------

    let mut queue = VecDeque::<String>::new();

    // Keep source node order deterministic.
    for node in nodes {
        let node_id =
            visual_graph_string_field(node, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        if in_degree.get(node_id).copied() == Some(0) {
            queue.push_back(node_id.to_string());
        }
    }

    let mut processed = 0usize;

    while let Some(node_id) = queue.pop_front() {
        processed += 1;

        if let Some(targets) = adjacency.get(&node_id) {
            for target in targets {
                let degree = in_degree
                    .get_mut(target)
                    .ok_or_else(|| format!("Нарушена структура Data Flow: {context}"))?;

                *degree = degree
                    .checked_sub(1)
                    .ok_or_else(|| format!("Некорректная степень узла Data Flow: {context}"))?;

                if *degree == 0 {
                    queue.push_back(target.clone());
                }
            }
        }
    }

    if processed != nodes.len() {
        return Err(format!(
            "Обнаружен цикл передачи данных (Data Flow) в {context}. \
             Циклические выражения не поддерживаются Pawn Codegen"
        ));
    }

    Ok(())
}

/// Проверяет Execution Flow и Data Flow всех графов проекта.
fn validate_visual_project_execution_paths(
    event_graph: &serde_json::Value,
    functions: &[serde_json::Value],
) -> Result<(), String> {
    // Event Graph.
    validate_visual_execution_flow(event_graph, "project.eventGraph")?;

    validate_visual_data_flow(event_graph, "project.eventGraph")?;

    // Function Graphs.
    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        validate_visual_execution_flow(function, &context)?;

        validate_visual_data_flow(function, &context)?;
    }

    Ok(())
}

/// Описание переменной, необходимое для проверки Get/Set nodes.
#[derive(Debug, Clone)]
struct VisualVariableContract {
    name: String,
    data_type: String,
    is_structure: bool,
}

/// Добавляет определение переменной в индекс контрактов.
fn insert_visual_variable_contract(
    contracts: &mut std::collections::HashMap<String, VisualVariableContract>,
    variable: &serde_json::Value,
    context: &str,
) -> Result<(), String> {
    let id = visual_graph_string_field(variable, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    let name = visual_graph_string_field(variable, "name", context, 256, false)?;

    let variable_type = visual_graph_string_field(variable, "type", context, 32, false)?;

    // Frontend отображает переменную типа exec как integer.
    let data_type = if variable_type == "exec" {
        "integer"
    } else {
        variable_type
    };

    let is_structure = variable.get("containerKind").and_then(serde_json::Value::as_str) == Some("structure");
    let previous = contracts.insert(
        id.to_string(),
        VisualVariableContract {
            name: name.to_string(),
            data_type: data_type.to_string(),
            is_structure,
        },
    );

    if previous.is_some() {
        return Err(format!("Повторяющийся контракт переменной: {context}"));
    }

    Ok(())
}

/// Строит индекс всех глобальных и локальных переменных.
///
/// ID переменной используется как стабильная ссылка.
/// Имя и тип используются для проверки пинов Get/Set.
fn build_visual_variable_contracts(
    globals: &[serde_json::Value],
    functions: &[serde_json::Value],
) -> Result<std::collections::HashMap<String, VisualVariableContract>, String> {
    let mut contracts = std::collections::HashMap::<String, VisualVariableContract>::new();

    for (index, variable) in globals.iter().enumerate() {
        let context = format!("project.globals[{index}]");

        insert_visual_variable_contract(&mut contracts, variable, &context)?;
    }

    for (function_index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{function_index}]");

        let local_variables = visual_graph_array_field(
            function,
            "localVariables",
            &context,
            MAX_VISUAL_GRAPH_VARIABLES,
        )?;

        for (variable_index, variable) in local_variables.iter().enumerate() {
            let variable_context = format!("{context}.localVariables[{variable_index}]");

            insert_visual_variable_contract(&mut contracts, variable, &variable_context)?;
        }
    }

    Ok(contracts)
}

/// Проверяет Get/Set Variable node относительно определения переменной.
///
/// Get:
///   [name: type / output]
///
/// Set:
///   [In: exec / input]
///   [name: type / input]
///   [Then: exec / output]
///
/// Важно: Codegen использует subtitle как имя Pawn-переменной.
/// Поэтому проверяется не только varId, но и subtitle.
fn validate_visual_variable_node(
    node: &serde_json::Value,
    context: &str,
    contracts: &std::collections::HashMap<String, VisualVariableContract>,
) -> Result<(), String> {
    let kind = visual_graph_string_field(node, "kind", context, 128, false)?;

    if !matches!(kind, "var_get" | "var_set") {
        return Ok(());
    }

    let variable_id =
        visual_graph_string_field(node, "varId", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

    let contract = contracts
        .get(variable_id)
        .ok_or_else(|| format!("Не найден контракт переменной {variable_id}: {context}"))?;

    if contract.is_structure {
        return Err(format!("Structure Variable пока нельзя читать/записывать через scalar Get/Set: {context}"));
    }

    let expected_title = if kind == "var_get" { "Get" } else { "Set" };

    let title = visual_graph_string_field(node, "title", context, 256, false)?;

    if title != expected_title {
        return Err(format!(
            "Неверный заголовок {context}: \
             ожидалось {expected_title}, получено {title}"
        ));
    }

    let subtitle = visual_graph_string_field(node, "subtitle", context, 256, false)?;

    if subtitle != contract.name {
        return Err(format!(
            "Устаревшее имя переменной в {context}: \
             ожидалось {}, получено {}",
            contract.name, subtitle
        ));
    }

    let expected = if kind == "var_get" {
        vec![expected_visual_node_pin(
            &contract.name,
            &contract.data_type,
            "output",
        )]
    } else {
        vec![
            expected_visual_node_pin("In", "exec", "input"),
            expected_visual_node_pin(&contract.name, &contract.data_type, "input"),
            expected_visual_node_pin("Then", "exec", "output"),
        ]
    };

    validate_visual_node_pin_layout(node, context, &expected)
}

/// Проверяет Get/Set nodes во всех узлах одного графа.
fn validate_visual_variable_nodes_in_graph(
    graph: &serde_json::Value,
    context: &str,
    contracts: &std::collections::HashMap<String, VisualVariableContract>,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        validate_visual_variable_node(node, &node_context, contracts)?;
    }

    Ok(())
}

/// Проверяет Get/Set Variable во всех графах проекта.
fn validate_visual_project_variable_nodes(
    event_graph: &serde_json::Value,
    globals: &[serde_json::Value],
    functions: &[serde_json::Value],
) -> Result<(), String> {
    let contracts = build_visual_variable_contracts(globals, functions)?;

    validate_visual_variable_nodes_in_graph(event_graph, "project.eventGraph", &contracts)?;

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        validate_visual_variable_nodes_in_graph(function, &context, &contracts)?;
    }

    Ok(())
}

/// Проверяет структуру Event node.
///
/// Event является корневым узлом Event Graph:
/// - первый пин: Then / exec / output;
/// - остальные пины: data / output.
///
/// Данные Event используются как параметры Pawn callback.
fn validate_visual_event_node_layout(
    node: &serde_json::Value,
    context: &str,
) -> Result<(), String> {
    let pins = visual_graph_array_field(node, "pins", context, MAX_VISUAL_GRAPH_PINS)?;

    if pins.is_empty() {
        return Err(format!("Event node не содержит Exec output: {context}"));
    }

    let mut expected = vec![expected_visual_node_pin("Then", "exec", "output")];

    let mut data_names = std::collections::HashSet::<String>::new();

    for (index, pin) in pins.iter().enumerate().skip(1) {
        let pin_context = format!("{context}.pins[{index}]");

        let (_, pin_type, direction) = validate_visual_graph_pin(pin, &pin_context)?;

        let name = visual_graph_string_field(pin, "name", &pin_context, 256, false)?;

        if pin_type == "exec" {
            return Err(format!(
                "Event node не может содержать дополнительные Exec-пины: \
                 {pin_context}"
            ));
        }

        if direction != "output" {
            return Err(format!("Параметры Event должны быть output: {pin_context}"));
        }

        validate_pawn_identifier(name, &pin_context)?;

        if !data_names.insert(name.to_ascii_lowercase()) {
            return Err(format!(
                "Повторяющееся имя параметра Event {name}: {pin_context}"
            ));
        }

        expected.push(expected_visual_node_pin(name, &pin_type, "output"));
    }

    validate_visual_node_pin_layout(node, context, &expected)
}

/// Проверяет структуру известных Flow nodes.
///
/// Branch:
///   In / Condition / True / False
///
/// Sequence:
///   In / Then 0 / Then 1 / ...
///
/// Delay:
///   In / Duration / Completed
///
/// Event Graph Return:
///   In
///
/// Function Graph Return проверяется отдельно через контракт функции.
fn validate_visual_flow_node_layouts(
    graph: &serde_json::Value,
    context: &str,
    is_event_graph: bool,
) -> Result<(), String> {
    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let kind = visual_graph_string_field(node, "kind", &node_context, 128, false)?;

        match kind {
            "entry" if is_event_graph => {
                return Err(format!(
                    "Entry node не может находиться в Event Graph: {node_context}"
                ));
            }

            kind if kind.starts_with("event_") && !is_event_graph => {
                return Err(format!(
                    "Event node не может находиться в Function Graph: {node_context}"
                ));
            }

            kind if kind.starts_with("event_") => {
                validate_visual_event_node_layout(node, &node_context)?;
            }

            "branch" => {
                let expected = vec![
                    expected_visual_node_pin("In", "exec", "input"),
                    expected_visual_node_pin("Condition", "boolean", "input"),
                    expected_visual_node_pin("True", "exec", "output"),
                    expected_visual_node_pin("False", "exec", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "sequence" => {
                let pins =
                    visual_graph_array_field(node, "pins", &node_context, MAX_VISUAL_GRAPH_PINS)?;

                // Codegen поддерживает Then 0 ... Then 3.
                // Минимум два выходных пути, максимум четыре.
                if !(3..=5).contains(&pins.len()) {
                    return Err(format!(
                        "Sequence должен содержать от двух до четырёх \
                         Exec output: {node_context}"
                    ));
                }

                let mut expected = vec![expected_visual_node_pin("In", "exec", "input")];

                for output_index in 0..pins.len() - 1 {
                    expected.push(expected_visual_node_pin(
                        &format!("Then {output_index}"),
                        "exec",
                        "output",
                    ));
                }

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "loop_break" | "loop_continue" => {
                let expected = vec![expected_visual_node_pin("In", "exec", "input")];
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "delay" => {
                let expected = vec![
                    expected_visual_node_pin("In", "exec", "input"),
                    expected_visual_node_pin("Duration", "integer", "input"),
                    expected_visual_node_pin("Completed", "exec", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ----------------------------------------------------------------
            // PAWN SIDE EFFECT NODES
            // ----------------------------------------------------------------
            "print" => {
                let expected = vec![
                    expected_visual_node_pin("In", "exec", "input"),
                    expected_visual_node_pin("Text", "string", "input"),
                    expected_visual_node_pin("Then", "exec", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "send_message" => {
                let expected = vec![
                    expected_visual_node_pin("In", "exec", "input"),
                    expected_visual_node_pin("playerid", "integer", "input"),
                    expected_visual_node_pin("message", "string", "input"),
                    expected_visual_node_pin("Then", "exec", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "set_pos" => {
                let expected = vec![
                    expected_visual_node_pin("In", "exec", "input"),
                    expected_visual_node_pin("playerid", "integer", "input"),
                    expected_visual_node_pin("X", "float", "input"),
                    expected_visual_node_pin("Y", "float", "input"),
                    expected_visual_node_pin("Z", "float", "input"),
                    expected_visual_node_pin("Then", "exec", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ----------------------------------------------------------------
            // PURE SAMP NODES
            // ----------------------------------------------------------------
            "get_name" => {
                let expected = vec![
                    expected_visual_node_pin("playerid", "integer", "input"),
                    expected_visual_node_pin("Name", "string", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ----------------------------------------------------------------
            // INTEGER ARITHMETIC
            // ----------------------------------------------------------------
            // Поддерживаем от двух до восьми входов A-H.
            // Первые два входа обязательные, остальные динамические.
            "add_int" | "sub_int" | "mul_int" | "div_int" => {
                validate_visual_variadic_node_pin_layout(
                    node,
                    &node_context,
                    "integer",
                    "integer",
                    "Result",
                )?;
            }

            // ----------------------------------------------------------------
            // FLOAT ARITHMETIC
            // ----------------------------------------------------------------
            "add_float" | "sub_float" | "mul_float" | "div_float" => {
                validate_visual_variadic_node_pin_layout(
                    node,
                    &node_context,
                    "float",
                    "float",
                    "Result",
                )?;
            }

            // ----------------------------------------------------------------
            // INTEGER COMPARISON
            // ----------------------------------------------------------------
            "eq_int" | "neq_int" | "lt_int" | "lte_int" | "gt_int" | "gte_int" => {
                validate_visual_variadic_node_pin_layout(
                    node,
                    &node_context,
                    "integer",
                    "boolean",
                    "Result",
                )?;
            }

            // ----------------------------------------------------------------
            // FLOAT COMPARISON
            // ----------------------------------------------------------------
            "eq_float" | "neq_float" | "lt_float" | "lte_float" | "gt_float" | "gte_float" => {
                validate_visual_variadic_node_pin_layout(
                    node,
                    &node_context,
                    "float",
                    "boolean",
                    "Result",
                )?;
            }

            // ----------------------------------------------------------------
            // BOOLEAN AND / OR
            // ----------------------------------------------------------------
            "and_bool" | "or_bool" => {
                validate_visual_variadic_node_pin_layout(
                    node,
                    &node_context,
                    "boolean",
                    "boolean",
                    "Result",
                )?;
            }

            // ----------------------------------------------------------------
            // BOOLEAN NOT
            // ----------------------------------------------------------------
            "not_bool" => {
                let expected = vec![
                    expected_visual_node_pin("Value", "boolean", "input"),
                    expected_visual_node_pin("Result", "boolean", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ----------------------------------------------------------------
            // NUMERIC CAST NODES
            // ----------------------------------------------------------------
            "to_float" => {
                let expected = vec![
                    expected_visual_node_pin("Value", "integer", "input"),
                    expected_visual_node_pin("Result", "float", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "to_integer" => {
                let expected = vec![
                    expected_visual_node_pin("Value", "float", "input"),
                    expected_visual_node_pin("Result", "integer", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // ----------------------------------------------------------------
            // VECTOR CONSTRUCTION
            // ----------------------------------------------------------------
            "make_vector" => {
                let expected = vec![
                    expected_visual_node_pin("X", "float", "input"),
                    expected_visual_node_pin("Y", "float", "input"),
                    expected_visual_node_pin("Z", "float", "input"),
                    expected_visual_node_pin("Vector", "vector", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "break_vector" => {
                let expected = vec![
                    expected_visual_node_pin("Vector", "vector", "input"),
                    expected_visual_node_pin("X", "float", "output"),
                    expected_visual_node_pin("Y", "float", "output"),
                    expected_visual_node_pin("Z", "float", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "make_vector2d" => {
                let expected = vec![
                    expected_visual_node_pin("X", "float", "input"),
                    expected_visual_node_pin("Y", "float", "input"),
                    expected_visual_node_pin("Vector2D", "vector2d", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "break_vector2d" => {
                let expected = vec![
                    expected_visual_node_pin("Vector2D", "vector2d", "input"),
                    expected_visual_node_pin("X", "float", "output"),
                    expected_visual_node_pin("Y", "float", "output"),
                ];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "make_rotator" => {
                let expected = vec![
                    expected_visual_node_pin("Pitch", "float", "input"),
                    expected_visual_node_pin("Yaw", "float", "input"),
                    expected_visual_node_pin("Roll", "float", "input"),
                    expected_visual_node_pin("Rotation", "rotator", "output"),
                ];
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "break_rotator" => {
                let expected = vec![
                    expected_visual_node_pin("Rotation", "rotator", "input"),
                    expected_visual_node_pin("Pitch", "float", "output"),
                    expected_visual_node_pin("Yaw", "float", "output"),
                    expected_visual_node_pin("Roll", "float", "output"),
                ];
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "make_transform" => {
                let expected = vec![
                    expected_visual_node_pin("Location", "vector", "input"),
                    expected_visual_node_pin("Rotation", "rotator", "input"),
                    expected_visual_node_pin("Scale", "vector", "input"),
                    expected_visual_node_pin("Transform", "transform", "output"),
                ];
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "break_transform" => {
                let expected = vec![
                    expected_visual_node_pin("Transform", "transform", "input"),
                    expected_visual_node_pin("Location", "vector", "output"),
                    expected_visual_node_pin("Rotation", "rotator", "output"),
                    expected_visual_node_pin("Scale", "vector", "output"),
                ];
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            "return" if is_event_graph => {
                let expected = vec![expected_visual_node_pin("In", "exec", "input")];

                validate_visual_node_pin_layout(node, &node_context, &expected)?;
            }

            // Function Graph Return проверяется через функцию,
            // а неизвестные/custom nodes остаются расширяемыми.
            _ => {}
        }
    }

    Ok(())
}

/// Проверяет Flow node layouts во всех графах проекта.
fn validate_visual_project_flow_node_layouts(
    event_graph: &serde_json::Value,
    functions: &[serde_json::Value],
    macros: &[serde_json::Value],
) -> Result<(), String> {
    validate_visual_flow_node_layouts(event_graph, "project.eventGraph", true)?;

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");
        validate_visual_flow_node_layouts(function, &context, false)?;
    }

    for (index, macro_asset) in macros.iter().enumerate() {
        let context = format!("project.macros[{index}]");
        validate_visual_flow_node_layouts(macro_asset, &context, false)?;
    }

    Ok(())
}

/// Публичная точка входа для проверок сохранённого VisualProject.
pub fn validate_visual_graph_content(content: &str) -> Result<(), String> {
    parse_and_validate_visual_graph(content).map(|_| ())
}

/// Ограничивает размер, разбирает JSON ровно один раз и проверяет документ.
///
/// Rust Visual Compiler использует возвращённое дерево JSON и для
/// последующей десериализации модели, чтобы не выполнять повторный parse.
pub(crate) fn parse_and_validate_visual_graph(content: &str) -> Result<serde_json::Value, String> {
    if content.len() > MAX_VISUAL_GRAPH_BYTES {
        return Err("Размер визуального графа превышает 8 MiB".into());
    }

    let value: serde_json::Value =
        serde_json::from_str(content).map_err(|error| format!("Некорректный JSON: {error}"))?;

    validate_visual_graph_value(&value)?;

    Ok(value)
}

/// Выполняет структурную и семантическую проверку уже разобранного JSON.
///
/// Эта функция не занимается вводом/выводом и может повторно использоваться
/// compiler pipeline без повторного чтения исходной JSON-строки.
/// Проверяет Macro Call ABI во всех графах и запрещает циклические зависимости.
fn validate_visual_macro_calls(
    event_graph: &serde_json::Value,
    functions: &[serde_json::Value],
    macros: &[serde_json::Value],
) -> Result<(), String> {
    let mut contracts = std::collections::HashMap::<String, VisualFunctionContract>::new();
    for (index, asset) in macros.iter().enumerate() {
        let context = format!("project.macros[{index}]");
        let id = visual_graph_string_field(asset, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
        let name = visual_graph_string_field(asset, "name", &context, 256, false)?;
        let pure = asset.get("pure").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let inputs = read_visual_function_signature(asset, "inputs", &context, "input")?;
        let outputs = read_visual_function_signature(asset, "outputs", &context, "output")?;
        if pure && outputs.is_empty() {
            return Err(format!("Pure Macro {name} должен иметь минимум один Output Pin"));
        }
        contracts.insert(id.to_string(), VisualFunctionContract { name: name.to_string(), pure, inputs, outputs });
    }

    fn scan(
        graph: &serde_json::Value,
        context: &str,
        owner: Option<&str>,
        contracts: &std::collections::HashMap<String, VisualFunctionContract>,
        dependencies: &mut std::collections::HashMap<String, Vec<String>>,
    ) -> Result<(), String> {
        let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;
        for (index, node) in nodes.iter().enumerate() {
            let node_context = format!("{context}.nodes[{index}]");
            if node.get("kind").and_then(serde_json::Value::as_str) == Some("macro_call") {
                let macro_id = node.get("macroId").and_then(serde_json::Value::as_str)
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| format!("Macro Call {node_context} не содержит обязательный macroId"))?;
                let contract = contracts.get(macro_id)
                    .ok_or_else(|| format!("Неизвестный Macro Asset {macro_id}: {node_context}"))?;
                let mut expected = Vec::new();
                if !contract.pure { expected.push(expected_visual_node_pin("In", "exec", "input")); }
                append_visual_signature_pins(&mut expected, &contract.inputs, "input");
                if !contract.pure { expected.push(expected_visual_node_pin("Then", "exec", "output")); }
                append_visual_signature_pins(&mut expected, &contract.outputs, "output");
                validate_visual_node_pin_layout(node, &node_context, &expected)?;
                let title = visual_graph_string_field(node, "title", &node_context, 256, false)?;
                if title != contract.name {
                    return Err(format!("Имя Macro Call {node_context} не соответствует Macro Asset {}", contract.name));
                }
                if let Some(owner_id) = owner {
                    if contracts.get(owner_id).is_some_and(|owner_contract| owner_contract.pure) && !contract.pure {
                        return Err(format!("Pure Macro {owner_id} не может вызывать Impure Macro {}", contract.name));
                    }
                    dependencies.entry(owner_id.to_string()).or_default().push(macro_id.to_string());
                }
            }
            // Вложенные Collapse to Nodes тоже входят в граф зависимостей Macro.
            if let Some(nested_graph) = node.get("nestedGraph") {
                scan(nested_graph, &format!("{node_context}.nestedGraph"), owner, contracts, dependencies)?;
            }
        }
        Ok(())
    }

    let mut dependencies = std::collections::HashMap::<String, Vec<String>>::new();
    scan(event_graph, "project.eventGraph", None, &contracts, &mut dependencies)?;
    for (index, function) in functions.iter().enumerate() {
        scan(function, &format!("project.functions[{index}]"), None, &contracts, &mut dependencies)?;
    }
    for (index, asset) in macros.iter().enumerate() {
        let context = format!("project.macros[{index}]");
        let id = visual_graph_string_field(asset, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;
        scan(asset, &context, Some(id), &contracts, &mut dependencies)?;
    }

    fn visit(
        id: &str,
        dependencies: &std::collections::HashMap<String, Vec<String>>,
        visiting: &mut std::collections::HashSet<String>,
        visited: &mut std::collections::HashSet<String>,
    ) -> Result<(), String> {
        if visited.contains(id) { return Ok(()); }
        if !visiting.insert(id.to_string()) {
            return Err(format!("Обнаружена циклическая зависимость Macro Asset: {id}"));
        }
        if let Some(targets) = dependencies.get(id) {
            for target in targets { visit(target, dependencies, visiting, visited)?; }
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        Ok(())
    }
    let mut visiting = std::collections::HashSet::new();
    let mut visited = std::collections::HashSet::new();
    for id in contracts.keys() { visit(id, &dependencies, &mut visiting, &mut visited)?; }
    Ok(())
}

fn validate_visual_graph_value(value: &serde_json::Value) -> Result<(), String> {
    if !value.is_object() {
        return Err("Корень визуального графа должен быть JSON-объектом".into());
    }

    let version_value = value.get("version").ok_or_else(|| {
        "Отсутствует обязательное поле version (версия визуального графа)".to_string()
    })?;

    let version = version_value.as_u64().ok_or_else(|| {
        "Поле version визуального графа должно быть положительным целым числом".to_string()
    })?;

    if version != 1 {
        return Err(format!(
            "Неподдерживаемая версия визуального графа: {version}. Поддерживается версия 1."
        ));
    }

    visual_graph_string_field(value, "name", "project", 256, false)?;

    let mut variable_ids = std::collections::HashSet::new();
    let mut function_ids = std::collections::HashSet::new();

    // Structs являются необязательным расширением схемы v1:
    // старые проекты без этого поля остаются совместимыми.
    let empty_structs = Vec::<serde_json::Value>::new();
    let structs = match value.get("structs") {
        Some(value) => value
            .as_array()
            .ok_or_else(|| "project.structs должен быть массивом".to_string())?,
        None => &empty_structs,
    };
    let known_struct_ids = validate_visual_graph_structs(structs)?;

    let mut total_variables = 0usize;

    let globals =
        visual_graph_array_field(&value, "globals", "project", MAX_VISUAL_GRAPH_VARIABLES)?;

    for (index, variable) in globals.iter().enumerate() {
        validate_visual_graph_variable(
            variable,
            &format!("project.globals[{index}]"),
            "global",
            &mut variable_ids,
            &known_struct_ids,
        )?;

        total_variables += 1;
    }

    let mut total_nodes = 0usize;
    let mut total_connections = 0usize;

    let event_graph = visual_graph_field(&value, "eventGraph", "project")?;

    validate_visual_graph_graph(
        event_graph,
        "project.eventGraph",
        &known_struct_ids,
        &mut total_nodes,
        &mut total_connections,
        0,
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

        validate_visual_graph_graph(
            function,
            &context,
            &known_struct_ids,
            &mut total_nodes,
            &mut total_connections,
            0,
        )?;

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
                &known_struct_ids,
            )?;
        }
    }

    // ------------------------------------------------------------------------
    // 6.1 VALIDATE REUSABLE MACRO ASSETS
    // ------------------------------------------------------------------------

    // Macro Assets являются отдельными графами проекта, а не вложенными
    // контейнерами в вызывающем графе. Проверяем их до построения ownership index.
    let empty_macros = Vec::<serde_json::Value>::new();
    let macros = match value.get("macros") {
        Some(value) => value
            .as_array()
            .ok_or_else(|| "project.macros должен быть массивом".to_string())?,
        None => &empty_macros,
    };

    if macros.len() > MAX_VISUAL_GRAPH_FUNCTIONS {
        return Err("Превышено максимальное количество Macro Assets".into());
    }

    let mut macro_ids = std::collections::HashSet::new();
    for (index, macro_asset) in macros.iter().enumerate() {
        let context = format!("project.macros[{index}]");
        let id = visual_graph_string_field(
            macro_asset, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false
        )?;

        if function_ids.contains(id) || !macro_ids.insert(id.to_string()) {
            return Err(format!("Повторяющийся ID Macro Asset: {context}"));
        }

        visual_graph_string_field(macro_asset, "name", &context, 256, false)?;
        validate_visual_macro_signature(macro_asset, &context)?;
        validate_visual_graph_graph(
            macro_asset,
            &context,
            &known_struct_ids,
            &mut total_nodes,
            &mut total_connections,
            0,
        )?;

        let local_variables = visual_graph_array_field(
            macro_asset, "localVariables", &context, MAX_VISUAL_GRAPH_VARIABLES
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
                &known_struct_ids,
            )?;
        }
    }

    // ------------------------------------------------------------------------
    // 7. BUILD VARIABLE OWNERSHIP INDEX
    // ------------------------------------------------------------------------

    // Глобальные переменные разрешены во всех графах.
    let mut global_variable_ids = std::collections::HashSet::<String>::new();
    let mut array_variable_ids = std::collections::HashSet::<String>::new();

    for (index, variable) in globals.iter().enumerate() {
        let context = format!("project.globals[{index}]");

        let variable_id =
            visual_graph_string_field(variable, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        global_variable_ids.insert(variable_id.to_string());

        let container_kind = variable
            .get("containerKind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| if variable.get("arrayCapacity").is_some() { "array" } else { "single" });
        if container_kind == "array" {
            array_variable_ids.insert(variable_id.to_string());
        }
    }

    // Для каждой локальной переменной запоминаем владельца.
    //
    // variable_id -> function_id
    //
    // Это не позволяет обращаться к локальным переменным
    // из Event Graph и других Function Graph.
    let mut local_variable_owners = std::collections::HashMap::<String, String>::new();

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let function_id =
            visual_graph_string_field(function, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        let local_variables = visual_graph_array_field(
            function,
            "localVariables",
            &context,
            MAX_VISUAL_GRAPH_VARIABLES,
        )?;

        for (variable_index, variable) in local_variables.iter().enumerate() {
            let variable_context = format!("{context}.localVariables[{variable_index}]");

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
                    .ok_or_else(|| format!("{variable_context}.functionId должен быть строкой"))?;

                if owner_id != function_id {
                    return Err(format!(
                        "Локальная переменная {variable_id} \
                         ссылается на другую функцию: {variable_context}"
                    ));
                }
            }

            local_variable_owners.insert(variable_id.to_string(), function_id.to_string());

            let container_kind = variable
                .get("containerKind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_else(|| if variable.get("arrayCapacity").is_some() { "array" } else { "single" });
            if container_kind == "array" {
                array_variable_ids.insert(variable_id.to_string());
            }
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
        &array_variable_ids,
    )?;

    // ------------------------------------------------------------------------
    // 9. VALIDATE FUNCTION GRAPH REFERENCES
    // ------------------------------------------------------------------------

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        let function_id =
            visual_graph_string_field(function, "id", &context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        validate_graph_node_references(
            function,
            &context,
            Some(function_id),
            &global_variable_ids,
            &local_variable_owners,
            &function_ids,
            &array_variable_ids,
        )?;
    }

    // ------------------------------------------------------------------------
    // 10. VALIDATE PAWN SYMBOL NAMES
    // ------------------------------------------------------------------------

    // Проверяем имена до зависимых интерфейсов узлов.
    //
    // Это важно для правильной диагностики:
    // если пользователь изменил имя функции или параметра,
    // сначала сообщаем о некорректном Pawn identifier,
    // а не о рассогласовании Call / Entry pins.
    //
    // Проверяем:
    // - корректность Pawn-идентификаторов;
    // - зарезервированные слова;
    // - уникальность глобальных символов;
    // - уникальность параметров функций;
    // - уникальность локальных переменных;
    // - конфликты параметров и локальных переменных.
    validate_visual_symbol_names(globals, functions, structs)?;

    // ------------------------------------------------------------------------
    // 11. VALIDATE FUNCTION INTERFACES
    // ------------------------------------------------------------------------

    // После проверки идентификаторов убеждаемся,
    // что интерфейсы узлов соответствуют определениям функций.
    //
    // Проверяем:
    // - Function Call nodes;
    // - Entry nodes;
    // - Return nodes;
    // - порядок, имена, типы и направления параметров.
    validate_visual_function_interfaces(event_graph, functions)?;
    // Macro Call обязан соответствовать ABI и не создавать циклические зависимости.
    validate_visual_macro_calls(event_graph, functions, macros)?;

    // ------------------------------------------------------------------------
    // 12. VALIDATE VARIABLE NODE CONTRACTS
    // ------------------------------------------------------------------------

    // Проверяем:
    // - существование контракта переменной;
    // - соответствие subtitle имени переменной;
    // - соответствие title типу узла;
    // - корректное количество пинов;
    // - направление каждого пина;
    // - тип каждого пина;
    // - порядок пинов.
    validate_visual_project_variable_nodes(event_graph, globals, functions)?;

    // ------------------------------------------------------------------------
    // 13. VALIDATE EXECUTION PATHS
    // ------------------------------------------------------------------------

    // Проверяем исполнительные связи всех графов.
    // Циклы пока не поддерживаются текущей реализацией Codegen.
    validate_visual_project_execution_paths(event_graph, functions)?;

    // ------------------------------------------------------------------------
    // 14. VALIDATE FLOW NODE CONTRACTS
    // ------------------------------------------------------------------------

    // Проверяем реальные структуры Flow nodes.
    validate_visual_project_flow_node_layouts(event_graph, functions, macros)?;

    Ok(())
}

/// Отчёт о достижимости узлов одного Visual Graph.
///
/// unreachable_connected_node_ids содержит узлы,
/// участвующие в Exec-соединениях, но недостижимые от корневых событий.
///
/// Полностью изолированные узлы в этот список не попадают:
/// пользователь может ещё собирать граф.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualExecutionPathReport {
    pub graph_context: String,
    pub root_node_ids: Vec<String>,
    pub reachable_node_ids: Vec<String>,
    pub unreachable_connected_node_ids: Vec<String>,
}

/// Анализирует достижимость узлов одного графа.
///
/// Корни:
/// - Event Graph: все event_* nodes;
/// - Function Graph: Entry node.
///
/// Переходы:
/// - только по Exec output -> Exec input.
///
/// Data connections не участвуют.
fn analyze_visual_execution_graph(
    graph: &serde_json::Value,
    context: &str,
    is_event_graph: bool,
) -> Result<VisualExecutionPathReport, String> {
    use std::collections::{HashMap, HashSet, VecDeque};

    let nodes = visual_graph_array_field(graph, "nodes", context, MAX_VISUAL_GRAPH_NODES)?;

    let connections =
        visual_graph_array_field(graph, "connections", context, MAX_VISUAL_GRAPH_CONNECTIONS)?;

    let mut node_index = HashMap::<String, &serde_json::Value>::new();

    let mut adjacency = HashMap::<String, Vec<String>>::new();

    let mut connected_nodes = HashSet::<String>::new();

    for (index, node) in nodes.iter().enumerate() {
        let node_context = format!("{context}.nodes[{index}]");

        let node_id =
            visual_graph_string_field(node, "id", &node_context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        let kind = visual_graph_string_field(node, "kind", &node_context, 128, false)?;

        node_index.insert(node_id.to_string(), node);

        adjacency.entry(node_id.to_string()).or_default();

        // Не каждый node является корнем выполнения.
        let is_root = if is_event_graph {
            kind.starts_with("event_")
        } else {
            kind == "entry"
        };

        if is_root {
            // Отдельный список корней построим ниже
            // в стабильном порядке исходных nodes.
        }
    }

    // ------------------------------------------------------------------------
    // BUILD EXECUTION ADJACENCY
    // ------------------------------------------------------------------------

    for (index, connection) in connections.iter().enumerate() {
        let connection_context = format!("{context}.connections[{index}]");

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

        let source_node = node_index
            .get(from_node)
            .ok_or_else(|| format!("Не найден исходный узел: {connection_context}"))?;

        let source_pins = visual_graph_array_field(
            source_node,
            "pins",
            &format!("{context}.nodes.{from_node}"),
            MAX_VISUAL_GRAPH_PINS,
        )?;

        let source_pin = source_pins
            .iter()
            .find(|pin| pin.get("id").and_then(serde_json::Value::as_str) == Some(from_pin))
            .ok_or_else(|| format!("Не найден исходный пин: {connection_context}"))?;

        let pin_type = source_pin
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        // Учитываем только Exec-соединения.
        if pin_type != "exec" {
            continue;
        }

        adjacency
            .entry(from_node.to_string())
            .or_default()
            .push(to_node.to_string());

        connected_nodes.insert(from_node.to_string());
        connected_nodes.insert(to_node.to_string());
    }

    // ------------------------------------------------------------------------
    // FIND ROOTS
    // ------------------------------------------------------------------------

    let mut root_node_ids = Vec::<String>::new();

    for node in nodes {
        let kind = node
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        let id = node
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        let is_root = if is_event_graph {
            kind.starts_with("event_")
        } else {
            kind == "entry"
        };

        if is_root {
            root_node_ids.push(id.to_string());
        }
    }

    // ------------------------------------------------------------------------
    // BREADTH-FIRST SEARCH
    // ------------------------------------------------------------------------

    let mut reachable = HashSet::<String>::new();

    let mut queue = VecDeque::<String>::new();

    for root in &root_node_ids {
        if reachable.insert(root.clone()) {
            queue.push_back(root.clone());
        }
    }

    while let Some(node_id) = queue.pop_front() {
        if let Some(targets) = adjacency.get(&node_id) {
            for target in targets {
                if reachable.insert(target.clone()) {
                    queue.push_back(target.clone());
                }
            }
        }
    }

    // ------------------------------------------------------------------------
    // BUILD STABLE RESULT
    // ------------------------------------------------------------------------

    // Сохраняем порядок исходного массива nodes.
    let mut reachable_node_ids = Vec::<String>::new();

    let mut unreachable_connected_node_ids = Vec::<String>::new();

    for node in nodes {
        let node_id = node
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        if reachable.contains(node_id) {
            reachable_node_ids.push(node_id.to_string());
        } else if connected_nodes.contains(node_id) {
            unreachable_connected_node_ids.push(node_id.to_string());
        }
    }

    // ------------------------------------------------------------------------
    // DATA FLOW CYCLE VALIDATION
    //
    // Execution Flow уже проверяется отдельно.
    // Здесь проверяем зависимости данных:
    //
    // A.Result -> B.A
    // B.Result -> A.A
    //
    // Такие графы могут вызвать бесконечную рекурсию при Codegen.
    // ------------------------------------------------------------------------

    let mut data_adjacency =
        std::collections::HashMap::<String, std::collections::HashSet<String>>::new();

    let mut data_in_degree = std::collections::HashMap::<String, usize>::new();

    for node in nodes {
        let node_id =
            visual_graph_string_field(node, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        data_in_degree.insert(node_id.to_string(), 0);
    }

    // Собираем только связи данных. Exec-соединения здесь не участвуют.
    for connection in connections {
        let from_node = visual_graph_string_field(
            connection,
            "fromNode",
            context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let from_pin = visual_graph_string_field(
            connection,
            "fromPin",
            context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let to_node = visual_graph_string_field(
            connection,
            "toNode",
            context,
            MAX_VISUAL_GRAPH_ID_BYTES,
            false,
        )?;

        let source_node = node_index
            .get(from_node)
            .ok_or_else(|| format!("Не найден исходный узел Data Flow: {context}"))?;

        let source_pins = visual_graph_array_field(
            source_node,
            "pins",
            &format!("{context}.nodes.{from_node}"),
            MAX_VISUAL_GRAPH_PINS,
        )?;

        let source_pin = source_pins
            .iter()
            .find(|pin| pin.get("id").and_then(serde_json::Value::as_str) == Some(from_pin))
            .ok_or_else(|| format!("Не найден исходный пин Data Flow: {context}"))?;

        let source_pin_type = source_pin
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        // Exec-поток анализируется отдельно.
        // В граф зависимостей данных должны попадать только Data-соединения.
        if source_pin_type == "exec" {
            continue;
        }

        let targets = data_adjacency.entry(from_node.to_string()).or_default();

        // Несколько разных Data-пинов между двумя узлами
        // образуют одну зависимость для топологической сортировки.
        if targets.insert(to_node.to_string()) {
            let degree = data_in_degree
                .get_mut(to_node)
                .ok_or_else(|| format!("Нарушена структура Data Flow: {context}"))?;

            *degree += 1;
        }
    }

    // ------------------------------------------------------------------------
    // KAHN TOPOLOGICAL SORT
    // ------------------------------------------------------------------------

    let mut data_queue = std::collections::VecDeque::<String>::new();

    // Сохраняем стабильный порядок исходных nodes.
    for node in nodes {
        let node_id =
            visual_graph_string_field(node, "id", context, MAX_VISUAL_GRAPH_ID_BYTES, false)?;

        if data_in_degree.get(node_id).copied() == Some(0) {
            data_queue.push_back(node_id.to_string());
        }
    }

    let mut processed_data_nodes = 0usize;

    while let Some(node_id) = data_queue.pop_front() {
        processed_data_nodes += 1;

        if let Some(targets) = data_adjacency.get(&node_id) {
            for target in targets {
                let degree = data_in_degree
                    .get_mut(target)
                    .ok_or_else(|| format!("Нарушена структура Data Flow: {context}"))?;

                *degree -= 1;

                if *degree == 0 {
                    data_queue.push_back(target.clone());
                }
            }
        }
    }

    if processed_data_nodes != nodes.len() {
        return Err(format!(
            "Обнаружен цикл передачи данных (Data Flow) в {context}. \
             Циклические выражения не поддерживаются Pawn Codegen"
        ));
    }

    Ok(VisualExecutionPathReport {
        graph_context: context.to_string(),
        root_node_ids,
        reachable_node_ids,
        unreachable_connected_node_ids,
    })
}

/// Анализирует Event Graph и все Function Graph.
///
/// Перед анализом выполняется полная структурная валидация:
/// некорректные ссылки, сигнатуры, соединения и циклы
/// не попадут в отчёт как будто они являются валидными.
///
/// Незавершённые и изолированные узлы не считаются ошибкой.
pub fn analyze_visual_graph_execution_paths(
    content: &str,
) -> Result<Vec<VisualExecutionPathReport>, String> {
    validate_visual_graph_content(content)?;

    if content.len() > MAX_VISUAL_GRAPH_BYTES {
        return Err("Размер визуального графа превышает 8 MiB".into());
    }

    let value: serde_json::Value =
        serde_json::from_str(content).map_err(|error| format!("Некорректный JSON: {error}"))?;

    let event_graph = visual_graph_field(&value, "eventGraph", "project")?;

    let functions =
        visual_graph_array_field(&value, "functions", "project", MAX_VISUAL_GRAPH_FUNCTIONS)?;

    let mut reports = Vec::<VisualExecutionPathReport>::with_capacity(functions.len() + 1);

    reports.push(analyze_visual_execution_graph(
        event_graph,
        "project.eventGraph",
        true,
    )?);

    for (index, function) in functions.iter().enumerate() {
        let context = format!("project.functions[{index}]");

        reports.push(analyze_visual_execution_graph(function, &context, false)?);
    }

    Ok(reports)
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
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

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

    /// Проект с полноценной сигнатурой пользовательской функции.
    ///
    /// Функция:
    /// Compute(value: integer) -> result: integer
    ///
    /// Содержит:
    /// - Entry node;
    /// - Return node;
    /// - Function Call node в Event Graph.
    fn graph_with_function_signature() -> serde_json::Value {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"] = serde_json::json!([
            {
                "id": "node_call",
                "kind": "call",
                "title": "Compute",
                "subtitle": "Function",
                "x": 400.0,
                "y": 120.0,
                "functionId": "fn_compute",
                "pins": [
                    {
                        "id": "call_exec_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "call_value",
                        "name": "value",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "call_exec_out",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "call_result",
                        "name": "result",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }
        ]);

        value["eventGraph"]["connections"] = serde_json::json!([]);

        value["functions"] = serde_json::json!([
            {
                "id": "fn_compute",
                "name": "Compute",
                "inputs": [
                    {
                        "id": "signature_input_value",
                        "name": "value",
                        "type": "integer",
                        "direction": "input"
                    }
                ],
                "outputs": [
                    {
                        "id": "signature_output_result",
                        "name": "result",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "nodes": [
                    {
                        "id": "node_entry",
                        "kind": "entry",
                        "title": "Compute",
                        "subtitle": "Entry",
                        "x": 80.0,
                        "y": 120.0,
                        "pins": [
                            {
                                "id": "entry_exec",
                                "name": "Then",
                                "type": "exec",
                                "direction": "output"
                            },
                            {
                                "id": "entry_value",
                                "name": "value",
                                "type": "integer",
                                "direction": "output"
                            }
                        ],
                        "pinValues": {}
                    },
                    {
                        "id": "node_return",
                        "kind": "return",
                        "title": "Return",
                        "subtitle": "Compute",
                        "x": 480.0,
                        "y": 120.0,
                        "pins": [
                            {
                                "id": "return_exec",
                                "name": "In",
                                "type": "exec",
                                "direction": "input"
                            },
                            {
                                "id": "return_result",
                                "name": "result",
                                "type": "integer",
                                "direction": "input"
                            }
                        ],
                        "pinValues": {}
                    }
                ],
                "connections": [],
                "localVariables": []
            }
        ]);

        value
    }

    /// Создаёт обычный промежуточный Exec node для тестирования.
    ///
    /// Используется для проверки циклов, не изменяя контракты
    /// Entry и Return nodes.
    fn test_exec_node(id: &str, input_pin_id: &str, output_pin_id: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "kind": "custom",
            "title": "Test Exec Node",
            "x": 400.0,
            "y": 300.0,
            "pins": [
                {
                    "id": input_pin_id,
                    "name": "In",
                    "type": "exec",
                    "direction": "input"
                },
                {
                    "id": output_pin_id,
                    "name": "Then",
                    "type": "exec",
                    "direction": "output"
                }
            ],
            "pinValues": {}
        })
    }

    #[test]
    fn accepts_codegen_integration_fixture() {
        let content = include_str!("../../../tests/fixtures/visual-codegen-integration.json");

        assert!(
            validate_visual_graph_content(content).is_ok(),
            "Общий JSON fixture должен проходить Rust Visual Validator"
        );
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
    fn accepts_bounded_arrays_for_all_supported_element_types() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("валидный тестовый проект");

        value["globals"] = serde_json::json!([
            { "id": "var_boolean", "name": "flags", "type": "boolean", "scope": "global", "arrayCapacity": 8 },
            { "id": "var_integer", "name": "scores", "type": "integer", "scope": "global", "arrayCapacity": 16 },
            { "id": "var_float", "name": "weights", "type": "float", "scope": "global", "arrayCapacity": 16 },
            { "id": "var_string", "name": "names", "type": "string", "scope": "global", "arrayCapacity": 8 },
            { "id": "var_vector", "name": "positions", "type": "vector", "scope": "global", "arrayCapacity": 8 },
            { "id": "var_vector2d", "name": "points", "type": "vector2d", "scope": "global", "arrayCapacity": 8 },
            { "id": "var_rotator", "name": "rotations", "type": "rotator", "scope": "global", "arrayCapacity": 8 },
            { "id": "var_transform", "name": "transforms", "type": "transform", "scope": "global", "arrayCapacity": 8 }
        ]);

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Все типы, поддерживаемые PawnArrayLayout, должны проходить валидацию"
        );
    }

    #[test]
    fn rejects_execution_arrays_and_invalid_array_capacity() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("валидный тестовый проект");

        value["globals"] = serde_json::json!([
            { "id": "var_exec", "name": "invalid_array", "type": "exec", "scope": "global", "arrayCapacity": 8 }
        ]);
        assert!(validate_visual_graph_content(&value.to_string()).is_err());

        value["globals"] = serde_json::json!([
            { "id": "var_zero", "name": "invalid_array", "type": "integer", "scope": "global", "arrayCapacity": 0 }
        ]);
        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn accepts_valid_blueprint_struct_definitions() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("валидный тестовый проект");

        value["structs"] = serde_json::json!([
            {
                "id": "struct_player_stats",
                "name": "PlayerStats",
                "fields": [
                    { "id": "field_health", "name": "Health", "type": "integer" },
                    { "id": "field_position", "name": "Position", "type": "vector" },
                    { "id": "field_rotation", "name": "Rotation", "type": "rotator" }
                ]
            }
        ]);

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn accepts_global_and_local_structure_variables_with_known_struct() {
        let mut value = graph_with_local_variable();
        value["structs"] = serde_json::json!([{
            "id": "struct_player",
            "name": "PlayerState",
            "fields": [{ "id": "field_health", "name": "Health", "type": "integer" }]
        }]);
        value["globals"] = serde_json::json!([{
            "id": "var_player",
            "name": "player_state",
            "type": "integer",
            "scope": "global",
            "containerKind": "structure",
            "structureId": "struct_player"
        }]);
        let function_id = value["functions"][0]["id"].as_str()
            .expect("Fixture должен содержать функцию").to_string();
        value["functions"][0]["localVariables"].as_array_mut()
            .expect("Local Variables должны быть массивом")
            .push(serde_json::json!({
                "id": "var_local_player",
                "name": "local_player_state",
                "type": "integer",
                "scope": "local",
                "functionId": function_id,
                "containerKind": "structure",
                "structureId": "struct_player"
            }));
        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_structure_variable_with_unknown_or_conflicting_abi() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();
        value["structs"] = serde_json::json!([{
            "id": "struct_player",
            "name": "PlayerState",
            "fields": [{ "id": "field_health", "name": "Health", "type": "integer" }]
        }]);
        value["globals"] = serde_json::json!([{
            "id": "var_player",
            "name": "player_state",
            "type": "integer",
            "scope": "global",
            "containerKind": "structure",
            "structureId": "struct_missing"
        }]);
        assert!(validate_visual_graph_content(&value.to_string()).is_err());
        value["globals"][0]["structureId"] = serde_json::json!("struct_player");
        // Массив структур теперь является допустимым ABI-контрактом.
        // Проверяем отклонение только некорректной нулевой Capacity.
        value["globals"][0]["arrayCapacity"] = serde_json::json!(0);
        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_duplicate_blueprint_struct_field_names() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("валидный тестовый проект");

        value["structs"] = serde_json::json!([
            {
                "id": "struct_player_stats",
                "name": "PlayerStats",
                "fields": [
                    { "id": "field_a", "name": "Health", "type": "integer" },
                    { "id": "field_b", "name": "health", "type": "float" }
                ]
            }
        ]);

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
    }

    #[test]
    fn rejects_unsupported_blueprint_struct_field_types() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("валидный тестовый проект");

        value["structs"] = serde_json::json!([
            {
                "id": "struct_invalid",
                "name": "InvalidStruct",
                "fields": [
                    { "id": "field_exec", "name": "Execute", "type": "exec" }
                ]
            }
        ]);

        assert!(validate_visual_graph_content(&value.to_string()).is_err());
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

        value["eventGraph"]["nodes"][0]["kind"] = serde_json::json!("var_get");

        value["eventGraph"]["nodes"][0]["varId"] = serde_json::json!("var_score");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Event Graph не должен иметь доступ к локальным переменным"
        );
    }

    #[test]
    fn rejects_local_variable_reference_from_another_function() {
        let mut value = graph_with_local_variable();

        value["functions"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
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
            }));

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Одна функция не должна использовать локальную переменную другой функции"
        );
    }

    #[test]
    fn accepts_global_variable_reference_from_event_graph() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_global",
                "name": "globalScore",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        // Добавляем отдельный Get Variable.
        // Не меняем event_init: у него собственный контракт Exec pins.
        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_global_get",
                "kind": "var_get",
                "title": "Get",
                "subtitle": "globalScore",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_global",
                "pins": [
                    {
                        "id": "pin_global_score",
                        "name": "globalScore",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Event Graph должен иметь доступ к глобальным переменным"
        );
    }

    #[test]
    fn rejects_unknown_variable_reference() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] = serde_json::json!("var_get");

        value["eventGraph"]["nodes"][0]["varId"] = serde_json::json!("missing_variable");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Нельзя ссылаться на несуществующую переменную"
        );
    }

    #[test]
    fn rejects_variable_node_without_variable_id() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] = serde_json::json!("var_get");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(result.is_err(), "Get Variable обязан содержать varId");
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

        // TestFunction не имеет входных и выходных параметров.
        // Поэтому Call должен иметь только два Exec-пина:
        // In -> Then.
        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_valid_call",
                "kind": "call",
                "title": "TestFunction",
                "subtitle": "Function",
                "x": 600.0,
                "y": 300.0,
                "functionId": "fn_test",
                "pins": [
                    {
                        "id": "call_exec_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "call_exec_out",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Function Call с корректной ссылкой и сигнатурой должен приниматься"
        );
    }

    #[test]
    fn rejects_unknown_function_reference() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] = serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] = serde_json::json!("Function");

        value["eventGraph"]["nodes"][0]["functionId"] = serde_json::json!("missing_function");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Нельзя вызывать функцию, которой нет в проекте"
        );
    }

    #[test]
    fn rejects_function_call_without_function_id() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["kind"] = serde_json::json!("call");

        value["eventGraph"]["nodes"][0]["subtitle"] = serde_json::json!("Function");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Обычный Function Call обязан иметь functionId"
        );
    }

    #[test]
    fn accepts_native_call_without_function_id() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        // Удаляем исходные соединения, потому что ниже полностью
        // заменяем набор пинов первого узла.
        value["eventGraph"]["connections"] = serde_json::json!([]);

        let native_node = &mut value["eventGraph"]["nodes"][0];

        native_node["kind"] = serde_json::json!("call");
        native_node["title"] = serde_json::json!("SomeNative");
        native_node["subtitle"] = serde_json::json!("native");

        // Native Call имеет собственный ABI:
        //
        // In
        // Input parameters...
        // Then
        // Ref/out parameters...
        // ReturnValue / Success
        //
        // Здесь тестируем Native без параметров.
        native_node["pins"] = serde_json::json!([
            {
                "id": "native_exec_in",
                "name": "In",
                "type": "exec",
                "direction": "input"
            },
            {
                "id": "native_exec_out",
                "name": "Then",
                "type": "exec",
                "direction": "output"
            }
        ]);

        native_node["pinValues"] = serde_json::json!({});

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Корректный Native Pawn Call не обязан иметь functionId"
        );
    }

    #[test]
    fn rejects_function_reference_on_non_call_node() {
        let mut value = graph_with_local_variable();

        value["eventGraph"]["nodes"][0]["functionId"] = serde_json::json!("fn_test");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "functionId разрешён только для Function Call"
        );
    }

    // ---------------------------------------------------------
    // Function signature contract tests
    // ---------------------------------------------------------

    #[test]
    fn accepts_valid_function_signature_contracts() {
        let value = graph_with_function_signature();

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Корректные Call, Entry и Return nodes должны проходить валидацию"
        );
    }

    #[test]
    fn rejects_function_call_with_missing_parameter_pin() {
        let mut value = graph_with_function_signature();

        value["eventGraph"]["nodes"][0]["pins"]
            .as_array_mut()
            .unwrap()
            .remove(1);

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Function Call не должен пропускать параметры функции"
        );
    }

    #[test]
    fn rejects_function_call_with_incompatible_parameter_type() {
        let mut value = graph_with_function_signature();

        value["eventGraph"]["nodes"][0]["pins"][1]["type"] = serde_json::json!("string");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Тип параметра Call node должен совпадать с сигнатурой функции"
        );
    }

    #[test]
    fn rejects_function_call_with_wrong_parameter_name() {
        let mut value = graph_with_function_signature();

        value["eventGraph"]["nodes"][0]["pins"][1]["name"] = serde_json::json!("wrongValue");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Имя параметра Call node должно совпадать с сигнатурой"
        );
    }

    #[test]
    fn rejects_function_call_with_stale_function_name() {
        let mut value = graph_with_function_signature();

        value["eventGraph"]["nodes"][0]["title"] = serde_json::json!("OldComputeName");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Call node не должен использовать устаревшее имя функции"
        );
    }

    #[test]
    fn rejects_entry_node_with_incompatible_parameter() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["nodes"][0]["pins"][1]["type"] = serde_json::json!("float");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Entry node должен соответствовать входной сигнатуре функции"
        );
    }

    #[test]
    fn rejects_return_node_with_incompatible_output() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["nodes"][1]["pins"][1]["type"] = serde_json::json!("string");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Return node должен соответствовать выходной сигнатуре функции"
        );
    }

    #[test]
    fn rejects_function_signature_with_wrong_input_direction() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["inputs"][0]["direction"] = serde_json::json!("output");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Входные параметры функции обязаны иметь направление input"
        );
    }

    #[test]
    fn rejects_exec_as_function_parameter() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["inputs"][0]["type"] = serde_json::json!("exec");

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Exec не является допустимым типом параметра Pawn-функции"
        );
    }

    #[test]
    fn rejects_duplicate_entry_nodes() {
        let mut value = graph_with_function_signature();

        let mut duplicate = value["functions"][0]["nodes"][0].clone();

        duplicate["id"] = serde_json::json!("node_entry_duplicate");

        value["functions"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);

        let result = validate_visual_graph_content(&value.to_string());

        assert!(
            result.is_err(),
            "Function Graph не должен содержать несколько Entry nodes"
        );
    }

    // ========================================================================
    // PAWN SYMBOL VALIDATION TESTS
    // ========================================================================

    #[test]
    fn rejects_invalid_pawn_function_identifier() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["name"] = serde_json::json!("Calculate-Score");

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Pawn-идентификатор"));
    }

    #[test]
    fn rejects_pawn_identifier_starting_with_digit() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["name"] = serde_json::json!("123Function");

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Pawn-идентификатор"));
    }

    #[test]
    fn rejects_reserved_pawn_function_identifier() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["name"] = serde_json::json!("return");

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("зарезервированным словом"));
    }

    #[test]
    fn rejects_duplicate_function_names_case_insensitive() {
        let mut value = graph_with_function_signature();

        let mut second_function = value["functions"][0].clone();

        second_function["id"] = serde_json::json!("fn_second");

        second_function["name"] = serde_json::json!("compute");

        value["functions"]
            .as_array_mut()
            .unwrap()
            .push(second_function);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Повторяющееся имя"));
    }

    #[test]
    fn rejects_global_variable_and_function_name_collision() {
        let mut value = graph_with_function_signature();

        value["globals"] = serde_json::json!([
            {
                "id": "var_compute",
                "name": "compute",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Повторяющееся имя"));
    }

    #[test]
    fn rejects_duplicate_local_and_input_parameter_names() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["localVariables"] = serde_json::json!([
            {
                "id": "var_value",
                "name": "VALUE",
                "type": "integer",
                "scope": "local",
                "functionId": "fn_compute",
                "defaultValue": "0"
            }
        ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Повторяющееся имя"));
    }

    #[test]
    fn rejects_duplicate_local_variable_names_case_insensitive() {
        let mut value = graph_with_local_variable();

        value["functions"][0]["localVariables"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "var_second",
                "name": "SCORE",
                "type": "integer",
                "scope": "local",
                "functionId": "fn_test",
                "defaultValue": "0"
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Повторяющееся имя"));
    }

    #[test]
    fn rejects_invalid_global_variable_identifier() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_invalid",
                "name": "player-score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Pawn-идентификатор"));
    }

    #[test]
    fn rejects_invalid_function_parameter_identifier() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["inputs"][0]["name"] = serde_json::json!("player value");

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Pawn-идентификатор"));
    }

    #[test]
    fn accepts_valid_pawn_identifiers() {
        let mut value = graph_with_function_signature();

        // --------------------------------------------------------------------
        // FUNCTION DEFINITION
        // --------------------------------------------------------------------

        value["functions"][0]["name"] = serde_json::json!("Calculate_PlayerScore");

        value["functions"][0]["inputs"][0]["name"] = serde_json::json!("player_id");

        value["functions"][0]["outputs"][0]["name"] = serde_json::json!("result_value");

        // --------------------------------------------------------------------
        // EVENT GRAPH FUNCTION CALL
        // --------------------------------------------------------------------

        let event_call = &mut value["eventGraph"]["nodes"][0];

        event_call["title"] = serde_json::json!("Calculate_PlayerScore");

        // Input parameter.
        event_call["pins"][1]["name"] = serde_json::json!("player_id");

        // Return value.
        event_call["pins"][3]["name"] = serde_json::json!("result_value");

        // --------------------------------------------------------------------
        // FUNCTION ENTRY
        // --------------------------------------------------------------------

        let entry = &mut value["functions"][0]["nodes"][0];

        entry["title"] = serde_json::json!("Calculate_PlayerScore");

        entry["pins"][1]["name"] = serde_json::json!("player_id");

        // --------------------------------------------------------------------
        // FUNCTION RETURN
        // --------------------------------------------------------------------

        let return_node = &mut value["functions"][0]["nodes"][1];

        return_node["pins"][1]["name"] = serde_json::json!("result_value");

        assert!(
            validate_visual_graph_content(&value.to_string()).is_ok(),
            "Корректные Pawn identifiers и синхронизированные Function pins должны приниматься"
        );
    }

    // ========================================================================
    // EXECUTION FLOW TESTS
    // ========================================================================

    #[test]
    fn rejects_execution_flow_cycle() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        // Создаём отдельную циклическую компоненту:
        //
        // Cycle A -> Cycle B
        //    ^          |
        //    |__________|
        //
        // Не изменяем Event root и существующие соединения.

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node("node_cycle_a", "cycle_a_in", "cycle_a_out"));

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node("node_cycle_b", "cycle_b_in", "cycle_b_out"));

        value["eventGraph"]["connections"]
            .as_array_mut()
            .unwrap()
            .extend([
                serde_json::json!({
                    "id": "connection_cycle_a_b",
                    "fromNode": "node_cycle_a",
                    "fromPin": "cycle_a_out",
                    "toNode": "node_cycle_b",
                    "toPin": "cycle_b_in"
                }),
                serde_json::json!({
                    "id": "connection_cycle_b_a",
                    "fromNode": "node_cycle_b",
                    "fromPin": "cycle_b_out",
                    "toNode": "node_cycle_a",
                    "toPin": "cycle_a_in"
                }),
            ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("цикл Execution Flow"),
            "Ожидалась ошибка цикла, получено: {error}"
        );
    }

    #[test]
    fn accepts_structured_array_for_each_break_cycle() {
        let fixture = include_str!("../../../tests/fixtures/visual-array-for-each-break.json");

        assert!(
            validate_visual_graph_content(fixture).is_ok(),
            "Break должен завершать For Each, не считаясь произвольным Execution Flow циклом"
        );
    }

    #[test]
    fn accepts_acyclic_execution_flow() {
        let value = valid_visual_graph();

        assert!(validate_visual_graph_content(&value).is_ok());
    }

    #[test]
    fn accepts_multiple_independent_event_roots() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_second_event",
                "kind": "event_connect",
                "title": "OnPlayerConnect",
                "x": 400.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "pin_second_event_out",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_execution_flow_cycle_inside_function_graph() {
        let mut value = graph_with_function_signature();

        // Не меняем Entry и Return:
        // их пины должны соответствовать Function Contract.
        //
        // Добавляем отдельную циклическую компоненту.
        value["functions"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node(
                "node_function_cycle_a",
                "function_cycle_a_in",
                "function_cycle_a_out",
            ));

        value["functions"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node(
                "node_function_cycle_b",
                "function_cycle_b_in",
                "function_cycle_b_out",
            ));

        value["functions"][0]["connections"] = serde_json::json!([
            {
                "id": "connection_function_cycle_a_b",
                "fromNode": "node_function_cycle_a",
                "fromPin": "function_cycle_a_out",
                "toNode": "node_function_cycle_b",
                "toPin": "function_cycle_b_in"
            },
            {
                "id": "connection_function_cycle_b_a",
                "fromNode": "node_function_cycle_b",
                "fromPin": "function_cycle_b_out",
                "toNode": "node_function_cycle_a",
                "toPin": "function_cycle_a_in"
            }
        ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("цикл Execution Flow"),
            "Ожидалась ошибка цикла, получено: {error}"
        );
    }

    // ========================================================================
    // FLOW NODE CONTRACT TESTS
    // ========================================================================

    #[test]
    fn accepts_valid_branch_node_layout() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_branch",
                "kind": "branch",
                "title": "Branch",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "branch_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "branch_condition",
                        "name": "Condition",
                        "type": "boolean",
                        "direction": "input"
                    },
                    {
                        "id": "branch_true",
                        "name": "True",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "branch_false",
                        "name": "False",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_branch_with_wrong_condition_type() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_branch",
                "kind": "branch",
                "title": "Branch",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "branch_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "branch_condition",
                        "name": "Condition",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "branch_true",
                        "name": "True",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "branch_false",
                        "name": "False",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверный тип пина"));
    }

    #[test]
    fn rejects_branch_without_false_output() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_branch",
                "kind": "branch",
                "title": "Branch",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "branch_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "branch_condition",
                        "name": "Condition",
                        "type": "boolean",
                        "direction": "input"
                    },
                    {
                        "id": "branch_true",
                        "name": "True",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверное количество пинов"));
    }

    #[test]
    fn rejects_sequence_with_non_contiguous_outputs() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_sequence",
                "kind": "sequence",
                "title": "Sequence",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "sequence_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "sequence_then_0",
                        "name": "Then 0",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "sequence_then_2",
                        "name": "Then 2",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверное имя пина"));
    }

    #[test]
    fn accepts_sequence_with_four_execution_outputs() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_sequence",
                "kind": "sequence",
                "title": "Sequence",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "sequence_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "sequence_then_0",
                        "name": "Then 0",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "sequence_then_1",
                        "name": "Then 1",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "sequence_then_2",
                        "name": "Then 2",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "sequence_then_3",
                        "name": "Then 3",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_delay_with_wrong_duration_type() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_delay",
                "kind": "delay",
                "title": "Delay",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "delay_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "delay_duration",
                        "name": "Duration",
                        "type": "float",
                        "direction": "input"
                    },
                    {
                        "id": "delay_completed",
                        "name": "Completed",
                        "type": "exec",
                        "direction": "output"
                    }
                ]
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверный тип пина"));
    }

    #[test]
    fn rejects_event_return_with_data_output() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_event_return",
                "kind": "return",
                "title": "Return",
                "x": 500.0,
                "y": 300.0,
                "pins": [
                    {
                        "id": "event_return_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "event_return_value",
                        "name": "Value",
                        "type": "integer",
                        "direction": "input"
                    }
                ]
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверное количество пинов"));
    }

    #[test]
    fn rejects_event_root_with_exec_input() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"][0]["pins"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "event_invalid_input",
                "name": "In",
                "type": "exec",
                "direction": "input"
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("дополнительные Exec-пины"));
    }

    // ========================================================================
    // VARIABLE NODE CONTRACT TESTS
    // ========================================================================

    #[test]
    fn accepts_get_variable_with_matching_contract() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_score",
                "name": "score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_score_get",
                "kind": "var_get",
                "title": "Get",
                "subtitle": "score",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_score",
                "pins": [
                    {
                        "id": "score_output",
                        "name": "score",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_get_variable_with_wrong_pin_type() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_score",
                "name": "score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_score_get",
                "kind": "var_get",
                "title": "Get",
                "subtitle": "score",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_score",
                "pins": [
                    {
                        "id": "score_output",
                        "name": "score",
                        "type": "string",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Неверный тип пина"));
    }

    #[test]
    fn rejects_get_variable_with_stale_name() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_score",
                "name": "score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_score_get",
                "kind": "var_get",
                "title": "Get",
                "subtitle": "oldScore",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_score",
                "pins": [
                    {
                        "id": "score_output",
                        "name": "oldScore",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Устаревшее имя переменной"));
    }

    #[test]
    fn accepts_set_variable_with_matching_contract() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_score",
                "name": "score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_score_set",
                "kind": "var_set",
                "title": "Set",
                "subtitle": "score",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_score",
                "pins": [
                    {
                        "id": "score_set_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "score_set_value",
                        "name": "score",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "score_set_then",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    }
                ],
                "pinValues": {
                    "score_set_value": "100"
                }
            }));

        assert!(validate_visual_graph_content(&value.to_string()).is_ok());
    }

    #[test]
    fn rejects_set_variable_with_stale_name() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["globals"] = serde_json::json!([
            {
                "id": "var_score",
                "name": "score",
                "type": "integer",
                "scope": "global",
                "defaultValue": "0"
            }
        ]);

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "node_score_set",
                "kind": "var_set",
                "title": "Set",
                "subtitle": "oldScore",
                "x": 500.0,
                "y": 300.0,
                "varId": "var_score",
                "pins": [
                    {
                        "id": "score_set_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "score_set_value",
                        "name": "oldScore",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "score_set_then",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }));

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(error.contains("Устаревшее имя переменной"));
    }

    // ========================================================================
    // EXECUTION PATH ANALYSIS TESTS
    // ========================================================================

    #[test]
    fn execution_path_report_finds_event_root_nodes() {
        let content = valid_visual_graph();

        let reports = analyze_visual_graph_execution_paths(&content).unwrap();

        assert_eq!(reports.len(), 1);

        let event_report = &reports[0];

        assert_eq!(event_report.graph_context, "project.eventGraph");

        assert_eq!(event_report.root_node_ids, vec!["node_out"]);

        assert_eq!(event_report.reachable_node_ids, vec!["node_out", "node_in"]);

        assert!(event_report.unreachable_connected_node_ids.is_empty());
    }

    #[test]
    fn execution_path_report_finds_function_entry_reachability() {
        let mut value = graph_with_function_signature();

        // Entry -> Return.
        value["functions"][0]["connections"] = serde_json::json!([
            {
                "id": "connection_entry_return",
                "fromNode": "node_entry",
                "fromPin": "entry_exec",
                "toNode": "node_return",
                "toPin": "return_exec"
            }
        ]);

        let reports = analyze_visual_graph_execution_paths(&value.to_string()).unwrap();

        assert_eq!(reports.len(), 2);

        let function_report = &reports[1];

        assert_eq!(function_report.graph_context, "project.functions[0]");

        assert_eq!(function_report.root_node_ids, vec!["node_entry"]);

        assert_eq!(
            function_report.reachable_node_ids,
            vec!["node_entry", "node_return"]
        );

        assert!(function_report.unreachable_connected_node_ids.is_empty());
    }

    #[test]
    fn execution_path_report_finds_detached_exec_component() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node(
                "node_orphan_a",
                "orphan_a_in",
                "orphan_a_out",
            ));

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node(
                "node_orphan_b",
                "orphan_b_in",
                "orphan_b_out",
            ));

        value["eventGraph"]["connections"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "connection_orphan_a_b",
                "fromNode": "node_orphan_a",
                "fromPin": "orphan_a_out",
                "toNode": "node_orphan_b",
                "toPin": "orphan_b_in"
            }));

        let reports = analyze_visual_graph_execution_paths(&value.to_string()).unwrap();

        let event_report = &reports[0];

        assert!(event_report
            .unreachable_connected_node_ids
            .contains(&"node_orphan_a".to_string()));

        assert!(event_report
            .unreachable_connected_node_ids
            .contains(&"node_orphan_b".to_string()));
    }

    #[test]
    fn execution_path_report_ignores_isolated_exec_nodes() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(test_exec_node(
                "node_isolated",
                "isolated_in",
                "isolated_out",
            ));

        let reports = analyze_visual_graph_execution_paths(&value.to_string()).unwrap();

        let event_report = &reports[0];

        assert!(!event_report
            .unreachable_connected_node_ids
            .contains(&"node_isolated".to_string()));
    }

    #[test]
    fn execution_path_report_handles_missing_function_entry() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["nodes"] = serde_json::json!([
            {
                "id": "node_custom",
                "kind": "custom",
                "title": "Custom",
                "x": 300.0,
                "y": 300.0,
                "pins": [],
                "pinValues": {}
            }
        ]);

        let reports = analyze_visual_graph_execution_paths(&value.to_string()).unwrap();

        let function_report = &reports[1];

        assert!(function_report.root_node_ids.is_empty());

        assert!(function_report.reachable_node_ids.is_empty());
    }

    // ========================================================================
    // FULL JSON PIPELINE TESTS
    // ========================================================================

    #[test]
    fn accepts_visual_project_after_json_round_trip() {
        let value = graph_with_function_signature();

        let serialized = serde_json::to_string(&value).unwrap();

        let restored: serde_json::Value = serde_json::from_str(&serialized).unwrap();

        let normalized = serde_json::to_string(&restored).unwrap();

        assert!(validate_visual_graph_content(&normalized).is_ok());

        assert!(analyze_visual_graph_execution_paths(&normalized).is_ok());
    }

    #[test]
    fn validates_all_function_graphs_in_execution_analysis() {
        let mut value = graph_with_function_signature();

        let mut second_function = value["functions"][0].clone();

        second_function["id"] = serde_json::json!("fn_second");

        second_function["name"] = serde_json::json!("SecondFunction");

        second_function["nodes"][0]["id"] = serde_json::json!("node_second_entry");

        second_function["nodes"][0]["title"] = serde_json::json!("SecondFunction");

        second_function["nodes"][1]["id"] = serde_json::json!("node_second_return");

        // Call node первого графа не связан со второй функцией.
        value["functions"]
            .as_array_mut()
            .unwrap()
            .push(second_function);

        let reports = analyze_visual_graph_execution_paths(&value.to_string()).unwrap();

        assert_eq!(reports.len(), 3);

        assert_eq!(reports[1].graph_context, "project.functions[0]");

        assert_eq!(reports[2].graph_context, "project.functions[1]");
    }

    // ---------------------------------------------------------
    // Diagnostics adapter tests
    // ---------------------------------------------------------

    #[test]
    fn reports_unsupported_visual_project_version() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph())
            .expect("Fixture должен быть корректным JSON");
        value["version"] = serde_json::json!(999);

        let error = validate_visual_graph_content(&value.to_string())
            .expect_err("Неподдерживаемая версия должна быть отклонена");

        assert!(
            error.contains("версия"),
            "Диагностика должна назвать проблему версии: {error}"
        );
        assert!(
            error.contains("999"),
            "Диагностика должна показать полученную версию: {error}"
        );
        assert!(
            error.contains("1"),
            "Диагностика должна показать поддерживаемую версию: {error}"
        );
    }

    #[test]
    fn reports_missing_visual_project_version() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph())
            .expect("Fixture должен быть корректным JSON");
        value
            .as_object_mut()
            .expect("Корень fixture должен быть объектом")
            .remove("version");

        let error = validate_visual_graph_content(&value.to_string())
            .expect_err("Проект без версии должен быть отклонён");

        assert!(
            error.contains("version"),
            "Диагностика должна указывать на отсутствующее поле version: {error}"
        );
    }

    #[test]
    fn rejects_visual_project_version_with_non_integer_type() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph())
            .expect("Fixture должен быть корректным JSON");
        value["version"] = serde_json::json!("1");

        let error = validate_visual_graph_content(&value.to_string())
            .expect_err("Строковая версия не должна приниматься");

        assert!(
            error.contains("version") && error.contains("целым числом"),
            "Диагностика должна объяснять тип поля version: {error}"
        );
    }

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

    #[test]
    fn rejects_data_flow_cycles() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"] = serde_json::json!([
            {
                "id": "data_node_a",
                "kind": "custom",
                "title": "Data A",
                "x": 80.0,
                "y": 80.0,
                "pins": [
                    {
                        "id": "data_a_in",
                        "name": "Input",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "data_a_out",
                        "name": "Output",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            },
            {
                "id": "data_node_b",
                "kind": "custom",
                "title": "Data B",
                "x": 240.0,
                "y": 80.0,
                "pins": [
                    {
                        "id": "data_b_in",
                        "name": "Input",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "data_b_out",
                        "name": "Output",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }
        ]);

        value["eventGraph"]["connections"] = serde_json::json!([
            {
                "id": "data_cycle_a_to_b",
                "fromNode": "data_node_a",
                "fromPin": "data_a_out",
                "toNode": "data_node_b",
                "toPin": "data_b_in"
            },
            {
                "id": "data_cycle_b_to_a",
                "fromNode": "data_node_b",
                "fromPin": "data_b_out",
                "toNode": "data_node_a",
                "toPin": "data_a_in"
            }
        ]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("цикл передачи данных"),
            "Ожидалась ошибка циклической зависимости Data Flow, получено: {error}"
        );
    }

    #[test]
    fn rejects_invalid_builtin_math_pin_layout() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"] = serde_json::json!([
            {
                "id": "invalid_add",
                "kind": "add_int",
                "title": "Integer +",
                "x": 80.0,
                "y": 80.0,
                "pins": [
                    {
                        "id": "invalid_add_a",
                        "name": "A",
                        "type": "integer",
                        "direction": "input"
                    },
                    {
                        "id": "invalid_add_b",
                        "name": "B",
                        "type": "float",
                        "direction": "input"
                    },
                    {
                        "id": "invalid_add_result",
                        "name": "Result",
                        "type": "integer",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            }
        ]);

        value["eventGraph"]["connections"] = serde_json::json!([]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("Неверный тип пина"),
            "Ожидалась ошибка типа математического пина, получено: {error}"
        );
    }

    #[test]
    fn rejects_native_call_with_exec_output_before_arguments() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_visual_graph()).unwrap();

        value["eventGraph"]["nodes"] = serde_json::json!([
            {
                "id": "event_init",
                "kind": "event_init",
                "title": "OnGameModeInit",
                "x": 80.0,
                "y": 80.0,
                "pins": [
                    {
                        "id": "event_then",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    }
                ],
                "pinValues": {}
            },
            {
                "id": "invalid_native",
                "kind": "call",
                "title": "GetPlayerPos",
                "subtitle": "native",
                "x": 280.0,
                "y": 80.0,
                "pins": [
                    {
                        "id": "native_in",
                        "name": "In",
                        "type": "exec",
                        "direction": "input"
                    },
                    {
                        "id": "native_then",
                        "name": "Then",
                        "type": "exec",
                        "direction": "output"
                    },
                    {
                        "id": "native_playerid",
                        "name": "playerid",
                        "type": "integer",
                        "direction": "input"
                    }
                ],
                "pinValues": {}
            }
        ]);

        value["eventGraph"]["connections"] = serde_json::json!([]);

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("Native Call") || error.contains("Native call"),
            "Ожидалась ошибка порядка Native Call pins, получено: {error}"
        );
    }

    #[test]
    fn rejects_array_return_type_for_pawn_function() {
        let mut value = graph_with_function_signature();

        value["functions"][0]["outputs"][0]["type"] = serde_json::json!("vector");

        let error = validate_visual_graph_content(&value.to_string()).unwrap_err();

        assert!(
            error.contains("массивный тип"),
            "Ожидался запрет array return type, получено: {error}"
        );
    } 
    #[test]
    fn accepts_array_data_pin_only_when_source_variable_is_an_array() {
        let graph = serde_json::json!({
            "nodes": [
                {
                    "id": "array_get",
                    "kind": "var_get",
                    "varId": "items",
                    "pins": [{
                        "id": "value_out",
                        "name": "Value",
                        "type": "integer",
                        "direction": "output"
                    }]
                },
                {
                    "id": "array_add",
                    "kind": "array_add",
                    "pins": [{
                        "id": "array_in",
                        "name": "Array",
                        "type": "integer",
                        "direction": "input"
                    }]
                }
            ],
            "connections": [{
                "fromNode": "array_get",
                "fromPin": "value_out",
                "toNode": "array_add",
                "toPin": "array_in"
            }]
        });
        let node = &graph["nodes"][1];
        let arrays = std::collections::HashSet::from(["items".to_string()]);

        assert!(validate_array_node_reference(&graph, node, "test.array_add", &arrays).is_ok());
    }

    #[test]
    fn rejects_legacy_array_operation_variable_id_without_data_pin() {
        let graph = serde_json::json!({
            "nodes": [{
                "id": "array_add",
                "kind": "array_add",
                "varId": "items",
                "pins": [{
                    "id": "array_in",
                    "name": "Array",
                    "type": "wildcard",
                    "direction": "input"
                }]
            }],
            "connections": []
        });
        let arrays = std::collections::HashSet::from(["items".to_string()]);
        let error = validate_array_node_reference(
            &graph,
            &graph["nodes"][0],
            "test.array_add",
            &arrays
        ).expect_err("Array Operation не должна обходить Data Pin через varId");
        assert!(error.contains("не должен хранить прямой Variable ID"));
    }

    #[test]
    fn rejects_scalar_variable_as_array_data_pin_source() {
        let graph = serde_json::json!({
            "nodes": [
                {
                    "id": "scalar_get",
                    "kind": "var_get",
                    "varId": "score",
                    "pins": [{
                        "id": "value_out",
                        "name": "Value",
                        "type": "integer",
                        "direction": "output"
                    }]
                },
                {
                    "id": "array_add",
                    "kind": "array_add",
                    "pins": [{
                        "id": "array_in",
                        "name": "Array",
                        "type": "integer",
                        "direction": "input"
                    }]
                }
            ],
            "connections": [{
                "fromNode": "scalar_get",
                "fromPin": "value_out",
                "toNode": "array_add",
                "toPin": "array_in"
            }]
        });
        let node = &graph["nodes"][1];
        let arrays = std::collections::HashSet::new();

        let error = validate_array_node_reference(&graph, node, "test.array_add", &arrays)
            .expect_err("Scalar Variable не может быть источником Array");
        assert!(error.contains("не является Blueprint Array Variable"));
    }

    #[test]
    fn rejects_array_operation_without_array_connection() {
        let graph = serde_json::json!({
            "nodes": [{
                "id": "array_add",
                "kind": "array_add",
                "pins": [{
                    "id": "array_in",
                    "name": "Array",
                    "type": "integer",
                    "direction": "input"
                }]
            }],
            "connections": []
        });
        let arrays = std::collections::HashSet::new();
        let error = validate_array_node_reference(
            &graph,
            &graph["nodes"][0],
            "test.array_add",
            &arrays
        ).expect_err("Array Operation требует соединение");
        assert!(error.contains("ровно одно подключение"));
    }


    fn structure_handle_graph(target_container: Option<&str>) -> serde_json::Value {
        let mut target_pin = serde_json::json!({
            "id": "structure_in",
            "name": "Structure",
            "type": "integer",
            "direction": "input"
        });
        if let Some(container_kind) = target_container {
            target_pin["containerKind"] = serde_json::Value::String(container_kind.to_string());
        }

        serde_json::json!({
            "nodes": [
                {
                    "id": "structure_get",
                    "kind": "var_get",
                    "title": "Get",
                    "x": 0.0,
                    "y": 0.0,
                    "pins": [{
                        "id": "structure_out",
                        "name": "Structure",
                        "type": "integer",
                        "direction": "output",
                        "containerKind": "structure"
                    }]
                },
                {
                    "id": "structure_set",
                    "kind": "var_set",
                    "title": "Set",
                    "x": 200.0,
                    "y": 0.0,
                    "pins": [target_pin]
                }
            ],
            "connections": [{
                "id": "structure_connection",
                "fromNode": "structure_get",
                "fromPin": "structure_out",
                "toNode": "structure_set",
                "toPin": "structure_in"
            }]
        })
    }

    #[test]
    fn accepts_matching_structure_handle_identity() {
        assert!(validate_structure_handle_identity(Some("player_stats"), Some("player_stats")).is_ok());
    }

    #[test]
    fn rejects_different_structure_handle_identity() {
        let error = validate_structure_handle_identity(Some("player_stats"), Some("vehicle_stats"))
            .expect_err("Разные Blueprint Struct нельзя соединять");
        assert!(error.contains("разные Blueprint Struct"));
    }

    #[test]
    fn rejects_partial_structure_handle_identity() {
        let error = validate_structure_handle_identity(Some("player_stats"), None)
            .expect_err("Нельзя смешивать типизированный и legacy Structure Handle");
        assert!(error.contains("одинаковый structureId"));
    }

    #[test]
    fn rejects_unknown_structure_handle_reference() {
        let mut graph = structure_handle_graph(Some("structure"));
        graph["nodes"][0]["pins"][0]["structureId"] = serde_json::Value::String("missing_struct".to_string());
        let known_struct_ids = std::collections::HashSet::from(["player_stats".to_string()]);
        let mut total_nodes = 0;
        let mut total_connections = 0;

        let error = validate_visual_graph_graph(
            &graph,
            "test.structure",
            &known_struct_ids,
            &mut total_nodes,
            &mut total_connections,
            0,
        ).expect_err("Structure Handle не может ссылаться на отсутствующий Struct");

        assert!(error.contains("неизвестную Blueprint Struct"));
    }

    #[test]
    fn accepts_structure_handle_connection() {
        let graph = structure_handle_graph(Some("structure"));
        let mut total_nodes = 0;
        let mut total_connections = 0;

        validate_visual_graph_graph(
            &graph,
            "test.structure",
            &std::collections::HashSet::new(),
            &mut total_nodes,
            &mut total_connections,
            0,
        )
        .expect("Structure Handle должен соединяться с Structure Handle");
    }

    #[test]
    fn validates_nested_macro_graphs_and_counts_their_nodes() {
        let graph = serde_json::json!({
            "nodes": [{
                "id": "macro_1",
                "kind": "macro",
                "title": "Macro",
                "x": 0.0,
                "y": 0.0,
                "pins": [{
                    "id": "outer_out",
                    "name": "Result",
                    "type": "integer",
                    "direction": "output"
                }],
                "nestedGraph": {
                    "nodes": [{
                        "id": "inner_1",
                        "kind": "literal_int",
                        "title": "Integer",
                        "x": 0.0,
                        "y": 0.0,
                        "pins": [{
                            "id": "inner_out",
                            "name": "Value",
                            "type": "integer",
                            "direction": "output"
                        }]
                    }],
                    "connections": []
                },
                "nestedPinMappings": {
                    "outer_out": { "nodeId": "inner_1", "pinId": "inner_out" }
                }
            }],
            "connections": []
        });
        let mut total_nodes = 0;
        let mut total_connections = 0;

        validate_visual_graph_graph(
            &graph,
            "test.macro",
            &std::collections::HashSet::new(),
            &mut total_nodes,
            &mut total_connections,
            0,
        )
        .expect("Корректный Macro Graph должен проходить проверку");

        assert_eq!(total_nodes, 2, "Вложенные ноды должны входить в общий лимит проекта");
    }

    #[test]
    fn rejects_macro_graph_with_mismatched_interface_mapping() {
        let graph = serde_json::json!({
            "nodes": [{
                "id": "macro_1",
                "kind": "macro",
                "title": "Macro",
                "x": 0.0,
                "y": 0.0,
                "pins": [{
                    "id": "outer_out",
                    "name": "Result",
                    "type": "integer",
                    "direction": "output"
                }],
                "nestedGraph": {
                    "nodes": [{
                        "id": "inner_1",
                        "kind": "literal_int",
                        "title": "Integer",
                        "x": 0.0,
                        "y": 0.0,
                        "pins": [{
                            "id": "inner_out",
                            "name": "Value",
                            "type": "float",
                            "direction": "output"
                        }]
                    }],
                    "connections": []
                },
                "nestedPinMappings": {
                    "outer_out": { "nodeId": "inner_1", "pinId": "inner_out" }
                }
            }],
            "connections": []
        });
        let mut total_nodes = 0;
        let mut total_connections = 0;

        let error = validate_visual_graph_graph(
            &graph,
            "test.macro",
            &std::collections::HashSet::new(),
            &mut total_nodes,
            &mut total_connections,
            0,
        )
        .expect_err("Нельзя принимать Macro Graph с несовпадающими типами интерфейса");

        assert!(error.contains("интерфейс Macro/Collapsed Graph"));
    }

    #[test]
    fn rejects_structure_handle_connection_to_single_pin() {
        let graph = structure_handle_graph(None);
        let mut total_nodes = 0;
        let mut total_connections = 0;

        let error = validate_visual_graph_graph(
            &graph,
            "test.structure",
            &std::collections::HashSet::new(),
            &mut total_nodes,
            &mut total_connections,
            0,
        )
        .expect_err("Structure Handle нельзя подключать к Single pin");

        assert!(error.contains("Несовместимые container handles"));
    }



    #[test]
    fn accepts_standalone_macro_asset_with_typed_interface() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("valid base project");
        value["macros"] = serde_json::json!([{
            "id": "macro_format_message",
            "name": "Format Message",
            "pure": true,
            "inputs": [{
                "id": "macro_input_text",
                "name": "Text",
                "type": "string",
                "direction": "input"
            }],
            "outputs": [{
                "id": "macro_output_result",
                "name": "Result",
                "type": "string",
                "direction": "output"
            }],
            "nodes": [],
            "connections": [],
            "localVariables": []
        }]);

        assert!(validate_visual_graph_value(&value).is_ok());
    }

    #[test]
    fn rejects_duplicate_macro_abi_names_across_input_and_output() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("valid base project");
        value["macros"] = serde_json::json!([{
            "id": "macro_duplicate_names",
            "name": "Duplicate Names",
            "pure": false,
            "inputs": [{
                "id": "macro_in",
                "name": "Value",
                "type": "integer",
                "direction": "input"
            }],
            "outputs": [{
                "id": "macro_out",
                "name": "value",
                "type": "integer",
                "direction": "output"
            }],
            "nodes": [],
            "connections": [],
            "localVariables": []
        }]);

        let error = validate_visual_graph_value(&value)
            .expect_err("Macro ABI names must be unique regardless of direction");
        assert!(error.contains("Повторяющееся имя Macro ABI пина"));
    }

    #[test]
    fn rejects_pure_macro_without_output() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("valid base project");
        value["macros"] = serde_json::json!([{
            "id": "macro_empty_pure",
            "name": "Empty Pure",
            "pure": true,
            "inputs": [],
            "outputs": [],
            "nodes": [],
            "connections": [],
            "localVariables": []
        }]);

        let error = validate_visual_graph_value(&value)
            .expect_err("Pure Macro must expose at least one output");
        assert!(error.contains("Pure Macro должен иметь минимум один выход"));
    }

    #[test]
    fn rejects_exec_pin_in_macro_data_abi() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("valid base project");
        value["macros"] = serde_json::json!([{
            "id": "macro_exec_abi",
            "name": "Invalid Exec ABI",
            "pure": false,
            "inputs": [{
                "id": "macro_exec",
                "name": "Flow",
                "type": "exec",
                "direction": "input"
            }],
            "outputs": [],
            "nodes": [],
            "connections": [],
            "localVariables": []
        }]);

        let error = validate_visual_graph_value(&value)
            .expect_err("Macro ABI only contains typed data parameters");
        assert!(error.contains("Exec не допускается в Macro Data ABI"));
    }

    #[test]
    fn rejects_duplicate_macro_asset_ids() {
        let mut value: serde_json::Value =
            serde_json::from_str(&valid_visual_graph()).expect("valid base project");
        value["macros"] = serde_json::json!([
            {
                "id": "macro_duplicate",
                "name": "First",
                "pure": false,
                "inputs": [],
                "outputs": [],
                "nodes": [],
                "connections": [],
                "localVariables": []
            },
            {
                "id": "macro_duplicate",
                "name": "Second",
                "pure": false,
                "inputs": [],
                "outputs": [],
                "nodes": [],
                "connections": [],
                "localVariables": []
            }
        ]);

        let error = validate_visual_graph_value(&value)
            .expect_err("duplicate macro IDs must be rejected");
        assert!(error.contains("Повторяющийся ID Macro Asset"));
    }

}


#[cfg(test)]
mod macro_call_contract_tests {
    use super::validate_visual_macro_calls;
    use serde_json::{json, Value};

    fn output_pin(id: &str) -> Value {
        json!({ "id": id, "name": "Result", "type": "integer", "direction": "output" })
    }

    fn call_node(target_id: &str, target_name: &str) -> Value {
        json!({
            "id": format!("call_{target_id}"),
            "kind": "macro_call",
            "title": target_name,
            "macroId": target_id,
            "x": 0.0,
            "y": 0.0,
            "pins": [output_pin("call_result")]
        })
    }

    fn macro_asset(id: &str, name: &str, nodes: Vec<Value>) -> Value {
        json!({
            "id": id,
            "name": name,
            "pure": true,
            "inputs": [],
            "outputs": [output_pin("asset_result")],
            "nodes": nodes,
            "connections": [],
            "localVariables": []
        })
    }

    #[test]
    fn rejects_macro_call_with_unknown_asset_id() {
        let event = json!({ "nodes": [call_node("missing_macro", "Missing")] });
        let error = validate_visual_macro_calls(&event, &[], &[])
            .expect_err("unknown macro references must fail");
        assert!(error.contains("Неизвестный Macro Asset"));
    }

    #[test]
    fn rejects_macro_call_with_wrong_abi() {
        let mut call = call_node("macro_one", "MacroOne");
        call["pins"] = json!([]);
        let event = json!({ "nodes": [call] });
        let macros = vec![macro_asset("macro_one", "MacroOne", vec![])];
        let error = validate_visual_macro_calls(&event, &[], &macros)
            .expect_err("a call with missing ABI pins must fail");
        assert!(error.contains("Неверное количество пинов"));
    }

    #[test]
    fn rejects_recursive_macro_dependency() {
        let first = macro_asset("macro_a", "MacroA", vec![call_node("macro_b", "MacroB")]);
        let second = macro_asset("macro_b", "MacroB", vec![call_node("macro_a", "MacroA")]);
        let event = json!({ "nodes": [] });
        let error = validate_visual_macro_calls(&event, &[], &[first, second])
            .expect_err("recursive macro graph must fail");
        assert!(error.contains("циклическая зависимость Macro Asset"));
    }

    #[test]
    fn accepts_acyclic_macro_dependency() {
        let first = macro_asset("macro_a", "MacroA", vec![call_node("macro_b", "MacroB")]);
        let second = macro_asset("macro_b", "MacroB", vec![]);
        let event = json!({ "nodes": [] });
        validate_visual_macro_calls(&event, &[], &[first, second])
            .expect("acyclic macro graph should pass");
    }
}
