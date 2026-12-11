//! Pawn Symbol Table и Scope Manager.
//!
//! Отвечает за:
//! - регистрацию объявлений;
//! - глобальные и локальные символы;
//! - иерархию Scope;
//! - поиск символов с учётом родительских областей;
//! - разрешение ссылок на объявления;
//! - диагностику повторных объявлений.

mod builder;
mod scope;
mod symbol;
mod table;

pub use builder::{build_symbol_table, SymbolTableBuildResult};
pub use scope::{Scope, ScopeId, ScopeKind};
pub use symbol::{Symbol, SymbolId, SymbolKind, SymbolModifiers, SymbolReference};
pub use table::SymbolTable;

#[cfg(test)]
mod tests {
    use crate::pawn::parse_source;

    use super::{build_symbol_table, ScopeKind, SymbolKind};

    fn build(source: &str) -> super::SymbolTableBuildResult {
        let parsed = parse_source(source, "file:///test/main.pwn");

        build_symbol_table(&parsed.program, "file:///test/main.pwn")
    }

    #[test]
    fn creates_global_scope() {
        let result = build("");

        assert_eq!(result.table.scope_count(), 1);
        assert_eq!(result.table.root_scope().0, 0);

        let root = result.table.scope(result.table.root_scope()).unwrap();

        assert_eq!(root.kind, ScopeKind::Global);
        assert!(root.parent.is_none());
    }

    #[test]
    fn indexes_global_variables() {
        let result = build(
            r#"
            new globalHealth = 100;
            new Float:globalSpeed = 2.5;
            "#,
        );

        assert!(!result.has_errors());

        let health = result.table.lookup_global("globalHealth").unwrap();
        let speed = result.table.lookup_global("globalSpeed").unwrap();

        assert_eq!(health.kind, SymbolKind::Variable);
        assert_eq!(speed.kind, SymbolKind::Variable);
        assert_eq!(speed.tag.as_deref(), Some("Float"));
    }

    #[test]
    fn indexes_constants() {
        let result = build(
            r#"
            const MAX_PLAYERS = 100;
            "#,
        );

        let symbol = result.table.lookup_global("MAX_PLAYERS").unwrap();

        assert_eq!(symbol.kind, SymbolKind::Constant);
        assert!(symbol.modifiers.is_const);
    }

