# 🛠️ Samp Engine

**Samp Engine** — это мощный десктопный инструмент нового поколения для разработки модов и серверов SA-MP (San Andreas Multiplayer). Приложение объединяет в себе профессиональный редактор кода, визуальный граф-скриптинг, **нативный 3D-редактор карт на Vulkan** и менеджер сервера в едином современном интерфейсе.

Разработан с использованием передовых технологий: **Rust**, **Tauri v2**, **SvelteKit** и **нативного Vulkan-рендерера (ash)**.


<div align="center">
  <img src="https://s6.iimage.su/s/06/u4fe4pox8w3M7D2KDRTlU0rjcBfFzXlyWu6pe9kLQ.png" alt="Samp Engine Main Interface" width="100%">
</div>

---

## ✨ Особенности

### 🔧 Комплексная среда разработки
*   **Pawn IDE:** Подсветка синтаксиса, автодополнение, мгновенная компиляция `.pwn`.
*   **Visual Scripting:** Создание игровой логики через удобную систему нод (Event Graph) без необходимости писать код вручную. Автоматическая генерация чистого и оптимизированного Pawn-кода.
    > ⚠️ *Статус: В активной разработке. Генерация кода может работать некорректно в некоторых сложных сценариях.*
*   **UI/HUD Designer:** Визуальный конструктор TextDraw'ов и диалоговых окон с предпросмотром изменений в реальном времени. Экспорт готового кода для установки в мод.
*   **Server Manager:** Полное управление конфигурацией `server.cfg`, запуск и остановка сервера одной кнопкой, мониторинг логов и интерактивная консоль.

### 🗺️ 3D Редактор Карт — Native Vulkan (Alpha)
*   **Собственный рендерер на ash 0.38**: Swapchain, Render Pass, Descriptor Sets, Push Constants. Рендеринг в нативное Win32-child окно поверх WebView2.
*   **Blender-style навигация**: Орбитальная камера (СКМ), панорама (Shift+СКМ), зум (колесо). Бесконечная процедурная сетка с осями X/Y.
*   **Орбитальная камера в стиле Blender:**
    *   🖱️ **СКМ (зажать колесо)** — вращение вокруг цели
    *   ⇧ **Shift + СКМ** — панорамирование
    *   🔄 **Колесо мыши** — приближение / отдаление
*   **Парсер GTA SA ассетов**: 
    *   **TXD**: Декодирование DXT1/3/5, RGBA8, BGR565, PAL8. Поиск в loose-файлах и IMG-архивах.
    *   **DFF**: Загрузка геометрии, UV, нормалей. Автоматическая нормализация масштаба и конвертация координат (GTA Y-up → Vulkan Z-up). Привязка текстур по именам из материалов.

<div align="center">
  <table>
    <tr>
      <td><img src="https://s6.iimage.su/s/06/uzzLVbOxuljbXHrXCNHEz82481o2rws9AtrI9q0E8.png" alt="Visual Scripting Graph" width="100%"></td>
      <td><img src="https://s6.iimage.su/s/06/u7asNUGxKkBygJKQtUAOroJ0c0lKnoXZpnTeZwebO.png" alt="Server & Config Panel" width="100%"></td>
    </tr>
    <tr>
      <td><img src="https://s6.iimage.su/s/06/u4xgtI8xDn9FY3CcAGJzB8mlTHpRPae0ZRMbOAqmK.png" alt="Server & Config" width="100%"></td>
      <td><img src="https://s6.iimage.su/s/06/uX61xWLx8EFsCfobXrjCiO5Z7UMtWwz4UyML8m3m8.png" alt="Accessories" width="100%"></td>
    </tr>
  </table>
</div>

### ⚙️ Технологический стек
| Технология | Назначение |
| :--- | :--- |
| **Rust** | Бэкенд, парсеры бинарных форматов (RW DFF/TXD/IMG), безопасность памяти |
| **Vulkan (ash 0.38)** | Нативный рендерер: Swapchain, Pipelines, Descriptors, Barriers |
| **cgmath** | Математика камеры, матрицы MVP, кватернионы |
| **windows-rs** | Win32 API: Child HWND, WndProc, Input handling |
| **Tauri v2** | Безопасный bridge между Rust и Svelte frontend |
| **SvelteKit 5** | Reactive UI, `$state`, `$props`, TypeScript |
| **glslangValidator** | Компиляция GLSL → SPIR-V при сборке |

---

## 🤖 Разработка с помощью ИИ

Данный проект разрабатывается с частичным использованием искусственного интеллекта. ИИ выступает в роли помощника при написании кода, генерации архитектуры компонентов и оптимизации рутинных задач, однако вся ключевая логика, дизайн системы и финальные решения принимаю я. Это позволяет мне ускорить разработку сложного функционала (парсеры ассетов, визуальный скриптинг) без потери качества и контроля над проектом.

