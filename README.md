<div align="center">
  <h1>🛠️ Samp Engine</h1>
  <p><strong>Desktop IDE для разработки SA-MP / Pawn-проектов</strong></p>
  <p>Pawn IDE · Rust Visual Compiler · GTA SA Asset Browser · Vulkan 3D Editor · SA-MP Server Manager</p>
  <p>
    <a href="https://github.com/LolaKola/samp_engine"><img src="https://img.shields.io/badge/Project-Samp%20Engine-6f42c1?style=for-the-badge" alt="Samp Engine"></a>
    <img src="https://img.shields.io/badge/Version-0.1.1-blue?style=for-the-badge" alt="Version 0.1.1">
    <img src="https://img.shields.io/badge/Status-Alpha-orange?style=for-the-badge" alt="Alpha">
    <img src="https://img.shields.io/badge/Rust-2021-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust 2021">
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=for-the-badge&logo=tauri&logoColor=white" alt="Tauri 2">
    <img src="https://img.shields.io/badge/Svelte-5-FF3E00?style=for-the-badge&logo=svelte&logoColor=white" alt="Svelte 5">
  </p>
  <p>
    <a href="#-возможности">Возможности</a> ·
    <a href="#-архитектура">Архитектура</a> ·
    <a href="#-установка-и-запуск">Установка</a> ·
    <a href="#-roadmap">Roadmap</a>
  </p>
</div>

---

**Samp Engine** — IDE, объединяющая инструменты для Pawn-разработки и SA-MP в одном desktop-приложении. Проект сочетает Rust backend, Svelte-интерфейс, собственные языковые сервисы Pawn, визуальный редактор графов, каталог ресурсов GTA San Andreas и нативный Vulkan viewport.

> 🚧 Проект находится в активной Alpha-разработке. Некоторые инструменты уже работают, другие находятся в стадии расширения. В README отдельно отмечены реализованные возможности и ограничения — без обещаний несуществующего функционала.


<div align="center">
  <img src="https://s6.iimage.su/s/06/u4fe4pox8w3M7D2KDRTlU0rjcBfFzXlyWu6pe9kLQ.png" alt="Samp Engine — Main Interface" width="100%">
  <sub>Главное окно Samp Engine</sub>
</div>

## 🤖 Разработка с помощью ИИ

Данный проект разрабатывается с частичным использованием искусственного интеллекта. ИИ выступает в роли помощника при написании кода, генерации архитектуры компонентов и оптимизации рутинных задач, однако вся ключевая логика, дизайн системы и финальные решения принимаю я. Это позволяет мне ускорить разработку сложного функционала (парсеры ассетов, визуальный скриптинг) без потери качества и контроля над проектом.

## 📊 Roadmap Progress

**15 из 22 основных этапов завершены — 68%.** Процент показывает долю закрытых пунктов текущего Roadmap, а не процент готовности всего продукта.

| Направление | Статус |
|---|---|
| 🧠 Pawn Backend и Language Services | ✅ Реализовано |
| 🧩 Visual IR и Rust Pawn Codegen | ✅ Основные подсистемы реализованы |
| 🔗 SourceMap и `pawncc` Diagnostics | ✅ Интегрировано |
| 🔄 Rust Codegen в Editor | 🧪 Финальная проверка Frontend |
| 📦 Source Ownership / Manifest Migration | ⚙️ Текущий этап |
| 🎨 Blueprint Editor и Debugger | 🗓️ В планах |
| 🏁 Production Quality | 🗓️ В планах |

