# Быстрый старт

## Требования

Node.js 22, npm, Rust stable, Vulkan SDK с glslangValidator и системные зависимости Tauri 2.

## Запуск

```bash
npm ci
npm run tauri:dev
```

Production build:

```bash
npm run tauri:build
```

## Проверки

```bash
npm run check:frontend
npm run check:backend
npm run test:visual
```

## Pawn workflow

1. Откройте или создайте Samp Engine project.
2. Откройте Pawn Editor и создайте PWN-файл.
3. Проверьте индексацию Workspace и include.
4. Откройте Compiler Panel и проверьте обнаружение pawncc.
5. Скомпилируйте скрипт и проверьте diagnostics и выходной AMX.

Создание AMX-файла само по себе не означает, что он запущен внутри Samp Engine.

Для GTA SA asset workflow укажите каталог игры в приложении. Не добавляйте игровые архивы в Git.
