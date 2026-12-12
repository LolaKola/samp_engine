# 🛠️ Samp Engine

**Samp Engine** — desktop IDE для разработки SA-MP / Pawn-проектов. Приложение объединяет редактор Pawn, анализатор и индексатор проекта, визуальное программирование с генерацией Pawn через Rust, компилятор `pawncc`, менеджер SA-MP-сервера, каталог GTA SA-ресурсов и нативный 3D viewport на Vulkan.

Проект находится в активной разработке (**Alpha**). Некоторые инструменты являются генераторами кода или рабочими прототипами, а не законченными редакторами игрового runtime.


<div align="center">
  <img src="https://s6.iimage.su/s/06/u4fe4pox8w3M7D2KDRTlU0rjcBfFzXlyWu6pe9kLQ.png" alt="Samp Engine Main Interface" width="100%">
</div>

## 🤖 Разработка с помощью ИИ

Данный проект разрабатывается с частичным использованием искусственного интеллекта. ИИ выступает в роли помощника при написании кода, генерации архитектуры компонентов и оптимизации рутинных задач, однако вся ключевая логика, дизайн системы и финальные решения принимаю я. Это позволяет мне ускорить разработку сложного функционала (парсеры ассетов, визуальный скриптинг) без потери качества и контроля над проектом.

## Возможности

### Pawn IDE и инструменты языка

- Редактор `.pwn` и `.inc` с подсветкой синтаксиса.
- Лексер, парсер и AST Pawn на Rust.
- Сбор таблицы символов и семантический анализ: объявления, области видимости, типы выражений, вызовы функций и диагностики.
- Индексация `#include`, `#tryinclude`, `#define`, native/forward-прототипов и параметров.
- Рекурсивное разрешение include-зависимостей, обнаружение циклов и кэширование индекса.
- Completion, hover, document symbols, переход к определению и поиск ссылок.
- Индексатор Pawn-проекта и file watcher: отслеживание изменений файлов и повторный анализ зависимых документов.

Поддерживаемые языковые конструкции и внешние символы определяются текущей реализацией Pawn parser/semantic engine. Это не заявление о полной совместимости со всеми расширениями Pawn и всеми сторонними include-файлами.

### Visual Scripting и Rust Codegen

- Event Graph и отдельные Function Graphs.
- Узлы событий SA-MP, вызовов Native и пользовательских функций, переменных, Branch, Sequence, арифметики и Vector.
- Связи Exec/Data pins, редактирование параметров, глобальные и локальные переменные.
- Rust Validator проверяет структуру графа, связи и направления пинов, совместимость типов, идентификаторы Pawn, function/event ABI, циклы Data Flow и Execution Flow.
- VisualProject преобразуется в typed Visual IR: expressions, operations, control-flow blocks и terminators.
- Rust Backend генерирует функции, callbacks и полный Pawn Source.
- `PawnGeneratedSource` содержит Pawn-код и `SourceMap`, связывающий сгенерированные диапазоны с исходными Visual Nodes.
- Диагностики `pawncc` могут быть сопоставлены с Visual Nodes; из панели компилятора можно перейти к проблемному узлу.

**Основной генератор — Rust Visual Compiler.** Frontend вызывает Tauri-команду `generate_pawn_with_source_map_from_json`. TypeScript `src/lib/visual/codegen.ts` оставлен для parity-проверок и миграционной совместимости, но не является production source of truth.

Ограничения текущего Backend: `Delay` пока отклоняется как неподдерживаемая операция; для него потребуется отдельное асинхронное lowering-поведение, например на основе `SetTimerEx`. Другие узлы, не имеющие Rust lowering, также должны явно считаться неподдерживаемыми, а не предполагаться реализованными.

<div align="center">
  <img src="https://s6.iimage.su/s/06/uzzLVbOxuljbXHrXCNHEz82481o2rws9AtrI9q0E8.png" alt="Visual Scripting Graph" width="100%">
</div>

### Компиляция Pawn

