import { writable } from 'svelte/store';

import type { PinType } from '../domain/contracts';

export type GraphView = 'event' | string;

/**
 * Текущая открытая вкладка графа.
 *
 * Это состояние редактора, а не часть сохранённого VisualProject.
 */
export const currentView = writable<GraphView>('event');

/**
 * UI selection.
 */
export const selectedNodeIds = writable<Set<string>>(new Set());

export const selectedVarId = writable<string | null>(null);

export const selectedFnId = writable<string | null>(null);

export const detailsFocus = writable<
  'node' | 'var' | 'fn' | null
>(null);

/**
 * Canvas camera.
 *
 * Camera state не должен попадать в Pawn Compiler IR.
 */
export const camera = writable({
  x: 0,
  y: 0,
  zoom: 1
});

/**
 * Текущее создаваемое соединение.
 */
export const linking = writable<{
  fromNode: string;
  fromPin: string;
  pinType: PinType;
  direction: 'input' | 'output';
  mouseX: number;
  mouseY: number;
} | null>(null);

// ============================================================================
// VISUAL NODE FOCUS REQUEST
// ============================================================================

export type VisualNodeFocusRequest = {
  graphId: string;
  nodeId: string;
  requestId: number;
};

/**
 * Запрос навигации к Visual Node.
 *
 * NodeGraph самостоятельно перемещает камеру после переключения графа.
 */
export const pendingVisualNodeFocus =
  writable<VisualNodeFocusRequest | null>(null);

let visualNodeFocusSequence = 0;

/**
 * Запрашивает центрирование графа на указанной ноде.
 */
export function requestVisualNodeFocus(
  graphId: string,
  nodeId: string
): void {
  visualNodeFocusSequence++;

  pendingVisualNodeFocus.set({
    graphId,
    nodeId,
    requestId: visualNodeFocusSequence
  });
}

/**
 * Удаляет только обработанный запрос.
 *
 * Это важно, если между созданием и обработкой появился новый запрос.
 */
export function clearPendingVisualNodeFocus(
  requestId?: number
): void {
  if (requestId === undefined) {
    pendingVisualNodeFocus.set(null);
    return;
  }

  pendingVisualNodeFocus.update((current) =>
    current?.requestId === requestId ? null : current
  );
}

/**
 * Сбрасывает состояние Canvas при открытии или создании другого VisualProject.
 * История и Clipboard очищаются отдельными владельцами состояния.
 */
export function resetVisualEditorState(): void {
  currentView.set('event');
  selectedNodeIds.set(new Set());
  selectedVarId.set(null);
  selectedFnId.set(null);
  detailsFocus.set(null);
  camera.set({ x: 0, y: 0, zoom: 1 });
  linking.set(null);
  clearPendingVisualNodeFocus();
  clearVisualBreakpoints();
}
