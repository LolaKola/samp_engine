// ============================================================================
// VISUAL EDITOR — COMPATIBLE APPLICATION FACADE
// ============================================================================

import { get } from 'svelte/store';

import {
  type VisualProject,
  type GraphNode,
  type Connection,
  type GraphVariable,
  type GraphFunction,
  type Pin,
  type PinType,
  uid,
  createEmptyProject,
  createFunctionEntryNodes,
  makeExecPin,
  makeDataPin,
  canConnect,
  NODE_LIBRARY,
  defaultValueFor,
  PIN_COLORS
} from '$lib/features/visual/domain/types';

// ----------------------------------------------------------------------------
// LEGACY TYPESCRIPT PREVIEW ONLY
// ----------------------------------------------------------------------------

// codegen.ts не является production-генератором.
//
// Используется исключительно для старого preview / parity.
import {
  generatePawnCode as genPawn
} from './codegen';

// ----------------------------------------------------------------------------
// RUST VISUAL COMPILER
// ----------------------------------------------------------------------------

// Единственный основной генератор Pawn.
import {
  generatePawnWithSourceMap as generateRustPawnSource
} from '$lib/features/visual';

// ----------------------------------------------------------------------------
// GENERATED SOURCE CONTRACT
// ----------------------------------------------------------------------------

import type {
  PawnGeneratedSource
} from '$lib/features/visual';

// ----------------------------------------------------------------------------
// PROJECT STATE
// ----------------------------------------------------------------------------

import {
  project
} from '$lib/features/visual/state/project.svelte';

// ----------------------------------------------------------------------------
// HISTORY STATE
// ----------------------------------------------------------------------------

import {
  canUndoVisual,
  canRedoVisual,
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  undoVisual,
  redoVisual,
  replaceProjectWithoutHistory
} from '$lib/features/visual/state/history.svelte';

// ----------------------------------------------------------------------------
// EDITOR STATE
// ----------------------------------------------------------------------------

import {
  currentView,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking,
  requestVisualNodeFocus,
  clearPendingVisualNodeFocus,
  type GraphView
} from './editor-state';

// ============================================================================
// PUBLIC COMPATIBILITY EXPORTS
// ============================================================================

export {
  project,
  canUndoVisual,
  canRedoVisual,
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  undoVisual,
  redoVisual
};

export {
  currentView,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking
};

export type {
  GraphView
};

// ============================================================================
// BLUEPRINT NODE CLIPBOARD
// ============================================================================

/**
 * Внутренний буфер скопированных Blueprint Nodes.
 *
 * Сохраняет принадлежность исходному Graph.
 *
 * Это защищает от случайного переноса ссылок
 * на Local Variables из другой Function Graph.
 */
type VisualNodeClipboard = {
  view: GraphView;

  nodes: GraphNode[];

  connections: Connection[];
};

let visualNodeClipboard: VisualNodeClipboard | null = null;

// ============================================================================
// VISUAL EDITOR RESET
// ============================================================================

/**
 * Сбрасывает исключительно временное состояние интерфейса.
 *
 * Не изменяет сохранённый VisualProject.
 */
function resetVisualEditorState(): void {
  // Clipboard не переносится между проектами.
  visualNodeClipboard = null;

  // Возвращаемся к Event Graph.
  currentView.set('event');

  // Сбрасываем выделение.
  selectedNodeIds.set(new Set());

  selectedVarId.set(null);

  selectedFnId.set(null);

  // Сбрасываем Details Panel.
  detailsFocus.set(null);

  // Восстанавливаем начальную камеру.
  camera.set({
    x: 0,
    y: 0,
    zoom: 1
  });

  // Отменяем незавершённое соединение Pins.
  linking.set(null);

  // Отменяем переход к предыдущему Node.
  clearPendingVisualNodeFocus();
}

// ============================================================================
// VISUAL PROJECT RESET
// ============================================================================

/**
 * Создаёт новый Visual Project.
 *
 * Новая версия проекта не должна попадать в Undo History
 * предыдущего проекта.
 */
export function resetVisualProject(
  name = 'My Gamemode'
): void {
  replaceProjectWithoutHistory(
    createEmptyProject(name)
  );

  resetVisualEditorState();
}