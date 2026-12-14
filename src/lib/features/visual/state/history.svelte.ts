import { get, toStore } from 'svelte/store';

import type {
  VisualProject
} from '../domain/contracts';

import {
  project
} from './project.svelte';

import {
  clearVisualNodeDiagnostics
} from './diagnostics.svelte';

// ============================================================================
// HISTORY CONFIGURATION
// ============================================================================

/**
 * Максимальное количество доступных Undo операций.
 */
const MAX_VISUAL_HISTORY = 100;

// ============================================================================
// HISTORY STORAGE
// ============================================================================

/**
 * Предыдущие состояния Visual Project.
 *
 * История хранит снимки иммутабельных объектов проекта.
 */
const visualUndoStack: VisualProject[] = [];

/**
 * Снимки для Redo.
 */
const visualRedoStack: VisualProject[] = [];

/**
 * Текущее состояние флагов истории.
 */
let canUndoState = $state(false);

let canRedoState = $state(false);

/**
 * Совместимый интерфейс для UI.
 *
 * Источник состояния — Runes.
 */
export const canUndoVisual = toStore(
  () => canUndoState,
  (next: boolean) => {
    canUndoState = next;
  }
);

export const canRedoVisual = toStore(
  () => canRedoState,
  (next: boolean) => {
    canRedoState = next;
  }
);

// ============================================================================
// HISTORY INTERNAL STATE
// ============================================================================

let lastProjectSnapshot = get(project);

let applyingVisualHistory = false;

let visualTransactionDepth = 0;

let visualTransactionStart: VisualProject | null = null;

// ============================================================================
// HISTORY PUBLICATION
// ============================================================================

/**
 * Обновляет доступность Undo / Redo.
 */
function publishVisualHistory(): void {
  canUndoState = visualUndoStack.length > 0;

  canRedoState = visualRedoStack.length > 0;
}

/**
 * Добавляет предыдущую версию проекта в Undo.
 *
 * Ограничивает историю, чтобы она не разрасталась бесконечно.
 */
function pushVisualUndo(snapshot: VisualProject): void {
  visualUndoStack.push(snapshot);

  if (visualUndoStack.length > MAX_VISUAL_HISTORY) {
    visualUndoStack.shift();
  }
}

// ============================================================================
// PROJECT CHANGE OBSERVATION
// ============================================================================

/**
 * Центральная реакция на изменение VisualProject.
 *
 * Сохраняет предыдущую ревизию, очищает устаревшие
 * compiler diagnostics и обновляет Undo / Redo.
 */
project.subscribe((next) => {
  if (next === lastProjectSnapshot) {
    return;
  }

  const previous = lastProjectSnapshot;

  lastProjectSnapshot = next;

  // Старые compiler diagnostics больше не относятся
  // к актуальной версии графа.
  clearVisualNodeDiagnostics();

  // Undo / Redo сами изменяют проект.
  // Не записываем их повторно в историю.
  if (applyingVisualHistory) {
    publishVisualHistory();
    return;
  }

  // Все изменения внутри транзакции объединяются
  // в одну историю операции.
  if (visualTransactionDepth > 0) {
    return;
  }

  pushVisualUndo(previous);

  visualRedoStack.length = 0;

  publishVisualHistory();
});

// ============================================================================
// HISTORY TRANSACTIONS
// ============================================================================

/**
 * Начинает транзакцию редактирования.
 *
 * Несколько изменений проекта могут объединяться
 * в один Undo Step.
 */
export function beginVisualHistoryTransaction(): void {
  if (visualTransactionDepth === 0) {
    visualTransactionStart = lastProjectSnapshot;
  }

  visualTransactionDepth++;
}

/**
 * Завершает транзакцию редактирования.
 *
 * Только внешний уровень транзакции создаёт
 * запись в Undo History.
 */
export function endVisualHistoryTransaction(): void {
  if (visualTransactionDepth === 0) {
    return;
  }

  visualTransactionDepth--;

  if (visualTransactionDepth !== 0) {
    return;
  }

  const before = visualTransactionStart;

  visualTransactionStart = null;

  if (
    before &&
    before !== lastProjectSnapshot
  ) {
    pushVisualUndo(before);

    visualRedoStack.length = 0;
  }

  publishVisualHistory();
}

// ============================================================================
// HISTORY RESET
// ============================================================================

/**
 * Полностью сбрасывает Undo / Redo.
 *
 * Используется при загрузке другого Visual Project.
 */
function resetVisualHistory(): void {
  visualUndoStack.length = 0;

  visualRedoStack.length = 0;

  visualTransactionDepth = 0;

  visualTransactionStart = null;

  lastProjectSnapshot = get(project);

  publishVisualHistory();
}

// ============================================================================
// PROJECT REPLACEMENT
// ============================================================================

/**
 * Заменяет VisualProject без создания Undo Step.
 *
 * Используется для:
 * - загрузки проекта;
 * - сброса графа;
 * - восстановления сохранённого состояния.
 */
export function replaceProjectWithoutHistory(
  next: VisualProject
): void {
  applyingVisualHistory = true;

  try {
    project.set(next);
  } finally {
    applyingVisualHistory = false;
  }

  resetVisualHistory();
}

// ============================================================================
// UNDO
// ============================================================================

/**
 * Возвращает предыдущую ревизию Visual Project.
 */
export function undoVisual(): boolean {
  if (visualTransactionDepth > 0) {
    return false;
  }

  const snapshot = visualUndoStack.pop();

  if (!snapshot) {
    return false;
  }

  // Текущий проект становится доступным для Redo.
  visualRedoStack.push(get(project));

  applyingVisualHistory = true;

  try {
    project.set(snapshot);
  } finally {
    applyingVisualHistory = false;
  }

  lastProjectSnapshot = snapshot;

  publishVisualHistory();

  return true;
}

// ============================================================================
// REDO
// ============================================================================

/**
 * Повторяет отменённое изменение.
 */
export function redoVisual(): boolean {
  if (visualTransactionDepth > 0) {
    return false;
  }

  const snapshot = visualRedoStack.pop();

  if (!snapshot) {
    return false;
  }

  // Текущее состояние становится доступным для Undo.
  pushVisualUndo(get(project));

  applyingVisualHistory = true;

  try {
    project.set(snapshot);
  } finally {
    applyingVisualHistory = false;
  }

  lastProjectSnapshot = snapshot;

  publishVisualHistory();

  return true;
}