use super::super::ir::{IrStruct, IrVariable};
use super::types::{emit_variable_declaration, validate_pawn_identifier, PawnType};
use super::backend_diagnostic;
use crate::diagnostics::Diagnostic;

/// Генерирует декларацию Pawn enum для Blueprint Struct.
///
/// Каждое поле становится стабильным enum index. Составные значения
/// занимают непрерывный диапазон cells, совместимый с Pawn ABI.
pub(super) fn emit_struct_declaration(structure: &IrStruct) -> Result<String, Diagnostic> {
    let enum_name = format!("E_{}", structure.name);
    validate_pawn_identifier(&enum_name)?;

    if structure.fields.is_empty() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_EMPTY_STRUCT",
            format!("Blueprint Struct {} не содержит полей", structure.name),
        ));
    }

    let mut field_names = std::collections::HashSet::new();
    let mut lines = Vec::with_capacity(structure.fields.len() + 2);
    lines.push(format!("enum {}", enum_name));
    lines.push("{".to_string());

    for (index, field) in structure.fields.iter().enumerate() {
        let field_name = format!("{}_{}", structure.name, field.name);
        validate_pawn_identifier(&field_name)?;

        if !field_names.insert(field_name.to_ascii_lowercase()) {
            return Err(backend_diagnostic(
                "VISUAL_BACKEND_DUPLICATE_STRUCT_FIELD",
                format!("Blueprint Struct {} содержит конфликтующее поле {}", structure.name, field.name),
            ));
        }

        let pawn_type = PawnType::from_ir(field.data_type).ok_or_else(|| {
            backend_diagnostic(
                "VISUAL_BACKEND_INVALID_STRUCT_FIELD_TYPE",
                format!("Поле {}.{} имеет неподдерживаемый тип {:?}", structure.name, field.name, field.data_type),
            )
        })?;

        let mut declaration = format!("    {}{}", pawn_type.tag_prefix(), field_name);
        if let Some(length) = pawn_type.array_length() {
            declaration.push_str(&format!("[{}]", length));
        }
        if index + 1 < structure.fields.len() {
            declaration.push(',');
        }
        lines.push(declaration);
    }

    lines.push("}".to_string());
    Ok(lines.join("\n"))
}

/// Генерирует Pawn storage для одного экземпляра пользовательской структуры.
///
/// Pawn enum задаёт layout полей, а последняя размерность массива
/// использует этот enum как индексный ABI.
pub(super) fn emit_struct_instance_declaration(
    structure: &IrStruct,
    instance_name: &str,
    capacity: Option<usize>,
) -> Result<String, Diagnostic> {
    validate_pawn_identifier(instance_name)?;
    // Проверяем layout до создания storage, чтобы не ссылаться на пустой enum.
    emit_struct_declaration(structure)?;

    match capacity {
        Some(0) => Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_STRUCT_CAPACITY",
            "Capacity экземпляра Blueprint Struct должна быть больше нуля",
        )),
        Some(capacity) if capacity > 4096 => Err(backend_diagnostic(
            "VISUAL_BACKEND_INVALID_STRUCT_CAPACITY",
            "Capacity массива Blueprint Struct не должна превышать 4096",
        )),
        Some(capacity) => Ok(format!(
            "new {}[{}][E_{}];",
            instance_name, capacity, structure.name
        )),
        None => Ok(format!("new {}[E_{}];", instance_name, structure.name)),
    }
}

/// Генерирует объявление scalar/Structure Variable через единый ABI boundary.
pub(super) fn emit_variable_declaration_with_structs(
    variable: &IrVariable,
    structures: &[IrStruct],
) -> Result<String, Diagnostic> {
    let Some(structure_id) = variable.structure_id.as_deref() else {
        return emit_variable_declaration(variable);
    };

    if !variable.array_default_values.is_empty() || variable.default_value.is_some() {
        return Err(backend_diagnostic(
            "VISUAL_BACKEND_CONFLICTING_STRUCT_STORAGE",
            format!("Structure Variable {} содержит несовместимые scalar/array defaults", variable.name),
        ));
    }

    let structure = structures.iter().find(|structure| structure.id == structure_id).ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_STRUCT_NOT_FOUND",
            format!("Blueprint Struct {} для переменной {} не найдена", structure_id, variable.name),
        )
    })?;

    emit_struct_instance_declaration(structure, &variable.name, variable.array_capacity)
}

