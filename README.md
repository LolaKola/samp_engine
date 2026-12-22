<div align="center">
  <h1>🛠️ Samp Engine</h1>
  <p><strong>Desktop IDE and visual development environment for SA-MP / Pawn</strong></p>
  <p>Pawn IDE · Blueprint Visual Scripting · Rust Compiler · GTA San Andreas Asset Browser · Vulkan Map Editor · SA-MP Server Manager</p>
  <p>
    <a href="https://github.com/LolaKola/samp_engine/actions/workflows/ci.yml"><img src="https://github.com/LolaKola/samp_engine/actions/workflows/ci.yml/badge.svg?branch=main" alt="Samp Engine CI"></a>
    <img src="https://img.shields.io/badge/version-0.1.4-blue?style=flat-square" alt="Version 0.1.4">
    <img src="https://img.shields.io/badge/status-alpha-orange?style=flat-square" alt="Alpha">
    <img src="https://img.shields.io/badge/Rust-2021-orange?style=flat-square&logo=rust&logoColor=white" alt="Rust 2021">
    <img src="https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri 2">
    <img src="https://img.shields.io/badge/Svelte-5-FF3E00?style=flat-square&logo=svelte&logoColor=white" alt="Svelte 5">
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green?style=flat-square" alt="MIT License"></a>
  </p>
  <p>
    <a href="wiki/Home.md">📚 Samp Engine Wiki</a> ·
    <a href="CONTRIBUTING.md">Contributing</a> ·
    <a href="SECURITY.md">Security</a>
  </p>
  <p>
    <a href="#-возможности">Возможности</a> ·
    <a href="#-map-editor-и-vulkan-renderer">Map Editor</a> ·
    <a href="#-архитектура">Архитектура</a> ·
    <a href="#-установка-и-запуск">Установка</a> ·
    <a href="#-статус-и-roadmap">Roadmap</a>
  </p>
</div>

---

**Samp Engine** — desktop-среда для разработки SA-MP / Pawn-проектов. Цель проекта — объединить редактирование Pawn, визуальное программирование, компиляцию, работу с ресурсами GTA San Andreas, 3D-редактирование сцены и управление локальным SA-MP сервером в одном приложении.

Проект построен на **Rust + Tauri 2 + Svelte 5**. Языковые сервисы и production Visual Compiler реализованы на Rust. 3D viewport использует нативный Vulkan renderer на `ash`.

> 🚧 **Текущий статус: Alpha.** Версия исходников — `0.1.4`. Функциональность развивается; некоторые подсистемы уже имеют полноценные рабочие сценарии, а часть 3D asset pipeline и инструментов остаётся в активной разработке. Наличие интерфейса или парсера не означает завершённость всей связанной runtime-функции.


<div align="center">
  <img src="screenshots/samp_engine_home.png" alt="Samp Engine — Home Workspace" width="100%">
  <sub>Home Workspace — отдельный экран рабочего пространства</sub>
</div>

## 📸 Скриншоты

Скриншоты интерфейса приложения:

<table>
  <tr>
    <td width="50%" align="center">
      <img src="screenshots/samp_engine_startscreen.png" alt="Start Screen" width="100%">
      <strong>Start Screen</strong>
    </td>
    <td width="50%" align="center">
      <img src="screenshots/samp_engine_home.png" alt="Home Workspace" width="100%">
      <strong>Home Workspace</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="screenshots/samp_engine_graph.png" alt="Blueprint Graph Editor" width="100%">
      <strong>Blueprint / Visual Graph</strong>
    </td>
    <td align="center">
      <img src="screenshots/samp_engine_compiler.png" alt="Pawn Compiler" width="100%">
      <strong>Pawn Compiler</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="screenshots/samp_engine_includes.png" alt="Pawn Includes" width="100%">
      <strong>Pawn Includes</strong>
    </td>
    <td align="center">
      <img src="screenshots/samp_engine_server.png" alt="SA-MP Server Manager" width="100%">
      <strong>SA-MP Server Manager</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="screenshots/samp_engine_cfg.png" alt="Server Configuration" width="100%">
      <strong>Server Configuration</strong>
    </td>
    <td align="center">
      <img src="screenshots/samp_engine_mapeditor.png" alt="Vulkan Map Editor" width="100%">
      <strong>Vulkan Map Editor</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="screenshots/samp_engine_dialogs.png" alt="Dialog Builder" width="100%">
      <strong>Dialog Builder</strong>
    </td>
    <td align="center">
      <img src="screenshots/samp_engine_ui_hud.png" alt="TextDraw and HUD Builder" width="100%">
      <strong>TextDraw / HUD Builder</strong>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="screenshots/samp_engine_themes.png" alt="Application Themes" width="100%">
      <strong>Themes</strong>
    </td>
    <td align="center">
      <img src="screenshots/samp_engine_resources.png" alt="GTA SA Asset Browser" width="100%">
      <strong>GTA SA Asset Browser</strong>
    </td>
  </tr>
