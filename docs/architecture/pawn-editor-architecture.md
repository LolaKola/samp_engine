# Pawn Editor Architecture

## Ownership

Pawn Editor is a frontend client of the Rust Pawn Language Engine.
The frontend owns document tabs, dirty state, autosave scheduling, editor interaction
and presentation. It does not own Pawn parsing, semantic analysis or symbol resolution.

## Feature structure

| Layer | Module | Responsibility |
| --- | --- | --- |
| Domain | `domain/contracts.ts` | Document, LSP position/range, diagnostic and language-service DTOs |
| Domain | `domain/text-position.ts` | Pure UTF-16 offset / line-character conversion |
| State | `state/documents.ts` | Open documents, tabs, document versions, dirty state and autosave |
| Application | `application/language-client.ts` | Typed Tauri IPC adapter to Rust Pawn commands |
| UI | `PawnEditorPanel.svelte` | Editing surface, keyboard interaction, presentation and navigation |

## State invariants

- A document is identified by its normalized absolute project path.
- Document versions increase monotonically for each path.
- Saving one document is serialized; concurrent saves cannot overwrite a newer snapshot.
- Autosave is debounced and respects the project's `auto_save` setting.
- A project switch clears open-document tabs and pending autosave timers.
- Failed forced saves block project switching rather than discarding dirty text.

## Language-service boundary

The typed application adapter exposes document analysis, syntax tokens, completion,
hover, Go to Definition, Find References, workspace symbol search, workspace re-indexing
and document-session closing.

These operations are implemented by `src-tauri/src/commands/pawn.rs`
and `src-tauri/src/pawn/*`. The Rust Pawn Engine owns Lexer, Parser, AST, Symbol Table,
Semantic Analysis, Include Index, Workspace Index and Language Services.

## Coordinate contract

The editor uses JavaScript textarea offsets, which are UTF-16 code-unit offsets.
The pure text-position module converts them into zero-based line/character positions.
The same representation is used by Rust source ranges and syntax-token DTOs.

## Compatibility

`src/lib/stores/pawnEditor.ts` remains a compatibility facade for existing imports.
New code should import from `$lib/features/pawn-editor` or its application/domain
subpaths. The facade forwards to the same state instance and does not create another store.

## Pawn generation ownership

Pawn Editor Language Services and Visual Blueprint Codegen are separate concerns.
The Pawn Editor asks Rust for analysis and language features. Production Pawn output
from Visual Graph is still generated exclusively by Rust Visual Compiler.
