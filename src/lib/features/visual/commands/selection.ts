import { get } from 'svelte/store';

import type { GraphView } from '../state/editor';
import { project } from '../state/project';
import {
  currentView,
  resetNestedGraphPath,
  detailsFocus,
  requestVisualNodeFocus,
  selectedFnId,
  selectedNodeIds,
  selectedVarId
} from '../state/editor';

export function selectNodes(ids: Set<string>, additive = false) {
  if (additive) {
    const next = new Set(get(selectedNodeIds));
    for (const id of ids) {
      if (next.has(id)) next.delete(id);
      else next.add(id);
    }
    selectedNodeIds.set(next);
  } else {
    selectedNodeIds.set(ids);
  }
  if (ids.size > 0 || get(selectedNodeIds).size > 0) {
    detailsFocus.set('node');
    selectedVarId.set(null);
  }
}

/**
 * Открывает нужный Graph и выбирает Visual Node.
 *
 * graphId:
 * - eventGraph;
 * - function:<function_id>.
 *
 * Используется Compiler Diagnostics для навигации
 * от pawncc error к исходному Blueprint Node.
 */
export function focusVisualNode(
  graphId: string,
  nodeId: string
): boolean {
  const p = get(project);

  let targetView: GraphView | null = null;

  if (graphId === 'eventGraph') {
    targetView = 'event';
  } else if (graphId.startsWith('function:')) {
    targetView = graphId.slice('function:'.length);
  }

  if (!targetView) {
    return false;
  }

  const targetNodes =
    targetView === 'event'
      ? p.eventGraph.nodes
      : p.functions.find((fn) => fn.id === targetView)?.nodes;

  if (!targetNodes?.some((node) => node.id === nodeId)) {
    return false;
  }

  // Сначала переключаем Graph.
  currentView.set(targetView);
  resetNestedGraphPath();

  // Затем выбираем проблемный Node.
  selectedNodeIds.set(new Set([nodeId]));

  selectedVarId.set(null);
  detailsFocus.set('node');

  // NodeGraph центрирует камеру на этой ноде.
  requestVisualNodeFocus(graphId, nodeId);

  return true;
}

export function focusVariable(id: string) {
  selectedVarId.set(id);
  selectedFnId.set(null);
  selectedNodeIds.set(new Set());
  detailsFocus.set('var');
}

export function selectFunction(id: string) {
  selectedFnId.set(id);
  selectedVarId.set(null);
  selectedNodeIds.set(new Set());
  detailsFocus.set('fn');
}

export function focusFunction(id: string) {
  selectFunction(id);
  currentView.set(id);
  resetNestedGraphPath();
}

/**
 * Создаёт Blueprint Node из библиотеки шаблонов.
 *
 * Возвращает ID созданной ноды, чтобы другие операции
 * могли сразу подключить её к существующему пину.
 */
