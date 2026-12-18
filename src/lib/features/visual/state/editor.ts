import { get, writable } from 'svelte/store';

import type { PinType } from '../domain/contracts';

export type GraphView = 'event' | string;

/**
 * Текущая открытая вкладка графа.
 *
 * Это состояние редактора, а не часть сохранённого VisualProject.
 */
export const currentView = writable<GraphView>('event');

/** Путь открытых Collapse to Nodes от корневого графа к текущему. */
export const nestedGraphPath = writable<string[]>([]);

export function openNestedGraph(nodeId: string): void {
  if (!nodeId.trim()) return;
  nestedGraphPath.update((path) => [...path, nodeId]);
}

export function navigateNestedGraph(depth: number): void {
  nestedGraphPath.update((path) => path.slice(0, Math.max(0, depth)));
}

export function resetNestedGraphPath(): void {
  nestedGraphPath.set([]);
}

/**
 * UI selection.
 */
export const selectedNodeIds = writable<Set<string>>(new Set());

// Точки останова адресуются парой Graph ID + Node ID и живут в состоянии редактора.
export const visualBreakpoints = writable<Set<string>>(new Set());

function breakpointKey(graphId: string, nodeId: string): string {
  return JSON.stringify([graphId, nodeId]);
}

export function hasVisualBreakpoint(graphId: string, nodeId: string): boolean {
  return get(visualBreakpoints).has(breakpointKey(graphId, nodeId));
}

export function addVisualBreakpoint(graphId: string, nodeId: string): boolean {
  if (!graphId.trim() || !nodeId.trim()) return false;
  const key = breakpointKey(graphId, nodeId);
  let added = false;
  visualBreakpoints.update((current) => {
    if (current.has(key)) return current;
    const next = new Set(current);
    next.add(key);
    added = true;
    return next;
  });
  return added;
}

export function toggleVisualBreakpoint(graphId: string, nodeId: string): boolean {
  if (!graphId.trim() || !nodeId.trim()) return false;
  const key = breakpointKey(graphId, nodeId);
  let enabled = false;
  visualBreakpoints.update((current) => {
    const next = new Set(current);
    if (next.has(key)) {
      next.delete(key);
    } else {
      next.add(key);
      enabled = true;
    }
    return next;
  });
  return enabled;
}

export function clearVisualBreakpoints(): void {
  visualBreakpoints.set(new Set());
}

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
  resetNestedGraphPath();
  selectedNodeIds.set(new Set());
  selectedVarId.set(null);
  selectedFnId.set(null);
  detailsFocus.set(null);
  camera.set({ x: 0, y: 0, zoom: 1 });
  linking.set(null);
  clearPendingVisualNodeFocus();
  clearVisualBreakpoints();
}
