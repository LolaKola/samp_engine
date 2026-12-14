# Workspace Architecture

## Ownership

Workspace is the application-level boundary for project navigation and project-scoped
state. It is not a second filesystem or language engine.

| Layer | Module | Responsibility |
| --- | --- | --- |
| Domain | `domain/contracts.ts` | Stable project, manifest, tree, diagnostics and compile DTOs |
| Application | `application/project-client.ts` | Typed Tauri IPC for project lifecycle, files, compilation and native paths |
| State | `state/project-session.ts` | Active project, generated-artifact validation, Include Index and recovery state |
| State | `state/project-tree.ts` | Project Explorer tree and stale-request protection |
| State | `state/recent-projects.ts` | Recent-project history and guarded persistence |
| State | `state/navigation.ts` | Active application module and Pawn editor mode |
| Presentation | `stores/workspace-layout.svelte.ts` | Sidebar, docks, panel sizes, tabs and layout presets |
| Coordinator | `stores/project.ts` | Serialized project transitions, save barriers, autosave and compile orchestration |

## State invariants

- A single Project Session is active at a time.
- Creation, opening and closing still pass through the serialized lifecycle queue.
- The backend remains authoritative for the canonical project root and active-project checks.
- Session-bound state is cleared together when a transition is committed.
- Recovery state is separate from the active session so StartScreen can explain failed restoration.
- Recent-project history is independent from the last-active-project pointer.
- Workspace layout is user preference state and is never written into Project Manifest or VisualProject.
- Project Explorer refreshes are versioned. A slow response from an earlier request cannot replace
  a newer tree or repopulate the UI after the session is closed.

## Application boundary

The Project coordinator and Project Explorer route their Workspace-owned Tauri operations through
`project-client.ts`. It contains typed transport calls, not business rules. The coordinator retains
ordering and consistency checks around transitions, autosave, generated-artifact bundles and compilation.
New Workspace features should reuse this adapter rather than calling these commands directly.

Existing imports from `$lib/stores/project` and `$lib/stores/app` remain supported. Those files
are compatibility/application facades; new Workspace code should import from
`$lib/features/workspace` or a specific feature subpath.

The serialized Project Lifecycle coordinator remains in `src/lib/stores/project.ts` as a
compatibility/application boundary. Project Session identity and validation are backend-owned;
future extraction of the coordinator must preserve its save barriers and existing import surface.

## Rust ownership

Rust remains authoritative for:

- Project root canonicalization, lifecycle locking and filesystem safety.
- Project-tree scanning and path validation.
- Pawn project scanning, include resolution, dependency graph and incremental indexing.
- Pawn Lexer, Parser, AST, Symbol Table, semantic analysis and language services.
- Visual Graph validation, typed IR lowering, Pawn code generation and SourceMap creation.
- Generated Artifact Bundle verification and transactional persistence.
- Actual `pawncc` process execution.

The frontend does not scan project directories to build its own tree, does not reimplement Pawn
semantics, and does not generate production Pawn source.

## Rust Visual Compiler boundary

The production pipeline remains:

1. Frontend snapshots the VisualProject.
2. Rust Visual Compiler lowers it to typed IR and generates Pawn plus SourceMap.
3. Frontend submits the generated result with the graph snapshot.
4. Rust independently regenerates and verifies the bundle before transactional persistence.
5. Rust validates artifact fingerprints and runs `pawncc` with SourceMap-aware diagnostics.

`project-client.ts` transports these requests only. It is not a TypeScript code generator.

## Compatibility and migration

The legacy stores remain stable facades during migration. The Workspace feature now owns
contracts, project-scoped stores, navigation, recent-project history and Tauri project IPC.
The serialized project coordinator remains in place until the dedicated Project Session
Architecture phase, where its lifecycle queue and save barriers can be moved without changing
public call sites.

## Background Operations

Workspace использует общий [Background Job System](./background-jobs.md) для длительных операций. Project lifecycle отменяет задания области `project` до переключения корня; после захвата lifecycle lock выполняется повторная отмена для закрытия гонки с постановкой нового задания. IPC-команды и совместимые синхронные API сохраняются.

## Project Session Ownership

Backend `ProjectSessionManager` является единственным владельцем canonical root, session ID и generation. Любое повторное открытие того же каталога создаёт новый fencing token. `create_new_project_with_session` и `open_existing_project_with_session` возвращают `ProjectInfo` и `ProjectSessionSnapshot` одним IPC-ответом; закрытие также возвращает закрытую generation.

Frontend `project-session` хранит snapshot, а Project Lifecycle coordinator проверяет session ID после асинхронных операций. Результаты старой сессии не могут примениться к повторно открытому тому же root. Background Job snapshots содержат `project_session_id`; Workspace Job Center показывает только задания активной сессии и общие Application jobs.

Project Session generation меняется при open и close. Это fencing mechanism внутри жизненного цикла приложения, а не идентификатор проекта на диске и не замена manifest revision.