Подробный список этапов находится в разделе [Roadmap](#-roadmap).

## ✨ Возможности

### 🧠 Pawn IDE и языковые сервисы

- Редактирование `.pwn` и `.inc` с подсветкой синтаксиса.
- Собственные Rust Lexer, Parser, AST и Semantic Engine.
- Таблицы символов, области видимости, типы выражений и семантические диагностики.
- Индексация `#include`, `#tryinclude`, `#define`, native/forward-прототипов и параметров.
- Рекурсивное разрешение include-зависимостей, обнаружение циклов и кэширование индекса.
- Completion, hover, document symbols, переход к определению и поиск ссылок.
- Pawn Workspace с отслеживанием изменений файлов и повторным анализом зависимых документов.

Поддержка языковых конструкций определяется текущей реализацией parser/semantic engine и подключёнными include-файлами. Это не заявление о полной совместимости со всеми расширениями Pawn.

### 🧩 Visual Scripting и Rust Visual Compiler

- Event Graph и отдельные Function Graphs.
- SA-MP Event Callback nodes, Native Calls и User Function Calls.
- Variables, Branch, Sequence, арифметические операции и Vector/Vector2D.
- Exec/Data pins, редактирование значений и соединений.
- Проверка целостности графа, направлений и типов пинов, Pawn identifiers, Function/Event ABI и циклов.
- Lowering `VisualProject` в типизированный Visual IR: expressions, operations, control-flow blocks и terminators.
- Генерация Pawn functions, callbacks и полного Pawn Source на Rust.
- `PawnGeneratedSource` объединяет сгенерированный код и SourceMap.

**Основной production-генератор — Rust Visual Compiler.** Frontend вызывает Tauri-команду `generate_pawn_with_source_map_from_json`. TypeScript `src/lib/visual/codegen.ts` остаётся для parity/regression tests и миграционной совместимости.

<div align="center">
  <img src="https://s6.iimage.su/s/06/uzzLVbOxuljbXHrXCNHEz82481o2rws9AtrI9q0E8.png" alt="Samp Engine — Visual Scripting" width="100%">
  <sub>Visual Scripting Graph</sub>
</div>

**Текущие ограничения:** `Delay` пока отклоняется Rust Backend как неподдерживаемая операция. Для него потребуется отдельная модель асинхронного исполнения, например на основе `SetTimerEx`. Любой узел без Rust lowering должен считаться неподдерживаемым, пока для него не реализован backend.

### 🧪 Pawn Compiler и Diagnostics

- Поиск и настройка `pawncc.exe`.
- Include paths и дополнительные аргументы компилятора.
- Обычная компиляция пользовательского Pawn-файла.
- Отдельный Rust Visual Compiler pipeline.
- Разбор stdout/stderr `pawncc` в структурированные diagnostics.
- SourceMap связывает диапазоны Generated Pawn с исходными Graph/Node.
- Компилятор проверяет, что `.pwn` на диске совпадает с `generated_source.code`, прежде чем использовать переданный SourceMap.
- Диагностики могут содержать Graph/Node identity и вести к проблемному узлу.

### 📁 Project System и Source Ownership

- Создание и открытие Samp Engine project.
- Project Manifest в `.samp_engine/project.json` и совместимая копия `samp_engine.project.json`.
- Project Explorer, дерево файлов и чтение/запись файлов внутри корня проекта.
- Автосохранение Visual Graph и обновление generated Pawn.
- Нормализация путей и проверки на traversal; обход символических ссылок ограничен.

**Файлы имеют разное назначение:**

| Manifest field | Назначение |
|---|---|
| `main_script` | Пользовательский Pawn Source, например `gamemodes/main.pwn` |
| `generated_script` | Pawn Source из Visual Compiler, например `gamemodes/main.rust-generated.pwn` |
| `generated_source_map` | Sidecar SourceMap для generated Pawn |
| `visual_graph` | JSON исходного Visual Project |

Обычная компиляция использует `main_script`. Rust Visual Compile генерирует и компилирует `generated_script`. SourceMap сохраняется отдельно для связи generated-файла с Visual Graph; компиляция использует свежий результат Rust Codegen и проверяет соответствие кода на диске.

Старые Manifest без новых generated-полей мигрируют при открытии проекта. Пользовательский `main_script` не должен перезаписываться Visual Codegen.

### 🖥️ SA-MP Server Manager

- Запуск и остановка `samp-server` как дочернего процесса.
- Статус процесса и PID.
- CPU и memory metrics через `sysinfo`.
- Перехват stdout/stderr и просмотр серверного лога с ограничением читаемого объёма.
- Редактирование `server.cfg` через форму и raw-режим.

<div align="center">
  <img src="https://s6.iimage.su/s/06/u7asNUGxKkBygJKQtUAOroJ0c0lKnoXZpnTeZwebO.png" alt="Samp Engine — Server Manager" width="100%">
  <sub>Server Manager и конфигурация сервера</sub>
</div>

### GTA SA Asset Browser и форматы RenderWare

Asset Browser индексирует ресурсы из loose-файлов и IMG-архивов. Текущие категории:

| Категория | Форматы |
|---|---|
| 3D-модели | `.dff` |
| Texture Dictionary | `.txd` |
| Collision | `.col` |
| Размещение объектов | `.ipl` |
| Object definitions | `.ide` |
| Изображения | `.bmp`, `.png`, `.jpg`, `.jpeg` |
| Pawn source | `.pwn`, `.inc` |
| Аудио | `.wav`, `.mp3`, `.ogg`, `.flac`, `.aac`, `.m4a`, `.wma`, `.aif`, `.aiff`, `.voc`, `.mp2` |

Каталог хранит источник каждого ресурса: относительный путь к файлу или запись IMG-архива. IDE-данные используются для сопоставления model ID, TXD name и категории там, где такие сведения доступны. В UI есть поиск, фильтры, постраничный список и inspector.

Парсеры Rust обеспечивают:

- IMG: чтение каталога архива и извлечение entries с проверкой границ.
- IDE: чтение объектных определений и metadata.
- DFF: извлечение геометрии, UV, нормалей, треугольников, материалов и ссылок на текстуры.
- TXD: чтение RenderWare texture dictionary, включая DXT1/3/5 и поддерживаемые несжатые форматы.

Для сканирования установлены лимиты глубины, количества просмотренных записей, архивов, ресурсов и предупреждений. Это защищает каталог от неограниченного обхода больших или некорректных деревьев.

### 🗺️ Native Vulkan Map Editor

- Нативный Win32 child viewport с Vulkan renderer на `ash`.
- Swapchain, depth buffer, render pass, graphics pipelines и синхронизация кадров.
- Процедурная сетка и orbit camera.
- Загрузка DFF-моделей, GPU vertex/index buffers и текстур.
- Список объектов сцены и редактирование position/rotation/scale.
- Изолированная Preview Scene для Asset Browser, не смешиваемая со сценой редактора.
- Undo/redo истории объектов сцены во Frontend store.

**Управление камерой:** средняя кнопка мыши — orbit; `Shift` + средняя кнопка — pan; колесо мыши — zoom.

Native viewport использует Win32 API, поэтому текущая реализация 3D Map Editor ориентирована на Windows.

<div align="center">
  <img src="https://s6.iimage.su/s/06/u4xgtI8xDn9FY3CcAGJzB8mlTHpRPae0ZRMbOAqmK.png" alt="Samp Engine — 3D Map Editor" width="100%">
  <sub>Map Editor и 3D viewport</sub>
</div>

### 🧰 Дополнительные визуальные инструменты

- **Dialog Builder** — настройка параметров `ShowPlayerDialog`, preview и экспорт Pawn snippet.
- **TextDraw / HUD Builder** — текст, координаты, размеры, цвета и box-параметры с preview и генерацией Pawn-кода.
- **Accessories Builder** — настройка `SetPlayerAttachedObject`: model ID, bone, offset, rotation и scale. Полноценный нативный preview персонажа и аксессуаров ещё WIP.

Эти инструменты являются специализированными builders/snippet generators, а не полноценным игровым GUI/runtime designer.

## 🧱 Технологии

| Технология | Роль |
|---|---|
| Rust 2021 | Backend, Pawn tooling, Visual Compiler, parsers и filesystem |
| Tauri 2 | Desktop runtime и IPC |
| SvelteKit / Svelte 5 | Интерфейс и реактивные панели |
| TypeScript | Frontend contracts, stores и UI integration |
| Vulkan / `ash` 0.38 | Нативный 3D renderer |
| `cgmath` | Camera и scene math |
| `windows` crate | Win32 window/input integration |
| `serde` / `serde_json` | Project, IR и Tauri contracts |
| `glslangValidator` | GLSL → SPIR-V |

## 🏗️ Архитектура

```text
src/
├── lib/
│   ├── components/
│   │   ├── panels/              # Editor, Compiler, Map, Assets, Server, CFG, HUD
│   │   └── asset-browser/       # Asset catalog UI, filters, list, inspector
│   ├── stores/                  # Project, Pawn Editor, scene и application state
│   ├── visual/                  # Visual Graph contracts, API, store, nodes и editor
│   └── routes/                  # Start screen и workspace
│
└── tests/                       # Fixtures и Visual Codegen integration tests

src-tauri/
├── capabilities/                # Tauri v2 permissions
├── resources/                   # Bundled Pawno / SA-MP resources, если доступны
├── shaders/                     # GLSL shaders
└── src/
    ├── app/                      # AppState и active workspace
    ├── asset_browser/            # Scanner, catalog и cache layers
    ├── commands/                 # Tauri IPC handlers
    ├── diagnostics/              # Diagnostic model и source locations
    ├── pawn/                     # Lexer, Parser, AST, semantic и Workspace
    ├── visual/compiler/          # Validator, IR, lowering, Pawn backend, SourceMap
    ├── vulkan/                   # Renderer, swapchain, scene, mesh, texture, camera
    ├── project.rs                # Project Manifest и project lifecycle
    ├── filesystem.rs             # Защищённое разрешение project paths
    ├── server_proc.rs             # SA-MP server process management
    ├── gta_assets.rs              # IMG/IDE discovery
    ├── dff_parser.rs              # RenderWare DFF parser
    ├── txd_parser.rs              # RenderWare TXD parser
    └── inc_parser.rs              # Pawn include index
```
---

```mermaid
flowchart TD
    A[Visual Graph / VisualProject] --> B[Tauri Command]
    B --> C[Rust Graph Validator]
    C --> D[Visual IR Lowering]
    D --> E[Typed IR Validation]
    E --> F[Pawn Source Generator]
    F --> G[Generated Pawn Source]
    F --> H[SourceMap]
    G --> I[pawncc]
    H --> I
    I --> J[Compiler Diagnostics]
    H --> K[Visual Node Diagnostics]
    J --> K
```

## Формат проекта

Созданный Samp Engine project имеет примерно такую структуру:

```text
MyGamemode/
├── .samp_engine/
│   └── project.json             # Основной project manifest
├── samp_engine.project.json     # Совместимая копия manifest в корне
├── gamemodes/
│   ├── main.pwn                 # Основной Pawn script
│   ├── main.graph.json          # VisualProject JSON
│   └── main.rust-generated.pwn  # Отдельный output Rust Visual compile pipeline
├── pawno/
│   ├── pawncc.exe               # Если включён bundled Pawno
│   └── include/
├── plugins/
├── filterscripts/
├── includes/
├── scriptfiles/
├── logs/
└── server.cfg
```

`main_script` предназначен для пользовательского Pawn Source, а `generated_script` — для результата Visual Codegen. Сохранение Visual Graph записывает JSON графа и код в `generated_script`, не перезаписывая `main_script`. Кнопка обычной компиляции собирает `main_script`; Rust + SourceMap pipeline собирает `generated_script`. Для старых manifest без `generated_script` Backend выводит отдельный путь из `main_script` при открытии проекта. Состав ресурсов проекта зависит от доступных bundled resources и содержимого конкретного проекта.

## 📦 Формат Samp Engine Project

Типовая структура проекта:

```text
MyGamemode/
├── .samp_engine/
│   └── project.json
├── samp_engine.project.json
├── gamemodes/
│   ├── main.pwn
│   ├── main.graph.json
│   ├── main.rust-generated.pwn
│   └── main.rust-generated.source-map.json
├── pawno/
│   ├── pawncc.exe                # Если включён bundled Pawno
│   └── include/
├── plugins/
├── filterscripts/
├── includes/
├── scriptfiles/
├── logs/
└── server.cfg
```

Набор bundled resources зависит от содержимого `src-tauri/resources` и конкретной сборки. Generated Pawn и SourceMap являются отдельными артефактами Visual Compiler; `main.pwn` остаётся пользовательским файлом.

## 🚀 Установка и запуск

### Требования

- Windows 10/11 для полного набора возможностей, особенно нативного Win32/Vulkan viewport.
- Node.js и npm — версии, совместимые с зависимостями проекта.
- Rust stable toolchain.
- Visual C++ Build Tools и системные зависимости Tauri для Windows: [Tauri prerequisites](https://tauri.app/start/prerequisites/).
- Vulkan SDK с `glslangValidator` и GPU-драйвер с поддержкой Vulkan 1.2 для сборки/запуска renderer.

Build script ищет `glslangValidator` в `$VULKAN_SDK/Bin` на Windows или в `PATH`, затем компилирует shader-файлы в SPIR-V. Для нестандартного расположения SDK задай `VULKAN_SDK`.

### Получение исходников

```bash
git clone https://github.com/LolaKola/samp_engine.git
cd samp_engine
npm install
```

### Режим разработки

```bash
npm run tauri:dev
```

### Production build

```bash
npm run tauri:build
```

## 🧪 Проверки и тесты

Запускаются из корня репозитория:

```bash
# Frontend: SvelteKit sync + TypeScript/Svelte diagnostics
npm run check:frontend

# Rust: fmt + library tests + cargo check
npm run check:backend

# Полные Frontend и Backend checks
npm run check

# Rust Visual Validator + TypeScript Codegen parity tests
npm run test:visual

# Frontend production bundle
npm run build
```

Эквивалентные Rust-команды:

```bash
cargo fmt --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo check --manifest-path src-tauri/Cargo.toml
```

## Текущие ограничения и статус

- Приложение находится в Alpha и продолжает активно меняться.
- Для основного Visual Codegen используется Rust. TypeScript Codegen остаётся в проекте для parity/regression tests.
- `Delay` и любые узлы без Rust lowering должны отклоняться Backend; асинхронное выполнение через таймеры пока не реализовано.
- Asset Browser уже индексирует поддерживаемые loose/IMG-ресурсы, но отдельные модули `catalog.rs`, `img_index.rs` и `thumbnail_cache.rs` пока являются заготовками; не следует считать отдельный thumbnail cache реализованным.
- Accessories Builder формирует `SetPlayerAttachedObject` code snippet, но полноценный предпросмотр модели персонажа и аксессуара пока WIP.
- Dialog и TextDraw инструменты — специализированные builders/snippet generators; это не полный runtime GUI designer.
- Полная skeletal animation/skinning pipeline и ray tracing не входят в реализованный набор возможностей текущей версии.
- Для Vulkan viewport требуется Windows/Win32 и Vulkan 1.2-capable graphics stack.
- В package metadata указана лицензия MIT, однако файл `LICENSE` в текущем дереве репозитория отсутствует. Перед публичным распространением следует добавить фактический license file.

## 🗺️ Roadmap

### Базовые системы и Visual Compiler
#### ✅ Завершено — 15 этапов

1. ✅ Architecture Audit
2. ✅ Pawn Backend / Language Services
3. ✅ Workspace / IntelliSense / File Watcher
4. ✅ Pawn Editor / Diagnostics UI
5. ✅ Visual Graph Validator
6. ✅ Typed Visual Graph IR
7. ✅ Expression / Control Flow IR
8. ✅ Graph Integrity / Project Validation
9. ✅ Pawn Type System
10. ✅ Full Pawn Source Generator
11. ✅ SourceMap / pawncc Integration
12. ✅ Frontend Visual Diagnostics
13. ✅ Function / Event ABI Parity
14. ✅ Native / User Function Calls
15. ✅ Expression / Control Flow Parity

### ⚙️ Активные этапы

16. 🧪 **Rust Codegen as Primary** — основной Rust pipeline подключён; завершается проверка Frontend-интеграции.
17. ⚙️ **Source Ownership / Manifest Migration** — закрепить владение generated Pawn/SourceMap, связь Graph snapshot → Generated Source → SourceMap и проверку актуальности артефактов.

### 🗓️ Запланировано

18. 🎨 **Blueprint Editor** — UX больших графов, навигация, редактирование связей и диагностики.
19. 🐞 **Pawn Debugger** — debug pipeline, breakpoints и сопоставление исполнения с Pawn/Visual Source.
20. 🗂️ **Asset Browser cache / thumbnails** — закончить catalog/index/cache layers, persistent thumbnails и работу с крупными IMG.
21. 🧍 **Character Accessories / Animation** — нативный preview персонажа, skeleton mapping, attached objects, skeletal animation и skinning.
22. 🏁 **Production Quality** — UX polish, error/crash handling, интеграционные сценарии, документация и release packaging.

Процент увеличивается после завершения и проверки целого этапа, а не после добавления отдельных файлов или прототипов.

## 🤝 Вклад в проект

1. Создай fork репозитория.
2. Создай отдельную feature-ветку.
3. Внеси изменения и добавь тесты для нового поведения.
4. Выполни `npm run check` и `npm run test:visual`.
5. Открой Pull Request с описанием изменений и результатами проверок.

## 📄 Лицензия

В `package.json` указано `MIT`. На текущем дереве репозитория отдельный файл `LICENSE` отсутствует; перед публичным распространением лицензионный файл необходимо добавить и проверить.

---

**Статус:** Alpha · **Версия приложения:** 0.1.1 · **Основной Visual Codegen:** Rust Visual Compiler.


<div align="center">
  <strong>🛠️ Samp Engine</strong><br>
  <sub>Built with Rust · Tauri · Svelte · Vulkan</sub>
</div>