/// Возвращает Pawn-выражение доступа к полю экземпляра структуры.
///
/// Для экземпляра в массиве передайте выражение индекса, например
/// "playerid"; для одиночного экземпляра передайте None.
pub(super) fn emit_struct_member_access(
    structure: &IrStruct,
    instance_name: &str,
    field_id: &str,
    instance_index: Option<&str>,
) -> Result<String, Diagnostic> {
    validate_pawn_identifier(instance_name)?;
    let field = structure.fields.iter().find(|field| field.id == field_id).ok_or_else(|| {
        backend_diagnostic(
            "VISUAL_BACKEND_UNKNOWN_STRUCT_FIELD",
            format!("Поле {} не найдено в Blueprint Struct {}", field_id, structure.name),
        )
    })?;
    let field_symbol = format!("{}_{}", structure.name, field.name);
    validate_pawn_identifier(&field_symbol)?;

    Ok(match instance_index {
        Some(index) => format!("{}[{}][{}]", instance_name, index, field_symbol),
        None => format!("{}[{}]", instance_name, field_symbol),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        emit_struct_declaration, emit_struct_instance_declaration, emit_struct_member_access,
    };
    use crate::visual::compiler::ir::{IrStruct, IrStructField, IrType, IrVariable, IrVariableScope};

    fn player_state() -> IrStruct {
        IrStruct {
            id: "struct_player".to_string(),
            name: "PlayerState".to_string(),
            fields: vec![
                IrStructField { id: "health".to_string(), name: "Health".to_string(), data_type: IrType::Integer },
                IrStructField { id: "alive".to_string(), name: "Alive".to_string(), data_type: IrType::Boolean },
                IrStructField { id: "position".to_string(), name: "Position".to_string(), data_type: IrType::Vector3 },
                IrStructField { id: "rotation".to_string(), name: "Rotation".to_string(), data_type: IrType::Rotator },
                IrStructField { id: "transform".to_string(), name: "Transform".to_string(), data_type: IrType::Transform },
                IrStructField { id: "name".to_string(), name: "Name".to_string(), data_type: IrType::String },
            ],
        }
    }

    #[test]
    fn emits_pawn_enum_layout_with_scalar_and_composite_fields() {
        let generated = emit_struct_declaration(&player_state())
            .expect("Pawn enum должен генерироваться");
        assert!(generated.contains("    PlayerState_Health,"));
        assert!(generated.contains("    bool:PlayerState_Alive,"));
        assert!(generated.contains("    Float:PlayerState_Position[3],"));
        assert!(generated.contains("    Float:PlayerState_Rotation[3],"));
        assert!(generated.contains("    Float:PlayerState_Transform[9],"));
        assert!(generated.contains("    PlayerState_Name[144]\n}"));
    }

    #[test]
    fn emits_single_and_bounded_struct_storage() {
        let structure = player_state();
        assert_eq!(
            emit_struct_instance_declaration(&structure, "player_state", None).unwrap(),
            "new player_state[E_PlayerState];"
        );
        assert_eq!(
            emit_struct_instance_declaration(&structure, "player_states", Some(100)).unwrap(),
            "new player_states[100][E_PlayerState];"
        );
        assert!(emit_struct_instance_declaration(&structure, "players", Some(0)).is_err());
    }

    #[test]
    fn emits_structure_variable_storage_and_rejects_unknown_structs() {
        let structure = player_state();
        let variable = IrVariable {
            id: "var_player_state".to_string(),
            name: "player_state".to_string(),
            data_type: IrType::Integer,
            scope: IrVariableScope::Global,
            owner_function_id: None,
            default_value: None,
            array_capacity: None,
            array_default_values: Vec::new(),
            structure_id: Some("struct_player".to_string()),
        };
        assert_eq!(
            super::emit_variable_declaration_with_structs(&variable, std::slice::from_ref(&structure)).unwrap(),
            "new player_state[E_PlayerState];"
        );
        let mut array_variable = variable.clone();
        array_variable.name = "player_states".to_string();
        array_variable.array_capacity = Some(32);
        assert_eq!(
            super::emit_variable_declaration_with_structs(&array_variable, std::slice::from_ref(&structure)).unwrap(),
            "new player_states[32][E_PlayerState];"
        );
        array_variable.array_capacity = Some(4097);
        assert!(super::emit_variable_declaration_with_structs(&array_variable, std::slice::from_ref(&structure)).is_err());
        let mut missing = variable;
        missing.structure_id = Some("struct_missing".to_string());
        assert!(super::emit_variable_declaration_with_structs(&missing, &[structure]).is_err());
    }

    #[test]
    fn resolves_struct_members_by_stable_field_id() {
        let structure = player_state();
        assert_eq!(
            emit_struct_member_access(&structure, "player_states", "health", Some("playerid")).unwrap(),
            "player_states[playerid][PlayerState_Health]"
        );
        assert_eq!(
            emit_struct_member_access(&structure, "player_state", "position", None).unwrap(),
            "player_state[PlayerState_Position]"
        );
        assert!(emit_struct_member_access(&structure, "player_state", "missing", None).is_err());
    }

    #[test]
    fn rejects_empty_struct_and_invalid_identifiers() {
        let mut empty = player_state();
        empty.fields.clear();
        assert!(emit_struct_declaration(&empty).is_err());
        assert!(emit_struct_instance_declaration(&player_state(), "bad-name", None).is_err());
    }
}