- Поиск и настройка `pawncc.exe`.
- Настройка include paths и дополнительных аргументов компилятора.
- Запуск обычной компиляции и отдельного Rust Visual Compiler pipeline.
- Разбор stdout/stderr `pawncc` в структурированные diagnostics.
- Compile-with-SourceMap проверяет, что исходный `.pwn` на диске соответствует переданному Generated Source, чтобы не применять устаревшие координаты.
- Диагностики сохраняют контекст Graph/Node, когда исходная строка сопоставлена с SourceMap.

При запуске **Rust + SourceMap** Visual Graph сохраняется, Rust Codegen создаёт отдельный файл рядом с основным скриптом: например, `gamemodes/main.rust-generated.pwn`, после чего этот файл компилируется. Это отделяет результат Visual Codegen от основного пользовательского `.pwn` файла в данном compile pipeline.

### Проекты и файловая система

- Создание и открытие Samp Engine project.
- Manifest с настройками компилятора, include paths, основным Pawn-файлом и Visual Graph.
- Автосохранение изменённого Visual Project.
- Дерево файлов проекта и чтение/запись project files.
- Начальный шаблон включает основной `.pwn`, Visual Graph, `server.cfg`, папки логов и служебную metadata-папку.
- При наличии bundled resources шаблон проекта копирует Pawno, серверные файлы, includes и плагины.
- Backend нормализует корень проекта и проверяет пути; операции с файлами ограничены корнем проекта, с проверками traversal и символических ссылок в чувствительных местах.

Manifest хранится в `.samp_engine/project.json`. Для совместимости также поддерживается копия `samp_engine.project.json` в корне проекта. Ключевые пути: `main_script` — пользовательский Pawn-файл, `generated_script` — generated Pawn из Visual Graph, `visual_graph` — JSON визуального проекта. При открытии старых manifest поле `generated_script` восстанавливается из `main_script` по отдельному имени `*.rust-generated.pwn`.

### SA-MP Server Manager

- Запуск и остановка `samp-server` как дочернего процесса.
- Отображение состояния, PID и пути к бинарнику.
- Сбор CPU и memory metrics через `sysinfo`.
- Перехват stdout/stderr и просмотр серверного лога с ограничением объёма читаемого лога.
- Редактор `server.cfg` с формой и raw-режимом.

<div align="center">
  <img src="https://s6.iimage.su/s/06/u7asNUGxKkBygJKQtUAOroJ0c0lKnoXZpnTeZwebO.png" alt="Server and Config Panel" width="100%">
</div>

### GTA SA Asset Browser и форматы RenderWare

Asset Browser индексирует ресурсы из loose-файлов и IMG-архивов. Текущие категории:

| Категория | Расширения |
|---|---|
| 3D-модели | `.dff` |
| Texture Dictionary | `.txd` |
| Collision | `.col` |
| Map placement | `.ipl` |
| Object definitions | `.ide` |
| Изображения | `.bmp`, `.png`, `.jpg`, `.jpeg` |
| Pawn | `.pwn`, `.inc` |
| Audio | `.wav`, `.mp3`, `.ogg`, `.flac`, `.aac`, `.m4a`, `.wma`, `.aif`, `.aiff`, `.voc`, `.mp2` |

Каталог хранит источник каждого ресурса: относительный путь к файлу или запись IMG-архива. IDE-данные используются для сопоставления model ID, TXD name и категории там, где такие сведения доступны. В UI есть поиск, фильтры, постраничный список и inspector.

Парсеры Rust обеспечивают:

- IMG: чтение каталога архива и извлечение entries с проверкой границ.
- IDE: чтение объектных определений и metadata.
- DFF: извлечение геометрии, UV, нормалей, треугольников, материалов и ссылок на текстуры.
- TXD: чтение RenderWare texture dictionary, включая DXT1/3/5 и поддерживаемые несжатые форматы.

Для сканирования установлены лимиты глубины, количества просмотренных записей, архивов, ресурсов и предупреждений. Это защищает каталог от неограниченного обхода больших или некорректных деревьев.

### Native Vulkan Map Editor

