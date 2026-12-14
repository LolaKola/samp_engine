# Background Job System

## Назначение

Background Job System — единая инфраструктура длительных операций Samp Engine. Rust владеет очередью, исполнением, отменой, прогрессом, результатом и историей. Svelte получает типизированные snapshots через Tauri IPC и событие `background-job-updated`.

Production Pawn generation остаётся в Rust Visual Compiler. Job System не содержит второго генератора и не переносит Lexer, Parser, Semantic Analysis или Pawn Codegen в TypeScript.

## Архитектура

```text
Svelte Feature
  ├─ backgroundJobClient (typed Tauri IPC)
  ├─ backgroundJobs ($state + event subscription)
  └─ BackgroundJobStatus
          │
          │ start / get / cancel / list
          ▼
Rust Tauri Commands
  ├─ commands::jobs
  ├─ commands::assets
  ├─ commands::pawn
  └─ commands::compiler
          │
          ▼
AppState.jobs: JobManager
  ├─ bounded active jobs (8)
  ├─ retained completed jobs (64)
  ├─ status and progress snapshots
  ├─ cancellation tokens
  └─ background-job-updated events
          │
          ▼
Tauri blocking worker
  ├─ Asset Catalog scan
  ├─ Pawn Workspace index
  └─ pawncc process with kill-on-cancel
```

## Contracts

Каждое задание получает:
- стабильный идентификатор;
- kind и scope;
- status: queued, running, cancelling, succeeded, failed или cancelled;
- progress: phase, message, current, total, percent;
- serializable result или error;
- can_cancel и timestamps.

Scopes:
- `application` — операции приложения без привязки к проекту;
- `project` — индексация и компиляция активного проекта;
- `renderer` — зарезервированная область Vulkan Renderer.

Количество активных задач ограничено восемью. В истории хранится максимум 64 завершённых задачи. Ограничения предотвращают неограниченное накопление worker-ов и результатов.

Событие `background-job-updated` и `list_background_jobs` передают только metadata/progress. Большой результат извлекается отдельной командой `get_background_job` по ID и после успешного получения освобождается через `acknowledge_background_job_result`. Это не позволяет многократно сериализовать крупный Asset Catalog в каждом progress event и удерживать payload в реактивной истории Frontend.

## Cancellation and ownership

Отмена — запрос, а не мгновенная смена статуса. Задача получает статус `cancelling` и считается `cancelled` только после того, как worker вышел из своей операции.

Pawn project scanner проверяет cancellation между директориями и файлами. Pawn indexer дополнительно проверяет token во время подготовки и повторной индексации. Компилятор запускается отдельным дочерним процессом: stdout/stderr читаются параллельными потоками, worker периодически проверяет cancellation и при запросе завершает `pawncc` через kill/wait.

Перед create/open/close проекта старые задания области `project` отменяются до захвата Project Lifecycle Lock. После захвата lock отмена повторяется, чтобы закрыть гонку с одновременной постановкой задачи в очередь.

Перед завершением приложения Rust запрещает постановку новых job, запрашивает отмену всех scope и ожидает завершения worker-ов до 10 секунд. При timeout shutdown отклоняется, чтобы renderer/project resources не уничтожались, пока они используются заданием.

## Vulkan rule

Vulkan handles не передаются generic blocking worker-ам. Renderer остаётся владельцем device, queues, command buffers и synchronization. `renderer` scope и `vulkan_operation` kind зарезервированы под orchestration, которое должно отправлять команды в существующий renderer thread/actor и ожидать подтверждение от него. Непосредственное использование ash/Vulkan из произвольного worker потока запрещено архитектурой.

## Current integrations

- Asset Browser: `start_asset_catalog_scan`, результат возвращается через Job snapshot.
- Pawn Workspace: `start_pawn_workspace_index`, scanner/indexer поддерживают кооперативную отмену.
- Pawn Compiler: `start_compile_script` и `start_compile_script_with_source_map`, обе операции используют один Rust compile pipeline.
- Compatibility: исходные `scan_asset_catalog`, `index_pawn_workspace`, `compile_script` и `compile_script_with_source_map` сохранены.
- Frontend: Asset Browser, Pawn Editor и Project compile adapters ожидают типизированное завершение Job, а Workspace status bar отображает прогресс и отмену.

## Next steps

1. Добавить granular progress callbacks в GTA Asset Scanner и DFF/TXD/IMG indexing.
2. Подключить Vulkan job completion к renderer actor acknowledgements без передачи GPU handles worker-ам.
3. Добавить persistence только для безопасных метаданных задач, если появится требование восстановления после перезапуска.
4. Вынести Project Session ownership и shutdown drain policy в следующий архитектурный этап.
