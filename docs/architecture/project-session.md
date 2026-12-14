# Project Session Architecture

## Цель

Project Session — единственный runtime-контекст открытого проекта. Он связывает canonical root, generation, session ID, Pawn Workspace, Project Lifecycle и результаты фоновых операций.

Каталог проекта и его сессия — разные сущности:
- root идентифицирует файловый каталог;
- session ID идентифицирует конкретное открытие этого каталога;
- generation меняется при каждом open/close и защищает от ABA-сценария, когда тот же root закрывают и открывают снова.

## Backend ownership

`ProjectSessionManager` находится в Rust AppState и владеет:
- canonical project root;
- phase: `active` или `closed`;
- generation;
- session ID;
- временем открытия.

Внешний код не изменяет эти поля напрямую. Команды получают snapshot и проверяют session token через `require_project_session`.

`AppState::active_project_root`, `require_active_project_root`, `set_active_project_root` и `clear_active_project_root` теперь используют ProjectSessionManager. Второго источника истины `project_root: Mutex<Option<PathBuf>>` больше нет.

## Session fencing

Каждый успешный open:
1. проверяет и канонизирует root;
2. увеличивает generation;
3. создаёт новый session ID;
4. записывает phase `active` и canonical root.

Закрытие:
1. проходит через общий Project Lifecycle lock;
2. отменяет задания области project;
3. останавливает Pawn Workspace watcher;
4. очищает активный root;
5. инвалидирует текущий session ID и увеличивает generation.

Повторное открытие того же каталога создаёт другую session ID. Поэтому сравнение одного только root недостаточно.

## Atomic IPC contracts

Session-aware команды возвращают пару:
- `ProjectInfo`;
- `ProjectSessionSnapshot`.

Используются `create_new_project_with_session` и `open_existing_project_with_session`. Старые `create_new_project` / `open_existing_project` сохранены как compatibility API и возвращают прежний `ProjectInfo`.

`close_active_project` возвращает закрытый snapshot. `get_project_session` остаётся доступен для восстановления и диагностики текущего backend состояния.

Project-owned команды чтения и записи принимают необязательный `session_id` fencing token: Manifest save, Generated Artifact Bundle save/validation, file read/write, Project Tree и Pawn Include Index. Новые Frontend вызовы всегда передают session ID. Опциональность аргумента сохраняет совместимость с прежними Tauri clients, а при наличии токена Rust отвергает устаревшие запросы до доступа к файлам.

## Frontend coordination

`src/lib/features/workspace/state/project-session.ts` владеет reactive session snapshot. Project Lifecycle coordinator:
- получает session snapshot атомарно с open/create;
- проверяет root и phase при активации;
- передаёт session ID в `afterOpen`;
- проверяет token после async refresh/read/compiler detection/artifact validation;
- устанавливает закрытый snapshot только после успешного backend close.

`isActiveProject` проверяет не только root, но также phase и актуальный session ID. Поздний результат предыдущего открытия не применяется к новому открытию того же проекта.

## Background Job ownership

Каждый Background Job содержит `project_session_id` либо `null` для Application jobs. Pawn Compile, Pawn Workspace Index и Asset Browser scans с проектным root привязываются к той session, при которой были поставлены в очередь.

Project transitions отменяют project jobs до lock и повторяют отмену после получения lock. Создание новых project-scoped jobs сериализуется с Project Lifecycle lock и валидирует активный root/session.

Frontend Job Center показывает project-scoped задания только для активной session. Application jobs остаются видимыми независимо от открытого проекта.

## Invariants

1. В каждый момент существует не более одной активной Project Session.
2. Активный root всегда canonical и указывает на существующую директорию.
3. Session ID меняется при каждом новом открытии, включая reopen того же root.
4. Generation никогда не уменьшается в пределах процесса.
5. Закрытая сессия не имеет root и session ID.
6. Async-результат может менять project-owned UI только при совпадении session ID.
7. Project jobs имеют session ownership metadata.
8. Rust остаётся владельцем Project Session, Workspace index и Pawn Compiler/Codegen.

## Следующий этап

Project Session является основой для project-scoped background jobs. Vulkan renderer теперь документируется отдельно в [Vulkan Render Architecture](./vulkan-render-architecture.md), где описаны render-thread ownership и bounded command queue.
