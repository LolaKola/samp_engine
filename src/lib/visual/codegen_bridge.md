# Visual Codegen Architecture

## Source of Truth

Rust Visual Compiler является единственным основным генератором Pawn Source.

Pipeline:

VisualProject JSON
    -> Visual Graph Validator
    -> Visual IR Lowering
    -> Typed IR Validation
    -> Backend Preflight
    -> Pawn Source Generator
    -> PawnGeneratedSource

## Rust Backend

Основной генератор:

`PawnSourceGenerator`

Tauri API:

`generate_pawn_with_source_map_from_json`

Возвращаемый контракт:

- `code` — полный Pawn Source.
- `sourceMap` — привязки Generated Pawn к исходным Visual Nodes.
- `operationId` — идентификатор IR Operation.
- `sourceGraphId` — исходный Graph.
- `sourceNodeId` — исходный Node.

## Frontend

`src/lib/visual/api.ts`

Отвечает за:

- вызов Rust Codegen;
- сериализацию VisualProject;
- runtime validation результата;
- проверку SourceMap contract.

`src/lib/visual/store.ts`

Предоставляет:

- `generatePawnSource()` — полный Generated Source;
- `generatePawnCode()` — Pawn Source string;
- `generatePawnPreviewCode()` — TypeScript preview.

`EditorPanel.svelte`

Использует Rust Codegen для отображения основного Pawn Source.

Генерация выполняется асинхронно с debounce и защитой от устаревших запросов.

## TypeScript Codegen

`src/lib/visual/codegen.ts`

Остаётся для:

- parity tests;
- проверки совместимости Rust / TypeScript;
- временного preview во время миграции;
- регрессионного сравнения поведения.

TypeScript Codegen не является production source of truth.

## Compiler Integration

`compile_script_with_source_map`

Принимает `PawnGeneratedSource`.

SourceMap используется для обратной привязки Pawn Compiler Diagnostics к Visual Nodes.

## Architecture Rules

1. Новые production Codegen Features реализуются в Rust.
2. Frontend не должен самостоятельно генерировать итоговый Pawn Source.
3. Rust Validator остаётся главным источником структурной валидации.
4. TypeScript parity tests должны покрывать поддерживаемое поведение Rust.
5. Generated Source и SourceMap должны оставаться согласованными.
6. Нельзя использовать устаревший SourceMap после изменения Generated Pawn.