</table>

## 🤖 Разработка с помощью ИИ

Данный проект разрабатывается с частичным использованием искусственного интеллекта. ИИ выступает в роли помощника при написании кода, генерации архитектуры компонентов и оптимизации рутинных задач, однако вся ключевая логика, дизайн системы и финальные решения принимаю я. Это позволяет мне ускорить разработку сложного функционала (парсеры ассетов, визуальный скриптинг) без потери качества и контроля над проектом.

## 📊 Roadmap Progress

**17 из 22 основных этапов завершены — 77%.** Процент показывает долю закрытых этапов Roadmap, а не процент готовности всего продукта.

| Направление | Статус |
|---|---|
| 🧠 Pawn Backend, Language Services и Workspace | ✅ Завершено |
| 🧩 Typed Visual IR, Control Flow и Rust Pawn Codegen | ⚙️ Активная разработка |
| 🔗 SourceMap, `pawncc` Diagnostics и ABI Parity | ⚙️ Активная разработка |
| 📦 Project Validation и Source Ownership / Manifest Migration | ⚙️ Активная разработка |
| 🎨 Blueprint Editor / Frontend Workspace | ⚙️ Активная разработка |
| 🐞 Pawn Debugger | 🗓️ Запланировано |
| 🏁 Production Quality | 🗓️ Запланировано |

