# Architecture Map

This directory documents the ownership boundaries of Samp Engine.

| Area | Document | Main owner |
| --- | --- | --- |
| Rust Visual Compiler | [rust-visual-compiler.md](./rust-visual-compiler.md) | Rust typed IR, Pawn generation and SourceMap |
| Visual feature | [visual-feature.md](./visual-feature.md) | Visual Graph domain and application APIs |
| Visual state and commands | [visual-state-and-commands.md](./visual-state-and-commands.md) | Frontend state facade and graph commands |
| NodeGraph | [nodegraph-architecture.md](./nodegraph-architecture.md) | Canvas composition, geometry and wire rendering |
| Pawn Editor | [pawn-editor-architecture.md](./pawn-editor-architecture.md) | Editor documents and Rust language-service client |
| Workspace | [workspace-architecture.md](./workspace-architecture.md) | Project session, project tree, navigation and project IPC |

## Cross-cutting rules

- Rust owns project filesystem authority, Pawn language semantics, Visual Graph validation,
  production Pawn generation, SourceMap creation and compiler process execution.
- Svelte owns presentation, user interaction and UI state; it must not duplicate backend
  domain logic.
- Feature modules define domain contracts, application boundaries and state ownership.
- Legacy `src/lib/stores/*` exports remain available while features are migrated incrementally.
- The Rust Visual Compiler is the only production Pawn Codegen. Frontend preview or editor helpers
  must never replace it.

### Background Job System

- [Фоновые задания](./background-jobs.md) — единый Rust JobManager, progress events, cancellation, bounded retention и frontend Job Center.

### Project Session Architecture

- [Сессии проектов](./project-session.md) — backend-owned Project Session, fencing tokens, generation и согласование async-результатов с lifecycle проекта.

### Rust Visual Compiler Pipeline

- [Production pipeline](./visual-compiler-pipeline.md) — однократный JSON parse, семантическая проверка, typed Visual IR, SourceMap, Pawn Backend и CI-контракт.

### Vulkan Render Architecture

- [Vulkan Renderer](./vulkan-render-architecture.md) — render-thread ownership, bounded GPU command queue, lifecycle, shutdown и resource safety.
