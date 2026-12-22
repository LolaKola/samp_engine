# Архитектура Samp Engine

```text
Svelte 5 UI
   | Tauri IPC
   v
Rust / Tauri backend
   |- Pawn Language Engine
   |- Pawn Compiler integration
   |- Visual Compiler / Typed IR
   |- Project & Job Systems
   |- GTA asset parsers
   `- Vulkan renderer (ash)
```

## Frontend

Svelte 5 использует Runes. UI не должен дублировать авторитетную бизнес-логику Rust backend.

## Rust backend

Backend отвечает за валидацию, безопасный доступ к проектным файлам, компиляцию, индексацию и управление нативными ресурсами. Долгие операции должны учитывать отмену и актуальность Project Session.

## Visual Compiler

Production pipeline валидирует Visual Project, строит типизированное представление, генерирует Pawn source и SourceMap, связывающий generated code с графами и узлами.

## Vulkan

Renderer владеет Vulkan handles и соблюдает lifecycle ресурсов и синхронизацию GPU. CPU-side asset parsing отделён от GPU upload.

## Pawn Debugger

Debugger Core хранит сессии, breakpoints, watches, snapshots и runtime events. Runtime adapter — отдельный слой. Сохранение breakpoint не доказывает реальную остановку Pawn VM. SA-MP server debugging требует runtime bridge; server.log не заменяет такой протокол.
