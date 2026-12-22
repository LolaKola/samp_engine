# Contributing to Samp Engine

Samp Engine — desktop IDE для SA-MP / Pawn на Rust, Tauri 2, Svelte 5 и Vulkan.

## Перед началом

1. Прочитайте [Samp Engine Wiki](wiki/Home.md) и [архитектурные заметки](docs/architecture/README.md).
2. Проверьте открытые Issues и Pull Requests.
3. Для крупных изменений сначала опишите проблему и решение в Issue.
4. Не добавляйте пользовательские проекты, игровые ресурсы, секреты и локальные настройки.

## Требования

- Node.js 22 и npm.
- Rust stable и Cargo.
- Vulkan SDK с glslangValidator для Rust build/test.
- Системные зависимости Tauri 2 для вашей ОС.

## Локальные проверки

Из корня репозитория:

```bash
npm ci
npm run check:frontend
npm run check:backend
npm run test:visual
```

Rust отдельно:

```bash
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo check --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

## Правила разработки

- Не ломайте IPC-контракты без согласованного обновления frontend и backend.
- Rust: используйте Result и ?, избегайте unwrap в runtime-пути.
- Долгие операции должны учитывать отмену и актуальность Project Session.
- Svelte 5: используйте Runes ($state, $derived, $effect).
- Файловые операции обязаны проверять границы активного проекта.
- Для Vulkan соблюдайте lifecycle ресурсов и GPU synchronization.
- Не выдавайте неподключённые runtime-возможности за реализованные.
- Добавляйте регрессионные тесты и не переписывайте несвязанные файлы.

## Pull Request

Укажите проблему, решение, изменённые подсистемы, ручную проверку, результаты check:frontend / check:backend / test:visual, скриншоты для UI и известные ограничения.