Подробный список этапов находится в разделе [Roadmap](#-roadmap).

## ✨ Возможности

### 🧠 Pawn IDE и Language Engine

Редактор Pawn использует собственную языковую инфраструктуру на Rust, а не ограничивается подсветкой текста.

- Редактирование `.pwn` и `.inc`.
- Собственные Lexer, Parser, AST, Symbol Table и Semantic Analysis.
- Обнаружение синтаксических и семантических проблем.
- Индексация `#include`, `#tryinclude`, `#define`, native/forward/function declarations и параметров.
- Разрешение include-зависимостей, обнаружение циклов и кэширование индекса.
- Completion, hover, document symbols, Go to Definition и Find References.
- Workspace indexing, поиск символов по проекту и include-файлам.
- Отслеживание изменений файлов и повторный анализ зависимых документов.
- Управление вкладками, состоянием документов, dirty state и autosave.

Поддержка языковых конструкций определяется текущей реализацией Pawn parser и semantic engine. Это не обещание полной совместимости со всеми диалектами и сторонними расширениями Pawn.

### 🧩 Blueprint Visual Scripting

Visual Editor позволяет собирать логику проекта из графов и узлов.

- Event Graph и отдельные Function Graphs.
- SA-MP Event Callback nodes, Native Calls, User Function Calls и вызовы функций из include-файлов.
- Pure / Impure пользовательские функции.
- Раздельные Exec Pins и Data Pins.
- Переменные, Branch, Sequence, циклы, массивы, структуры, выражения и математические узлы в пределах поддерживаемого backend-набора.
- Создание, удаление, перемещение, копирование и вставка узлов.
- Дублирование Function Graphs, редактирование сигнатур и синхронизация связанных вызовов.
- Создание и переподключение связей, вставка узла в существующий wire.
- Контекстные меню узлов и пинов, поиск по доступным действиям.
- Автоматическая раскладка графа, grid snapping и улучшенная маршрутизация wires.
- Проверка целостности графа, типов и направлений пинов, ID, связей, функций и Pawn ABI.
- SourceMap для связи сгенерированных строк Pawn с исходными Graph/Node.

**Production Pawn Codegen выполняется Rust Visual Compiler.** Frontend передаёт `VisualProject` через Tauri IPC; Rust проверяет структуру и семантику, строит типизированный IR, валидирует его и генерирует Pawn Source вместе с SourceMap. TypeScript Codegen сохранён для parity/regression tests и legacy-совместимости, но не является production-генератором.


<div align="center">
  <img src="screenshots/samp_engine_graph.png" alt="Samp Engine — Visual Scripting" width="100%">
  <sub>Visual Scripting Graph</sub>
</div>

#### Compiler pipeline

```text
Visual Editor
    │
    ▼
VisualProject JSON
    │
    ▼
Rust validation
    │
    ▼
Typed Visual IR
    │
    ├── Expression IR
    └── Control Flow Graph
    │
    ▼
Pawn Backend
    │
    ├── Generated Pawn Source
    └── SourceMap (Graph / Node / Operation)
    │
    ▼
pawncc
    │
    ▼
Compiler diagnostics → Visual Graph nodes
```

Compiler pipeline проверяет входные данные до генерации, валидирует IR и SourceMap, а также проверяет соответствие generated-файла перед компиляцией с SourceMap. Это предотвращает привязку диагностики к устаревшей версии сгенерированного кода.

**Ограничение:** `Delay` и любые узлы, для которых ещё нет Rust lowering/backend implementation, не считаются поддерживаемыми. Асинхронная модель выполнения через `SetTimerEx` пока не завершена.


### 🧪 Pawn Compiler и диагностика

- Поиск и настройка `pawncc.exe`.
- Include paths и дополнительные аргументы компилятора.
- Компиляция обычного пользовательского Pawn Source.
- Отдельный Rust Visual Compiler pipeline для графов.
- Разбор stdout/stderr `pawncc` в структурированные diagnostics.
- SourceMap mapping generated Pawn → Graph / Node.
- Переход от compiler diagnostic к соответствующему узлу визуального графа, когда доступна корректная карта исходников.
- Фоновые задачи компиляции, получение статуса, отмена и подтверждение результата.

### 📁 Project System и Workspace

- Создание и открытие Samp Engine project.
- Project Explorer и дерево файлов.
- Project Manifest в `.samp_engine/project.json` и совместимая копия в корне проекта.
- Чтение и запись файлов с проверкой границ корня проекта.
- Восстановление активного проекта и состояния workspace.
- Вкладки документов, закрепление и контекстные действия.
- Docking/layout панелей, изменение размеров боковых панелей.
- Сохранение Pawn-документов и Visual Graph при переключении проекта и штатном завершении приложения.
- Project Session lifecycle и проверка session identity для IPC-операций.
- Транзакционное сохранение Generated Pawn / SourceMap / Manifest и recovery для незавершённых операций.
- Миграция старых manifest при открытии проекта.

Пользовательский `main_script` и сгенерированный `generated_script` — разные артефакты. Visual Compiler не должен перезаписывать пользовательский `.pwn`.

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

- Запуск и остановка локального `samp-server` как дочернего процесса.
- Статус процесса и PID.
- CPU и memory metrics через `sysinfo`.
- Чтение stdout/stderr и просмотр серверного лога с ограничением объёма.
- Редактирование `server.cfg`.
- Контроль активного проекта при запуске и остановке сервера.
- Защита от переключения проекта при работающем сервере.

Перед публикацией сервера задай собственный RCON password и проверь сетевые настройки.

<div align="center">
  <img src="screenshots/samp_engine_server.png" alt="Samp Engine — Server Manager" width="100%">
  <sub>Server Manager и конфигурация сервера</sub>
</div>

### 🗺️ Map Editor и Vulkan Renderer

Map Editor — нативный 3D viewport для работы с моделями GTA San Andreas и объектами сцены.

**Viewport и камера**
- Нативное Win32 child window с Vulkan renderer на `ash`.
- Swapchain, render pass, depth buffer, graphics pipelines и синхронизация кадров.
- Процедурная сетка и orbit camera.
- Отдельные Editor Scene и Asset Preview Scene.
- Resize и управление видимостью viewport при работе с панелями и модальными окнами.

**Asset Browser внутри Map Editor**
- Загрузка каталогов объектов, транспорта и персонажей GTA SA.
- Поиск, категории и переключение grid/list.
- Постраничное отображение результатов, чтобы большие каталоги не создавали тысячи DOM-элементов сразу.
- Категоризация объектов по локальному каталогу model ID.
- Выбор модели и добавление её в сцену.
- Просмотр доступных TXD raster names и выбор текстуры через Texture Picker.

**Scene Hierarchy и Inspector**
- Список объектов сцены и выделение одного или нескольких объектов.
- Видимость и блокировка объектов.
- Удаление объектов и групповые операции.
- Иерархия parent/child, назначение и отсоединение родителя.
- Сохранение world transform при изменении иерархии в поддерживаемых uniform-scale TRS случаях.
- Редактирование position, rotation и scale.
- Групповое перемещение, вращение и масштабирование.
- Undo / Redo истории изменений сцены.

**Transform Gizmo**
- Режимы Move, Rotate и Scale.
- Выделение объектов и hit testing.
- Предпросмотр трансформации во время взаимодействия.
- Shift snapping с настраиваемыми шагами для Move / Rotate / Scale.
- Отдельная синхронизация selection, locked objects и gizmo settings с render thread.

**RenderWare / GTA asset pipeline**
- IMG archive indexing и извлечение entries с учётом sector-based offsets.
- IDE metadata для сопоставления model ID, DFF и TXD.
- DFF parser: геометрии, позиции, нормали, UV, индексы, triangle/material groups и texture names.
- TXD parser: RenderWare Texture Dictionary и декодирование поддерживаемых DXT / uncompressed raster formats в RGBA.
- Поиск текстур по именам растров среди TXD в IMG, когда имя словаря заранее неизвестно.
- Ограниченные CPU LRU caches, fingerprint источников и дисковый cache результатов поиска текстур.
- GPU Mesh Cache и GPU Texture Cache с вытеснением неиспользуемых записей.
- Подготовка CPU assets отдельно от создания Vulkan resources.
- Очередь команд renderer с ограничением размера, приоритетами и обработкой по кадрам.
- Upload scheduler с бюджетом байтов/операций кадра и защитой от starvation.
- Отложенное освобождение GPU ресурсов после завершения соответствующих frame fences.

**Важно о статусе текстур:** парсинг DFF/TXD, извлечение имён, поиск raster names и cache layers реализованы. При этом полный путь загрузки всех игровых текстур, корректное сопоставление каждого материала и incremental texture upload продолжают развиваться и требуют проверки на разных моделях и версиях игровых архивов. Не следует считать, что каждая модель GTA SA уже отображается с полностью корректными материалами.

**Управление камерой:** средняя кнопка мыши — orbit; `Shift` + средняя кнопка — pan; колесо мыши — zoom. Конкретные действия gizmo и горячие клавиши отображаются в интерфейсе редактора.

Native viewport использует Win32 API, поэтому текущая реализация 3D Map Editor ориентирована на Windows.


<div align="center">
  <img src="screenshots/samp_engine_mapeditor.png" alt="Samp Engine — 3D Map Editor" width="100%">
  <sub>Map Editor и 3D viewport</sub>
</div>

### 🗂️ GTA SA Asset Browser

Отдельный Asset Browser сканирует loose-файлы, игровые IMG-архивы и дополнительные источники.

| Тип ресурса | Форматы / данные |
|---|---|
| 3D модели | `.dff` |
| Texture Dictionary | `.txd` |
| Collision | `.col` |
| Размещение объектов | `.ipl` |
| Object definitions | `.ide` |
| Изображения | `.bmp`, `.png`, `.jpg`, `.jpeg` |
| Pawn source | `.pwn`, `.inc` |
| Аудио | `.wav`, `.mp3`, `.ogg`, `.flac`, `.aac`, `.m4a`, `.wma`, `.aif`, `.aiff`, `.voc`, `.mp2` |

- Индексация GTA San Andreas и IMG archives.
- Обнаружение loose-файлов и ресурсов внутри IMG.
- Сведения об источнике ресурса: обычный файл или IMG entry.
- IDE metadata: model ID, TXD name и category там, где они доступны.
- Фильтры, поиск, постраничная выдача, preview и inspector.
- Сканирование дополнительных каталогов проекта и ресурсов приложения.
- Ограничения на количество архивов, entries, глубину обхода и объём диагностики.
- Persistent catalog cache с fingerprint источников.

Наличие формата в каталоге означает, что ресурс обнаружен и классифицирован. Это не гарантирует, что каждый формат уже можно редактировать или загружать в 3D сцену.


### 🧰 Дополнительные инструменты

- **Dialog Builder** — настройка параметров `ShowPlayerDialog`, preview и экспорт Pawn snippet.
- **TextDraw / HUD Builder** — текст, координаты, размеры, цвета и box-параметры, preview и генерация Pawn-кода.
- **Accessories Builder** — параметры `SetPlayerAttachedObject`: model ID, bone, offset, rotation и scale. Полноценный нативный preview персонажа и skeletal animation остаются WIP.
- **Includes Browser** — просмотр и поиск функций, natives, forwards, macros, variables, constants, enums и других символов include-файлов.
- **Themes** — 20 тем оформления и общая система UI-токенов.

Dialog и TextDraw/HUD инструменты — специализированные builders/snippet generators, а не полноценные игровые GUI/runtime designers.


### 🧭 Workspace, Docking и Themes

- Отдельные Start Screen и Home Workspace с разными задачами и интерфейсами.
- Восстановление последнего проекта и открытых документов после перезапуска.
- Вкладки документов с закреплением и контекстным меню.
- Перестраиваемая workspace-сетка с док-панелями и изменяемыми размерами боковой панели.
- 20 переключаемых тем оформления и централизованные UI-токены.

## 🧱 Технологический стек

| Технология | Назначение |
|---|---|
| Rust 2021 | Backend, Pawn Language Engine, Visual Compiler, asset parsers, project/file services |
| Tauri 2 | Desktop runtime, native window и IPC |
| SvelteKit / Svelte 5 | Интерфейс приложения |
| TypeScript | Frontend contracts, state и application adapters |
| Vulkan / `ash` 0.38 | Нативный 3D renderer |
| `cgmath` | Camera и scene math |
| `windows` crate | Win32 child window и input integration |
| `serde` / `serde_json` | IPC contracts, project manifest и VisualProject |
| `bincode` | Ограниченное бинарное представление cache payloads |
| `glslangValidator` | GLSL → SPIR-V |
| Node.js | Frontend tooling и integration tests |
| Cargo | Rust build и tests |

## 🏗️ Архитектура репозитория

```text
src/
├── lib/
│   ├── components/
│   │   ├── panels/                 # Pawn, Compiler, Assets, Server, CFG, HUD и др.
│   │   └── map-editor/             # Toolbar, Viewport, Hierarchy, Inspector, Asset Browser
│   ├── features/
│   │   ├── background-jobs/        # Background jobs contracts, client и state
│   │   ├── map-editor/             # Scene state, commands и IPC adapter
│   │   ├── pawn-editor/            # Pawn document state и language client
│   │   ├── visual/                 # Visual domain, commands, compiler client и state
│   │   ├── vulkan/                 # Renderer client и contracts
│   │   └── workspace/              # Project/workspace adapters и state
│   ├── stores/                     # Shared application/project/theme state
│   ├── visual/                     # Blueprint canvas и compatibility UI
│   └── routes/                     # Start screen и workspace routes
├── routes/
└── app.css

src-tauri/
├── capabilities/                   # Tauri v2 permissions
├── resources/                      # Bundled Pawn / SA-MP resources и plugins
├── shaders/                        # GLSL shaders
└── src/
    ├── app/                        # AppState и Project Session
    ├── asset_browser/              # Scanner, catalog и asset metadata
    ├── commands/                   # Tauri IPC handlers
    ├── diagnostics/                # Diagnostic model и source locations
    ├── pawn/                       # Lexer, Parser, AST, semantic, symbols, workspace
    ├── visual/compiler/            # Validator, typed IR, lowering, Pawn backend, SourceMap
    ├── visual/runtime/             # Visual runtime / VM infrastructure
    ├── vulkan/                     # Renderer, scene, mesh, texture, upload, lifecycle
    ├── dff_parser.rs               # RenderWare DFF
    ├── txd_parser.rs               # RenderWare TXD
    ├── gta_assets.rs               # GTA / IMG / IDE discovery
    ├── asset_cache.rs              # Memory and project disk cache infrastructure
    ├── project.rs                  # Project Manifest и lifecycle
    ├── filesystem.rs               # Safe project path resolution
    └── server_proc.rs              # SA-MP server process management

docs/architecture/                   # Architecture decisions and subsystem contracts
docs/blueprints/                     # Pawn types, format strings, transform contracts
tests/                               # Node integration tests and fixtures
screenshots/                         # Application screenshots
```

Подробные технические документы: [`docs/architecture`](docs/architecture/README.md).

## 📂 Формат проекта

Пример структуры созданного проекта:

```text
MyGamemode/
├── .samp_engine/
│   ├── project.json
│   └── cache/
│       ├── meshes/
│       ├── textures/
│       ├── catalog/
│       ├── thumbnails/
│       └── cache.json
├── samp_engine.project.json
├── gamemodes/
│   ├── main.pwn
│   ├── main.graph.json
│   ├── main.rust-generated.pwn
│   └── main.rust-generated.source-map.json
├── pawno/
│   ├── pawncc.exe
│   └── include/
├── plugins/
├── filterscripts/
├── includes/
├── scriptfiles/
├── logs/
└── server.cfg
```

`main.pwn` — пользовательский Pawn source. `main.graph.json` — VisualProject. `main.rust-generated.pwn` и `main.rust-generated.source-map.json` — отдельные артефакты Rust Visual Compiler. Наличие `pawno`, `plugins` и других каталогов зависит от шаблона и состава конкретного проекта.

Кэш приложения хранится в `.samp_engine/cache/` внутри активного проекта. Кэшируемые данные можно безопасно пересоздать; не используй cache как место хранения исходников проекта.

## 🚀 Установка и запуск

### Поддерживаемая платформа

- Windows 10 / 11 x64 — основная платформа приложения.
- Нативный Map Editor требует Windows и Vulkan-совместимый GPU/драйвер.
- Для интерфейса Tauri требуется Microsoft Edge WebView2 Runtime.

### Требования для сборки из исходников

- Node.js 22 и npm.
- Rust stable toolchain и Cargo.
- Visual Studio Build Tools / MSVC C++ toolchain.
- Системные зависимости Tauri для Windows: [Tauri prerequisites](https://tauri.app/start/prerequisites/).
- Vulkan SDK с `glslangValidator`.
- Vulkan-compatible graphics driver.

Build script компилирует GLSL shaders в SPIR-V. `glslangValidator` должен находиться в `$VULKAN_SDK/Bin` или в `PATH`. CI использует Vulkan SDK `1.4.309.0`.


### Получение исходников

```bash
git clone https://github.com/LolaKola/samp_engine.git
cd samp_engine
npm ci
```

### Запуск в режиме разработки

```bash
npm run tauri:dev
```

### Production build

```bash
npm run tauri:build
```

Сборка Tauri создаёт установочные пакеты в каталоге `src-tauri/target/release/bundle/`.

## 🧪 Проверки и тесты

Команды выполняются из корня репозитория.

```bash
# SvelteKit sync + Svelte / TypeScript diagnostics
npm run check:frontend

# Rust formatting + library tests + cargo check
npm run check:backend

# Полный frontend и backend check
npm run check

# Visual Validator + Codegen + Blueprint integration tests
npm run test:visual

# Production frontend bundle
npm run build
```

Эквивалентные Rust-команды:

```bash
cargo fmt --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
cargo check --manifest-path src-tauri/Cargo.toml
```

GitHub Actions workflow выполняет frontend checks, Rust formatting/tests/check и отдельные Visual Codegen / Blueprint integration suites на Windows runner. Для Rust build требуется Vulkan SDK, поскольку shaders компилируются во время build script.

## 🧭 Статус и Roadmap

Samp Engine находится в активной Alpha-разработке. Статусы ниже описывают подсистемы, а не общий процент готовности продукта.

| Подсистема | Статус | Примечание |
|---|---|---|
| Pawn Lexer / Parser / AST / Semantic Engine | ✅ Реализовано | Расширяется поддержка языковых конструкций и include |
| Pawn Workspace / Include Index / Language Services | ✅ Реализовано | Индексация, поиск, completion и навигация |
| Pawn Editor / Document lifecycle | ✅ Реализовано | Вкладки, dirty state, autosave и project transitions |
| Visual Graph model / validation | ✅ Реализовано | Graph integrity, типы и связи |
| Typed Visual IR / Control Flow | ✅ Реализовано | Rust-owned compiler representation |
| Rust Pawn Codegen / SourceMap | ✅ Реализовано | Production pipeline и diagnostics mapping |
| Project Manifest / Project Session | ✅ Реализовано | Миграция, транзакционное сохранение и recovery |
| Workspace / Docking / Themes | ✅ Реализовано | Layout, tabs, session restore и 20 тем |
| SA-MP Server Manager | ✅ Реализовано | Process lifecycle, status, metrics и logs |
| Dialog / TextDraw builders | ✅ Базовая функциональность | Preview и Pawn snippet generation |
| GTA Asset Browser | ⚙️ Развивается | Каталог, IMG/IDE metadata, persistent catalog cache |
| Vulkan renderer lifecycle / scene | ✅ Базовая инфраструктура | Native thread, queue, sync и deferred resource retirement |
| Map Editor scene tools | ⚙️ Развивается | Hierarchy, multi-select, transform gizmo, snapping, undo/redo |
| DFF / TXD texture pipeline | ⚙️ Развивается | Parsing, raster lookup, CPU/GPU caches; material coverage требует runtime validation |
| Incremental GPU texture uploads | 🗓️ В разработке | Полный texture upload queue и frame-budget integration |
| Asset thumbnails | 🗓️ Запланировано | Persistent thumbnail generation/cache |
| Pawn Debugger | 🗓️ Запланировано | Breakpoints, stepping и runtime mapping |
| Character preview / skeletal animation | 🗓️ Запланировано | Skeleton, skinning и attached object preview |
| Production hardening | 🗓️ Запланировано | UX polish, crash handling и release validation |

### Ближайшие технические задачи

1. Завершить и проверить DFF material → TXD raster → Vulkan descriptor binding на широком наборе игровых моделей.
2. Интегрировать incremental texture uploads с общим бюджетом GPU работы на кадр.
3. Развить Asset Browser thumbnails и ускорить навигацию по крупным IMG.
4. Продолжить работу над стабильностью Map Editor на больших сценах.
5. Реализовать Pawn Debugger и полноценный character/animation workflow.
6. Подготовить воспроизводимый release pipeline и расширить пользовательскую документацию.

## 📚 Документация

- [Architecture overview](docs/architecture/README.md)
- [Vulkan renderer architecture](docs/architecture/vulkan-render-architecture.md)
- [Visual Compiler pipeline](docs/architecture/visual-compiler-pipeline.md)
- [Visual Feature architecture](docs/architecture/visual-feature.md)
- [Pawn Editor architecture](docs/architecture/pawn-editor-architecture.md)
- [Project Session](docs/architecture/project-session.md)
- [Workspace architecture](docs/architecture/workspace-architecture.md)
- [Background jobs](docs/architecture/background-jobs.md)
- [Blueprint Pawn types](docs/blueprints/FORMAT_STRING_AND_PAWN_TYPES.md)
- [Transform / Rotator](docs/blueprints/ROTATOR_AND_TRANSFORM.md)

## 🤝 Вклад в проект

1. Создай fork репозитория.
2. Создай отдельную feature-ветку.
3. Внеси изменения и добавь regression tests для нового поведения.
4. Выполни `npm run check` и `npm run test:visual`.
5. Открой Pull Request с описанием изменений и результатами проверок.

## 📄 Лицензия и сторонние ресурсы

Оригинальный исходный код Samp Engine распространяется по лицензии [MIT](LICENSE).

MIT не распространяется автоматически на сторонние файлы, включённые в `src-tauri/resources/`, и на сторонние npm/Cargo зависимости. Они сохраняют собственные лицензии и авторские права. Известные сведения перечислены в [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Перед распространением собранного приложения проверь право на redistribution bundled Pawn / SA-MP runtime, бинарных файлов, плагинов, include-файлов и других сторонних компонентов. Наличие файла в репозитории само по себе не подтверждает право распространять его в публичном installer/portable archive.

---

<div align="center">
  <strong>🛠️ Samp Engine</strong><br>
  <sub>Built with Rust · Tauri · Svelte · Vulkan</sub>
</div>