- Нативный Win32 child viewport с Vulkan renderer на `ash`.
- Swapchain, depth buffer, render pass, graphics pipelines, descriptor sets и синхронизация кадров.
- Процедурная сетка и orbit camera.
- Загрузка DFF-моделей, GPU vertex/index buffers, текстуры и группировка геометрии по материалам.
- Список объектов сцены, выбор и редактирование position/rotation/scale.
- Отдельное хранилище Preview Scene для Asset Browser, не смешиваемое со сценой редактора.
- Undo/redo истории объектов сцены в Frontend store.

**Навигация:** средняя кнопка мыши — orbit; `Shift` + средняя кнопка — pan; колесо мыши — zoom.

Native viewport использует Win32 API. Поэтому текущая реализация 3D Map Editor ориентирована на Windows, даже если отдельные модули приложения могут быть переносимыми.

<div align="center">
  <img src="https://s6.iimage.su/s/06/u4xgtI8xDn9FY3CcAGJzB8mlTHpRPae0ZRMbOAqmK.png" alt="Map and 3D tools" width="100%">
</div>

### Дополнительные визуальные инструменты

- **Dialog Builder:** предпросмотр параметров `ShowPlayerDialog` и экспорт Pawn-snippet в `scriptfiles/dialogs_export.pwn`.
- **TextDraw / HUD Builder:** редактирование текста, координат, размера букв, цвета и box-параметров с предпросмотром и генерацией Pawn-кода.
- **Accessories Builder:** настройка параметров `SetPlayerAttachedObject` — model ID, bone, offset, rotation и scale. Раздел помечен как WIP; полноценный Vulkan preview персонажа/аксессуара пока не реализован.

## Технологии

| Технология | Назначение |
|---|---|
| Rust 2021 | Backend, Pawn tooling, Visual Compiler, проектная файловая система, парсеры |
| Tauri v2 | Desktop runtime и IPC между Rust и Frontend |
| SvelteKit / Svelte 5 | Интерфейс и реактивные панели |
| TypeScript | Frontend contracts, stores, parity/reference codegen |
| Vulkan / `ash` 0.38 | Нативный 3D renderer |
| `cgmath` | Матрицы и математика камеры/сцены |
| `windows` crate | Win32 window/input integration |
| `glslangValidator` | GLSL → SPIR-V для Vulkan shaders |
| `serde` / `serde_json` | Сериализация project, IR и Tauri contracts |

## Архитектура

```text
src/
├── lib/
│   ├── components/
│   │   ├── panels/              # Editor, Compiler, Map, Assets, Server, CFG, HUD...
│   │   └── asset-browser/       # Каталог, фильтры, список, preview и inspector
│   ├── stores/                  # Project, Pawn Editor, scene и app state
│   ├── visual/
│   │   ├── codegen.ts           # TypeScript parity/reference generator
│   │   ├── api.ts               # Tauri Visual Compiler API и runtime contracts
│   │   ├── store.ts             # VisualProject и graph editing state
│   │   └── *.svelte             # Node Graph, Nodes, Tabs, Details, Sidebar
│   └── routes/                  # Start screen и workspace
│
├── tests/
│   ├── fixtures/                # VisualProject и Rust/TS ABI parity fixtures
│   └── visual-codegen.integration.test.mjs
│
└── src-tauri/
    ├── capabilities/            # Tauri v2 permissions
    ├── resources/                # Bundled Pawno, SA-MP server, plugins, includes
    ├── shaders/                  # GLSL shaders
    └── src/
        ├── app/                  # AppState и активный workspace
        ├── asset_browser/        # Scanner и asset catalog types
        ├── commands/             # Tauri IPC handlers
        ├── diagnostics/          # Structured diagnostics и source locations
        ├── pawn/                 # Lexer, parser, AST, semantic, includes, workspace
        ├── visual/
        │   └── compiler/
        │       ├── backend/      # Pawn emitters, source generator, writer и SourceMap
        │       ├── ir.rs         # Typed Visual IR
        │       ├── lowering.rs   # VisualProject → IR
        │       └── validation.rs # IR validation
        ├── vulkan/               # Camera, swapchain, renderer, scene, textures, meshes
        ├── project.rs            # Manifest и project operations
        ├── filesystem.rs         # Защищённое разрешение путей
        ├── server_proc.rs        # Управление SA-MP server process
        ├── gta_assets.rs         # IMG/IDE и GTA asset discovery
        ├── dff_parser.rs         # RenderWare DFF
        ├── txd_parser.rs         # RenderWare TXD
        └── inc_parser.rs         # Native/include index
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

## Установка и запуск

### Требования

- Windows 10/11 для полного набора функций, особенно нативного Win32/Vulkan viewport.
- Node.js и npm — версии, совместимые с установленными SvelteKit/Vite пакетами.
- Rust stable toolchain.
- Visual C++ Build Tools и прочие системные зависимости Tauri для Windows (см. [Tauri prerequisites](https://tauri.app/start/prerequisites/)).
- Vulkan SDK с `glslangValidator` и GPU-драйвер с поддержкой Vulkan 1.2 для сборки и запуска 3D renderer.

Build script ищет `glslangValidator` в `$VULKAN_SDK/Bin` на Windows или в `PATH`, затем компилирует четыре shader-файла в SPIR-V. Если SDK установлен в нестандартное место, задай `VULKAN_SDK`.

### Получение исходников

```bash
git clone https://github.com/LolaKola/samp_engine.git
cd samp_engine
npm install
```

### Разработка

```bash
npm run tauri:dev
```

### Production build

```bash
npm run tauri:build
```

Для отдельной проверки Frontend/Rust и Visual Compiler используй команды ниже.

## Проверки и тесты

Из корня репозитория:

```bash
# SvelteKit sync + TypeScript/Svelte diagnostics
npm run check:frontend

