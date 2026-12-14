# Rust Visual Compiler Architecture

## Ownership

Rust Visual Compiler — единственный production Pawn Codegen в Samp Engine.
Frontend не строит Pawn source и не принимает решений о Pawn ABI.

## Pipeline

```text
Tauri command
  └─ compiler::pipeline::compile_visual_project_json
      ├─ lowering::lower_visual_project_json
      │   ├─ bounded JSON parse into serde_json::Value (once)
      │   ├─ structural / semantic graph validation on the same Value
      │   ├─ VisualProject typed deserialization from the validated Value
      │   ├─ typed Visual IR construction
      │   ├─ expression and control-flow lowering
      │   └─ IR / SourceMap validation
      └─ backend::PawnSourceGenerator
          ├─ backend preflight
          ├─ header and includes
          ├─ global variables
          ├─ function modules
          ├─ event callbacks
          ├─ Pawn entry point
          └─ generated source mappings
```

## Module ownership

| Module | Responsibility |
| --- | --- |
| `visual/model.rs` | Serde model for persisted VisualProject v1 |
| `visual/validator.rs` | Input JSON structure, limits and graph semantics |
| `visual/compiler/ir.rs` | Typed compiler IR and stable Operation IDs |
| `visual/compiler/lowering.rs` | Validated model -> typed IR and SourceMap |
| `visual/compiler/validation.rs` | IR graph, expression, control-flow and mapping integrity |
| `visual/compiler/backend/` | Pawn ABI validation and Pawn source emitters |
| `visual/compiler/pipeline.rs` | One production orchestration boundary |
| `commands/visual.rs` | Thin Tauri IPC adapter |

## Invariants

- Parse persisted JSON once, validate the resulting document, then deserialize the typed model from the same value before lowering.
- Keep graph and node identity stable; never use array position as identity.
- Preserve SourceMap Operation IDs through lowering and emission.
- Run Backend preflight before writing generated output.
- Keep generation deterministic for identical input.
- Keep command adapters thin; orchestration belongs in the compiler pipeline.
- Do not route production generation through TypeScript `codegen.ts`.

## Tests

Pipeline tests must cover valid fixtures, malformed JSON, unsupported project versions,
and source-map invariants. Backend emitter tests remain close to the emitter modules.
