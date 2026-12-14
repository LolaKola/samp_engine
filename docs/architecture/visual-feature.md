# Visual Feature Architecture

## Назначение

Visual Feature владеет Frontend-представлением Blueprint Editor, его состоянием,
командами редактирования и IPC-адаптерами. Production Pawn Codegen не принадлежит
Frontend: единственным production-генератором остаётся Rust Visual Compiler.

## Слои и ответственность

| Слой | Каталог | Ответственность |
| --- | --- | --- |
| Domain | `src/lib/features/visual/domain` | Типы VisualProject, Graph, Node, Pin и контракты SourceMap |
| State | `src/lib/features/visual/state` | Project state, Undo/Redo, Canvas selection/camera и compiler diagnostics |
| Commands | `src/lib/features/visual/commands` | Команды узлов, связей, переменных, функций, selection и Graph context |
| Application | `src/lib/features/visual/application` | Project Session, Rust Codegen IPC и persistence |
| Components | `src/lib/visual` | Текущие UI-компоненты Blueprint Editor; миграция UI выполняется отдельно |

## Правила зависимостей

1. Domain не импортирует Svelte, Tauri, UI-компоненты или Rust IPC.
2. State не зависит от UI-компонентов и не хранит данные камеры/selection в VisualProject.
3. Commands изменяют единый Project State и используют Graph Integrity helpers.
4. Application оркестрирует Project Session и взаимодействие с Rust Backend.
5. UI-компоненты вызывают команды через совместимый публичный API.
6. Старые импорты из `$lib/visual/*` сохраняются как compatibility boundary.
7. Нельзя создавать второй независимый источник VisualProject.

## Project State

- `state/project.ts` владеет единственным writable VisualProject и Undo/Redo history.
- История ограничена 100 snapshots.
- Транзакция объединяет составную операцию в один шаг Undo.
- Compiler diagnostics сбрасываются при изменении версии Project.
- `state/editor.ts` хранит открытый граф, selection, camera, linking и focus requests.
- `state/diagnostics.ts` хранит runtime diagnostics, не сериализуемые в VisualProject.
- Clipboard имеет собственное состояние в `commands/clipboard.ts`.

## Command boundaries

| Модуль | Ответственность |
| --- | --- |
| `graph-context.ts` | Получение и атомарное обновление активного графа |
| `graph-integrity.ts` | Удаление недействительных связей и синхронизация Function/Variable pins |
| `selection.ts` | Selection, focus и навигация по SourceMap diagnostics |
| `nodes.ts` | Создание, перемещение, удаление и настройка узлов |
| `clipboard.ts` | Copy/Paste/Duplicate с remapping Node/Pin/Connection IDs |
| `connections.ts` | Создание, вставка, удаление и переподключение Wire |
| `variables.ts` | Global/Local Variables и синхронизация Get/Set nodes |
| `functions.ts` | Function Graph lifecycle, signature sync и duplication |
| `native-call.ts` | Построение Blueprint Node из Pawn include metadata |
| `pin-commands.ts` | Изменение default values узлов |

Команды сохраняют прежние публичные сигнатуры. `src/lib/visual/store.ts` теперь является
совместимым фасадом и не содержит реализации команд.

## Production Codegen — только Rust

`VisualProject JSON`
→ `generate_pawn_with_source_map_from_json`
→ Rust structural/semantic validation
→ Typed Visual IR lowering
→ IR + SourceMap validation
→ Pawn Backend preflight
→ Pawn Source + SourceMap.

Frontend `application/rust-compiler.ts` передаёт проект в Rust и валидирует форму IPC-ответа.
`application/pawn-generation.ts` — единственная Frontend-точка вызова production Codegen.
`src/lib/visual/codegen.ts` используется только legacy preview/parity и не вызывается
production-командами генерации.

## Persistence и миграция

- Открытие и сохранение внешнего Graph остаются на Rust Backend.
- `application/project-session.ts` владеет загрузкой, созданием и сбросом текущего проекта.
- Старые VisualProject с отсутствующим `pure` нормализуются в Impure Function.
- Compatibility facade удаляется только после миграции всех внешних импортов.
- Не удалять старые импорты и UI-компоненты в рамках переноса State/Commands.

## Invariants

- Один Project State для всех Command modules.
- Любая мутация проходит через writable Project и историю.
- Составные изменения используют begin/end history transaction.
- Удаление Node/Pin очищает все связанные Connections.
- При изменении Function/Variable signature синхронизируются связанные узлы.
- Сохраняются стабильные Node/Pin/Connection IDs там, где это требуется текущими операциями.
- Pawn source и SourceMap production-build создаёт только Rust.

## Graph layer

Canvas geometry, wire routing, DOM pin lookup, diagnostics indexing and Node presentation
are separated into `src/lib/features/visual/graph`. Svelte components orchestrate pointer
events and rendering while consuming the pure helpers through this feature boundary.
