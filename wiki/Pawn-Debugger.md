# Pawn Debugger

## Реализовано

- Debug Session Core и жизненный цикл сессий.
- Хранение breakpoints и watch expressions.
- Runtime Adapter contract и manager.
- Runtime Event Pipeline, Stack и Variables contracts.
- Встроенная CompuPhase AMX VM с 32-bit Pawn cell ABI.
- AMX API для загрузки bytecode, вызова main() и экспортированных public-функций.
- Debug hook, считающий обработанные OP_BREAK.

## Текущие ограничения

AMX VM API ещё не соединён с полноценным Local AMX Debug Runtime Adapter. Debug hook пока не предоставляет source mapping и не гарантирует остановку на UI breakpoint.

Пока не подтверждены как работающие:
- реальный Continue / Pause / Step;
- остановка по строке исходника;
- Variables и Call Stack из активного контекста VM;
- вычисление Watch expressions;
- отладка уже запущенного SA-MP server process.

## Проверка текущей версии

1. Откройте Pawn Debugger Panel.
2. Создайте Local AMX Debug Session.
3. Добавьте breakpoint и watch.
4. Убедитесь, что они сохраняются в snapshot.
5. Проверьте capabilities: неподключённые возможности должны оставаться выключенными.
6. Компиляцию PWN и создание AMX проверяйте отдельно через Compiler Panel.

Сохранённый breakpoint не является подтверждением реального останова VM.

## Следующие этапы

1. Local AMX Runtime Adapter с владением VM.
2. Безопасная загрузка AMX из активного проекта.
3. Ограничение времени и ресурсов исполнения.
4. Парсер AMX debug information (-d3) и Source Mapping.
5. Реальные runtime events и остановка на breakpoint.
6. Step semantics, stack и variables.
7. Отдельный SA-MP server debug bridge.
