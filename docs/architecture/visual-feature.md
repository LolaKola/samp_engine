# Visual Feature Architecture

## Назначение

Visual Feature владеет Frontend-представлением Blueprint Editor и его IPC-контрактами.
Feature не владеет генерацией Pawn-кода: production-компиляция выполняется Rust Visual Compiler.

## Слои и ответственность

| Слой | Каталог | Ответственность |
| --- | --- | --- |
| Domain | `src/lib/features/visual/domain` | Типы VisualProject, Graph, Node, Pin и контракты SourceMap |
| Application | `src/lib/features/visual/application` | Сценарии IPC: вызов Rust Compiler и persistence |
| State | `src/lib/features/visual/state` | Реактивное состояние Feature (миграция выполняется поэтапно) |
| Commands | `src/lib/features/visual/commands` | Намеченная граница команд редактирования графа; не подключать пустые модули |
| Components | `src/lib/features/visual/components` | Намеченная граница UI-компонентов; не подключать пустые модули |

## Правила зависимостей

1. Domain не импортирует Svelte, Tauri, UI-компоненты или Rust IPC.
2. Application может импортировать Domain и Tauri API.
3. UI-компоненты вызывают Application/Commands через публичные контракты.
4. Старые импорты из `$lib/visual/*` сохраняются как compatibility boundary до завершения миграции.
5. Нельзя переносить бизнес-логику редактирования в компоненты.
6. Нельзя одновременно поддерживать два независимых источника состояния VisualProject.

## Production Codegen — только Rust

Путь генерации:

`VisualProject JSON`
→ `generate_pawn_with_source_map_from_json`
→ Rust structural/semantic validation
→ Typed Visual IR lowering
→ IR + SourceMap validation
→ Pawn Backend preflight
→ Pawn Source + SourceMap.

Frontend `rust-compiler.ts` только вызывает Tauri command и проверяет форму IPC-ответа.
`src/lib/visual/codegen.ts` — legacy preview/parity-код и не является production Codegen.

## Правила миграции

- Переносить существующую функцию целиком, сохраняя её публичную сигнатуру.
- Один migration commit должен менять одну архитектурную границу.
- Сначала добавлять новый модуль и compatibility facade, затем переводить импорты.
- Не удалять старый код до поиска всех call sites.
- После каждого переноса запускать Frontend checks и visual integration tests.
- Не заполнять архитектурные каталоги фиктивными или пустыми экспортами.