    #[test]
    fn indexes_functions() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                return 1;
            }
            "#,
        );

        let function = result.table.lookup_global("OnGameModeInit").unwrap();

        assert_eq!(function.kind, SymbolKind::Function);
        assert!(function.modifiers.is_public);
        assert!(function.definition.is_some());
    }

    #[test]
    fn indexes_native_and_forward_prototypes() {
        let result = build(
            r#"
            native GivePlayerMoney(playerid, money);
            forward OnPlayerSpawn(playerid);
            "#,
        );

        assert_eq!(
            result.table.lookup_global("GivePlayerMoney").unwrap().kind,
            SymbolKind::Native,
        );

        assert_eq!(
            result.table.lookup_global("OnPlayerSpawn").unwrap().kind,
            SymbolKind::Forward,
        );
    }

    #[test]
    fn merges_forward_declaration_with_function_definition() {
        let result = build(
            r#"
            forward UpdatePlayer(playerid);

            public UpdatePlayer(playerid)
            {
                return 1;
            }
            "#,
        );

        assert!(!result.has_errors());

        let function = result.table.lookup_global("UpdatePlayer").unwrap();

        assert_eq!(function.kind, SymbolKind::Function);
        assert_eq!(function.declarations.len(), 2);
        assert!(function.definition.is_some());
    }

    #[test]
    fn indexes_function_parameters() {
        let result = build(
            r#"
            public GiveMoney(playerid, amount)
            {
                return amount;
            }
            "#,
        );

        let function_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Function)
            .unwrap();

        assert!(result
            .table
            .lookup_local(function_scope.id, "playerid")
            .is_some());

        assert!(result
            .table
            .lookup_local(function_scope.id, "amount")
            .is_some());

        assert_eq!(
            result
                .table
                .lookup_local(function_scope.id, "amount")
                .unwrap()
                .kind,
            SymbolKind::Parameter,
        );
    }

    #[test]
    fn indexes_local_variables() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                new playerHealth = 100;
                return playerHealth;
            }
            "#,
        );

        let function_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Function)
            .unwrap();

        assert!(result
            .table
            .lookup_local(function_scope.id, "playerHealth")
            .is_some());
    }

    #[test]
    fn resolves_global_reference_from_function_scope() {
        let result = build(
            r#"
            new globalHealth = 100;

            public OnGameModeInit()
            {
                return globalHealth;
            }
            "#,
        );

        let global = result.table.lookup_global("globalHealth").unwrap();

        let reference = result
            .table
            .references()
            .iter()
            .find(|reference| reference.name == "globalHealth")
            .unwrap();

        assert_eq!(reference.resolved, Some(global.id));
    }

    #[test]
    fn resolves_local_references() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                new playerHealth = 100;
                playerHealth = playerHealth + 10;
                return playerHealth;
            }
            "#,
        );

        let local = result
            .table
            .symbols()
            .iter()
            .find(|symbol| symbol.name == "playerHealth")
            .unwrap();

        let references: Vec<_> = result.table.references_to(local.id).collect();

        assert_eq!(references.len(), 3);
    }

    #[test]
    fn creates_nested_block_scopes() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                new playerHealth = 100;

                if (playerHealth > 0)
                {
                    new bonusHealth = 50;
                    playerHealth += bonusHealth;
                }

                return playerHealth;
            }
            "#,
        );

        let function_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Function)
            .unwrap();

        let block_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Block)
            .unwrap();

        assert_eq!(block_scope.parent, Some(function_scope.id));

        assert!(result
            .table
            .lookup_local(block_scope.id, "bonusHealth")
            .is_some());

        assert!(result
            .table
            .lookup(block_scope.id, "playerHealth")
            .is_some());

        assert!(result
            .table
            .lookup_local(function_scope.id, "bonusHealth")
            .is_none());
    }

    #[test]
    fn supports_variable_shadowing_in_nested_scope() {
        let result = build(
            r#"
            new health = 100;

            public OnGameModeInit()
            {
                new health = 50;

                if (true)
                {
                    new health = 10;
                    health++;
                }

                return health;
            }
            "#,
        );

        assert!(!result.has_errors());

        let global = result.table.lookup_global("health").unwrap();

        let function_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Function)
            .unwrap();

        let function_local = result
            .table
            .lookup_local(function_scope.id, "health")
            .unwrap();

        let block_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::Block)
            .unwrap();

        let block_local = result.table.lookup_local(block_scope.id, "health").unwrap();

        assert_ne!(global.id, function_local.id);
        assert_ne!(function_local.id, block_local.id);

        assert_eq!(
            result.table.lookup(block_scope.id, "health").unwrap().id,
            block_local.id,
        );

        assert_eq!(
            result.table.lookup(function_scope.id, "health").unwrap().id,
            function_local.id,
        );
    }

    #[test]
    fn creates_for_loop_scope() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                for (new index = 0; index < 10; index++)
                {
                    printf("%d", index);
                }

                return 1;
            }
            "#,
        );

        let for_scope = result
            .table
            .scopes()
            .iter()
            .find(|scope| scope.kind == ScopeKind::For)
            .unwrap();

        assert!(result.table.lookup_local(for_scope.id, "index").is_some());
    }

    #[test]
    fn indexes_enum_and_members() {
        let result = build(
            r#"
            enum PlayerData
            {
                playerHealth,
                playerArmour
            };
            "#,
        );

        assert_eq!(
            result.table.lookup_global("PlayerData").unwrap().kind,
            SymbolKind::Enum,
        );

        let health = result.table.lookup_global("playerHealth").unwrap();

        assert_eq!(health.kind, SymbolKind::EnumMember);
        assert!(health.modifiers.is_const);
        assert_eq!(health.tag.as_deref(), Some("PlayerData"));
    }

    #[test]
    fn reports_duplicate_symbols_in_same_scope() {
        let result = build(
            r#"
            new playerHealth = 100;
            new playerHealth = 50;
            "#,
        );

        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_DUPLICATE_SYMBOL" }));
    }

    #[test]
    fn does_not_report_shadowing_as_duplicate() {
        let result = build(
            r#"
            new health = 100;

            public OnGameModeInit()
            {
                new health = 50;
                return health;
            }
            "#,
        );

        assert!(!result
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code.as_str() == "PAWN_DUPLICATE_SYMBOL" }));
    }

    #[test]
    fn preserves_unresolved_references_for_future_include_index() {
        let result = build(
            r#"
            public OnGameModeInit()
            {
                GivePlayerMoney(0, 100);
                return 1;
            }
            "#,
        );

        assert!(result
            .table
            .unresolved_references()
            .any(|reference| reference.name == "GivePlayerMoney"));
    }

    #[test]
    fn references_to_symbol_are_queryable() {
        let result = build(
            r#"
            new globalHealth = 100;

            public OnGameModeInit()
            {
                globalHealth++;
                return globalHealth;
            }
            "#,
        );

        let symbol = result.table.lookup_global("globalHealth").unwrap();

        assert_eq!(result.table.references_to(symbol.id).count(), 2,);
    }

    #[test]
    fn indexes_array_dimensions() {
        let result = build(
            r#"
            new playerScores[100];
            "#,
        );

        let symbol = result.table.lookup_global("playerScores").unwrap();

        assert!(symbol.is_array());
        assert_eq!(symbol.dimensions, 1);
    }
}