---

## 🚀 Roadmap

- [x] ✅ **Native Vulkan Renderer**: Swapchain, Grid, Orbit Camera
- [x] ⚠️ **Texture System**: TXD Parser (DXT/RGBA), Sampler, Descriptor Sets
- [x] ⚠️ **Model Loading**: DFF Parser, Vertex/Index Buffers, Coordinate Conversion
- [ ] **Scene Editing**: Gizmos (Move/Rotate/Scale), Selection, Hierarchy
- [ ] **Skeleton & Animation**: Bone parsing from DFF, Skinning shader, Keyframe interpolation
- [ ] **Ray Tracing**: RTX reflections/shadows (prototype exists)
- [ ] **Character Accessories**: Skin customization in 3D viewport
- [ ] **Expanded Import**: Support for more GTA formats & custom assets

---

## 📦 Установка и Запуск

### Требования
*   **Windows 10/11** (3D-редактор использует Win32 + Vulkan; остальной интерфейс кроссплатформенный)
*   [Node.js](https://nodejs.org/) (v18+)
*   [Rust](https://www.rust-lang.org/tools/install) (latest stable)
*   [Vulkan SDK](https://vulkan.lunarg.com/sdk/home) — нужен `glslangValidator` для компиляции шейдеров при сборке. Установи переменную окружения `VULKAN_SDK` (ставится автоматически установщиком SDK).
*   Драйверы видеокарты с поддержкой Vulkan 1.2+
*   Системные зависимости Tauri (см. [официальную документацию](https://tauri.app/v2/guides/getting-started/prerequisites))

### Быстрый старт

1.  Клонируйте репозиторий:
    ```bash
    git clone https://github.com/LolaKola/samp_engine.git
    cd samp_engine
    ```

2.  Установите зависимости Node.js и Rust:
    ```bash
    npm install
    cargo build --manifest-path src-tauri/Cargo.toml
    ```

3.  Запустите в режиме разработки (горячая перезагрузка):
    ```bash
    npm run tauri:dev
    ```

4.  Сборка релизной версии:
    ```bash
    npm run tauri:build
    ```

---

## 📂 Структура проекта

```text
samp_engine/
├── src/                      # Svelte Frontend
│   ├── lib/components/       # UI Panels, Modals, Editors
│   ├── lib/stores/           # App State (Svelte stores)
│   ├── routes/               # Pages (Workspace, Settings)
│   └── lib/visual/           # Visual Scripting Logic
├── src-tauri/                # Rust Backend
│   ├── capabilities/         # Tauri v2 Permissions
│   ├── resources/            # Bundled Assets (PAWNO, Plugins)
│   ├── shaders/              # GLSL Sources (compiled to SPIR-V)
│   └── src/
│       ├── vulkan/           # 🌋 Renderer Modules
│       │   ├── camera.rs     # Orbit Cam, Win32 WndProc
│       │   ├── swapchain.rs  # Swapchain, Depth, Framebuffers
│       │   ├── scene.rs      # Scene Objects, DFF Loading, Skeleton Prep
│       │   ├── texture.rs    # Image Upload, Samplers
│       │   └── renderer.rs   # Main Render Loop
│       ├── dff_parser.rs     # RenderWare DFF Geometry/Materials
│       ├── txd_parser.rs     # RenderWare TXD Textures (DXT/RGBA)
│       ├── gta_assets.rs     # IMG/IDE Scanning
│       └── commands.rs       # Tauri IPC Handlers
├── static/                   # Icons, Favicons
├── package.json              # Node Dependencies
└── Cargo.toml                # Rust Dependencies
```


## 🤝 Участие в проекте

Мы приветствуем вклад в развитие Samp Engine! Если вы хотите помочь:

1. Создайте Fork репозитория.
2. Создайте ветку для вашей фичи (`git checkout -b feature/amazing-feature`).
3. Закоммитьте изменения (`git commit -m 'Add amazing feature'`).
4. Отправьте Pull Request.

---

## 📄 Лицензия

Этот проект распространяется под лицензией MIT. См. файл [LICENSE](LICENSE) для подробностей.

> **⚠️ Примечание:** Приложение находится в стадии активной разработки (Alpha/Beta). Некоторые функции (особенно Map Editor, Visual Scripting и Accessories) могут работать нестабильно или быть незавершенными. Бэкапьте свои проекты перед использованием! а лучше вообще не пользоваться данным приложением пока оно не будет работать нормально!!!


---

### Как отправить в GitHub

1.  Сохрани обновлённый `README.md`.
2.  В терминале выполни:
    ```bash
    git add .
    git commit -m "feat: native Vulkan scene — TXD textures, DFF models & modular renderer"
    git push origin main
    ```
3.  В описание коммита (если используешь GUI или `-m` с переносами) вставь текст из раздела **1**.