# Production Visual Compiler Pipeline

## Ownership boundary

Rust — единственный production-генератор Pawn-кода в Samp Engine. Все графы, которые пользователь собирает в интерфейсе, передаются в Rust Visual Compiler через Tauri IPC. Frontend отвечает за редактор, взаимодействие, сохранённое состояние и отображение результата, но не генерирует production Pawn source и не определяет Pawn ABI.

## End-to-end flow

```text
Svelte Visual Editor
  └─ Tauri command (visual_codegen)
      └─ compiler::pipeline::compile_visual_project_json
          └─ lowering::lower_visual_project_json
              ├─ bounded JSON parse -> serde_json::Value
              ├─ schema/version + structure + semantic validation
              ├─ VisualProject deserialization from the same Value
              ├─ typed Visual IR
              ├─ Expression IR + Control Flow Graph
              └─ SourceMap construction
          └─ compiler::validation
              ├─ graph / block / terminator integrity
              ├─ expression and value references
              └─ SourceMap operation ownership and ranges
          └─ backend::PawnSourceGenerator
              ├─ Pawn ABI and backend preflight
              ├─ deterministic source sections
              ├─ event callbacks and user functions
              └─ Pawn source + generated SourceMap
```

## Input boundary

- Максимальный размер входного VisualProject — 8 MiB.
- JSON разбирается один раз в `serde_json::Value`.
- Версия схемы проверяется отдельно: текущая production-схема — v1.
- Ошибки отсутствующей, некорректной или неподдерживаемой версии содержат конкретную причину.
- Структурные лимиты, уникальность ID, направления и типы пинов, связи, владение локальными переменными, интерфейсы функций, имена Pawn и допустимые execution/data flow проверяются до IR lowering.
- Типизированная `VisualProject` десериализуется из уже проверенного `Value`. Повторный parse исходной строки в compiler pipeline не выполняется.

## Typed IR and source ownership

Lowering переводит сохранённую модель в Rust-owned Visual IR. Expression IR представляет Data values отдельно от Exec flow; Control Flow Graph хранит блоки, терминаторы и цели переходов. Идентификаторы графов и операций сохраняются независимо от порядка элементов в JSON.

Каждый emitted source range связан с исходными Graph/Node/Operation через SourceMap. Backend validation проверяет целостность IR и mapping до генерации. Поэтому compiler diagnostics можно вернуть к конкретному Blueprint-узлу, а SourceMap не зависит от строковых эвристик Frontend.

## Backend contract

`PawnSourceGenerator` — единственная точка production Pawn emission. Backend preflight выполняется перед записью результата; ошибка генерации не должна оставлять частично обновлённый output. Для идентичного входного VisualProject генерация обязана быть детерминированной.

Новый production backend или изменение Pawn ABI добавляется в Rust backend и его тесты. TypeScript-модули могут содержать DTO, IPC client, редакторские helpers и визуализацию, но не второй генератор Pawn.

## CI contract

Rust build script компилирует GLSL shaders в SPIR-V через `glslangValidator`, поэтому CI обязан подготовить Vulkan SDK до запуска Cargo-команд. Workflow закрепляет SDK version и action revision, проверяет наличие shader compiler и затем выполняет frontend, backend и Visual Codegen checks.

## Regression coverage

- supported / unsupported / missing / malformed project version;
- invalid JSON and graph structure;
- typed IR and Expression/Control Flow lowering;
- SourceMap range, identity and diagnostic mapping;
- Pawn ABI and deterministic Rust emission;
- full backend test suite and Visual Validator / Codegen integration suite.
