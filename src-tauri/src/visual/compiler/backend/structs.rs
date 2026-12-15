use super::super::ir::{IrStruct, IrType};
use super::types::{validate_pawn_identifier, PawnType};
use super::backend_diagnostic;
use crate::diagnostics::Diagnostic;

/// Генерирует декларацию Pawn enum для Blueprint Struct.
///
/// Каждое поле становится стабильным enum index. Составные значения
/// занимают непрерывный диапазон cells, совместимый с Pawn ABI.
pub(super) fn emit_struct_declaration(structure: &IrStruct) -> Result<String, Diagnostic> {
    let enum_name = format!("E_{}", structure.name);
    validate_pawn_identifier(&enum_name)?;

    let mut lines = Vec::with_capacity(structure.fields.len() + 2);
    lines.push(format!("enum {}", enum_name));
    lines.push("{".to_string());

    for (index, field) in structure.fields.iter().enumerate() {
        let field_name = format!("{}_{}", structure.name, field.name);
        validate_pawn_identifier(&field_name)?;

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
    Ok(lines.join("\\n"))
}

#[cfg(test)]
mod tests {
    use super::emit_struct_declaration;
    use crate::visual::compiler::ir::{IrStruct, IrStructField, IrType};

    #[test]
    fn emits_pawn_enum_layout_with_scalar_and_composite_fields() {
        let structure = IrStruct {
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
        };

        let generated = emit_struct_declaration(&structure).expect("Pawn enum должен генерироваться");
        assert!(generated.contains("    PlayerState_Health,"));
        assert!(generated.contains("    bool:PlayerState_Alive,"));
        assert!(generated.contains("    Float:PlayerState_Position[3],"));
        assert!(generated.contains("    Float:PlayerState_Rotation[3],"));
        assert!(generated.contains("    Float:PlayerState_Transform[9],"));
        assert!(generated.contains("    PlayerState_Name[144]\\n}"));
    }

    #[test]
    fn rejects_invalid_generated_pawn_identifiers() {
        let structure = IrStruct {
            id: "struct_invalid".to_string(),
            name: "Player-State".to_string(),
            fields: vec![IrStructField { id: "field".to_string(), name: "Value".to_string(), data_type: IrType::Integer }],
        };
        assert!(emit_struct_declaration(&structure).is_err());
    }
}
