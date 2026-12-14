# Visual State & Commands Architecture

## Target dependency graph

```text
UI components
    │
    ▼
compatibility API: $lib/visual/store
    │
    ▼
Visual Feature Commands ─────────────── Application
    │                                      │
    ├─ Graph Context                       ├─ Project Session
    ├─ Graph Integrity                     ├─ Rust Codegen adapter
    ├─ Selection                           └─ Persistence adapter
    ├─ Nodes / Pins
    ├─ Connections
    ├─ Variables
    ├─ Functions
    └─ Clipboard
    │
    ▼
Visual Feature State
    ├─ Project + Undo/Redo
    ├─ Editor / Canvas
    └─ Diagnostics

Domain contracts and node library are leaf dependencies.
Production Pawn compilation crosses the IPC boundary into Rust.
```

## State ownership

| State | Owner | Persisted |
| --- | --- | --- |
| VisualProject | `state/project.ts` | Yes |
| Undo / Redo snapshots | `state/project.ts` | No |
| Active graph and selection | `state/editor.ts` | No |
| Canvas camera and linking | `state/editor.ts` | No |
| SourceMap diagnostics | `state/diagnostics.ts` | No |
| Copy/Paste buffer | `commands/clipboard.ts` | No |

Only VisualProject is serialized. UI state and editor history never enter compiler input
unless they are explicitly represented in VisualProject domain contracts.

## Mutation contract

1. Command receives stable project identifiers, never array indexes as public identity.
2. Command reads the active graph through `graph-context.ts`.
3. Mutation produces a new Project snapshot through the single writable store.
4. Graph Integrity removes invalid edges after structure-changing operations.
5. A multi-step user action is wrapped in one history transaction.
6. Editor-only state is updated after the domain mutation succeeds.

## Compatibility strategy

Existing UI imports continue to resolve through `src/lib/visual/store.ts`.
The facade contains exports only; implementations live in feature-owned modules.
Existing `editor-state.ts` and `diagnostics.ts` paths also forward to Feature State.

No duplicate state is introduced during migration. The old facade can be removed only
after repository-wide imports have moved to the Visual Feature public API.

## Pawn Codegen ownership

The Frontend does not build production Pawn text. Production generation is:

`VisualProject`
→ Tauri `generate_pawn_with_source_map_from_json`
→ Rust Validator
→ Typed Visual IR
→ IR / SourceMap validation
→ Pawn Backend preflight
→ Pawn source + SourceMap.

TypeScript `codegen.ts` is isolated behind `legacy-preview.ts` and must never be used
for production generation, saving, compilation, or server execution.