# Rust formatting + все library tests + cargo check
npm run check:backend

# Полный набор Frontend и Backend checks
npm run check

# Rust Visual Validator tests + TypeScript Codegen parity tests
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

## Roadmap

### Базовые системы и Visual Compiler

- ✅ Rust/Tauri/Svelte desktop foundation.
- ✅ Pawn lexer, parser, semantic analysis и language services.
- ✅ Pawn project workspace, include indexing, dependency tracking и file watcher.
- ✅ Project manifest, project file operations и базовые path-safety checks.
- ✅ Visual Graph structure validation и typed Visual IR.
- ✅ Expression и Control Flow lowering/validation.
- ✅ Pawn type/ABI formatting, event callback contracts и shared parity fixtures.
- ✅ Rust Pawn Source Generator и SourceMap.
- ✅ `pawncc` diagnostics → Visual Node SourceMap integration.
- ✅ Rust Visual Compiler как основной генератор в Visual Editor.

### Следующие этапы

- ⚙️ **Source Ownership / Manifest Migration:** формализовать владение generated `.pwn`, разделить пользовательские и generated source, закрепить manifest/output metadata и актуальность SourceMap.
- ⚙️ **Blueprint Editor:** расширить UX графа, навигацию, редактирование связей и диагностики, улучшить масштабируемость больших графов.
- ⚙️ **Pawn Debugger:** подготовить debug pipeline, breakpoints и сопоставление исполнения с Pawn/Visual Source.
- ⚙️ **Asset Browser expansion:** довести catalog/index/cache слои, добавить устойчивое thumbnail pipeline и улучшить работу с крупными IMG.
- ⚙️ **Character accessories:** полноценный нативный preview персонажа, skeleton mapping и attached-object editing.
- ⚙️ **Animation:** skeleton parsing, skinning и воспроизведение анимации.
- ⚙️ **Production quality:** UX polish, crash/error handling, тесты интеграционных сценариев, документация и release packaging.

Отмеченные `✅` пункты отражают реализованные подсистемы в текущем дереве исходников, но не означают, что весь продукт уже имеет production-ready статус.

## Вклад в проект

1. Создай fork репозитория.
2. Создай отдельную feature-ветку.
3. Внеси изменения и добавь тесты для нового поведения.
4. Выполни `npm run check` и `npm run test:visual`.
5. Открой Pull Request с описанием изменений и результатов проверок.

---

**Статус:** Alpha · **Версия приложения:** 0.1.1 · **Основной Visual Codegen:** Rust Visual Compiler.
