import { get } from 'svelte/store';

import type { Connection, GraphNode } from '../domain/contracts';
import { uid } from '../domain/types';
import { project } from '../state/project';
import {
  currentView,
  selectedNodeIds,
  type GraphView
} from '../state/editor';
import {
  getActiveGraph,
  updateActiveGraph
} from './graph-context';
import { selectNodes } from './selection';

type VisualNodeClipboard = {
  view: GraphView;
  nodes: GraphNode[];
  connections: Connection[];
};

let visualNodeClipboard: VisualNodeClipboard | null = null;

/** Очищает Clipboard при переключении или сбросе проекта. */
export function clearVisualClipboard(): void {
  visualNodeClipboard = null;
}

export function copySelectedVisualNodes(): number {
  const view = get(currentView);
  const selectedIds = get(selectedNodeIds);

  if (selectedIds.size === 0) {
    return 0;
  }

  const graph = getActiveGraph(get(project), view);

  const nodes = graph.nodes
    .filter(
      (node) =>
        selectedIds.has(node.id) &&
        node.kind !== 'entry' &&
        !node.kind.startsWith('event_')
    )
    .map((node) => ({
      ...node,
      pins: node.pins.map((pin) => ({ ...pin })),
      pinValues: { ...(node.pinValues ?? {}) }
    }));

  if (nodes.length === 0) {
    visualNodeClipboard = null;
    return 0;
  }

  const copiedNodeIds = new Set(
    nodes.map((node) => node.id)
  );

  // Копируем только внутренние соединения выбранной группы.
  // Внешние соединения не должны оставлять ссылки на оригинальные узлы.
  const connections = graph.connections
    .filter(
      (connection) =>
        copiedNodeIds.has(connection.fromNode) &&
        copiedNodeIds.has(connection.toNode)
    )
    .map((connection) => ({ ...connection }));

  visualNodeClipboard = {
    view,
    nodes,
    connections
  };

  return nodes.length;
}

/**
 * Вставляет скопированные узлы в активный граф.
 *
 * number:
 *   Режим смещения для Duplicate (например, +36).
 *
 * { x, y }:
 *   Режим позиционирования Paste. Центр скопированной группы
 *   перемещается точно в указанную мировую координату Canvas.
 *
 * Все Node ID, Pin ID и Connection ID генерируются заново.
 */
export function pasteVisualNodes(
  target: number | { x: number; y: number } = 36
): number {
  const clipboard = visualNodeClipboard;

  if (!clipboard) {
    return 0;
  }

  const view = get(currentView);

  // Локальные ссылки нельзя переносить между разными Function Graph.
  if (clipboard.view !== view) {
    return 0;
  }

  if (clipboard.nodes.length === 0) {
    return 0;
  }

  // --------------------------------------------------------------------------
  // POSITIONING
  // --------------------------------------------------------------------------

  let offsetX: number;
  let offsetY: number;

  if (typeof target === 'number') {
    // Duplicate: сохраняем прежнее поведение Ctrl+D.
    offsetX = target;
    offsetY = target;
  } else {
    // Paste: центр группы устанавливаем в позицию курсора.
    const minX = Math.min(
      ...clipboard.nodes.map((node) => node.x)
    );

    const maxX = Math.max(
      ...clipboard.nodes.map((node) => node.x)
    );

    const minY = Math.min(
      ...clipboard.nodes.map((node) => node.y)
    );

    const maxY = Math.max(
      ...clipboard.nodes.map((node) => node.y)
    );

    const centerX = (minX + maxX) / 2;
    const centerY = (minY + maxY) / 2;

    offsetX = target.x - centerX;
    offsetY = target.y - centerY;
  }

  // --------------------------------------------------------------------------
  // NODE ID REMAPPING
  // --------------------------------------------------------------------------

  const nodeIdMap = new Map<string, string>();

  for (const node of clipboard.nodes) {
    nodeIdMap.set(node.id, uid('node'));
  }

  // --------------------------------------------------------------------------
  // PIN ID REMAPPING
  // --------------------------------------------------------------------------

  const pinIdMap = new Map<string, string>();

  for (const node of clipboard.nodes) {
    for (const pin of node.pins) {
      pinIdMap.set(pin.id, uid('pin'));
    }
  }

  // --------------------------------------------------------------------------
  // DUPLICATE NODES
  // --------------------------------------------------------------------------

  const pastedNodes: GraphNode[] = clipboard.nodes.map((node) => {
    const nextPins = node.pins.map((pin) => ({
      ...pin,
      id: pinIdMap.get(pin.id)!
    }));

    // Значения входов переносим на соответствующие новые Pin ID.
    const nextPinValues = Object.fromEntries(
      Object.entries(node.pinValues ?? {}).map(
        ([pinId, value]) => [
          pinIdMap.get(pinId) ?? pinId,
          value
        ]
      )
    );

    return {
      ...node,

      id: nodeIdMap.get(node.id)!,

      x: node.x + offsetX,
      y: node.y + offsetY,

      pins: nextPins,
      pinValues: nextPinValues
    };
  });

  // --------------------------------------------------------------------------
  // DUPLICATE INTERNAL CONNECTIONS
  // --------------------------------------------------------------------------

  const pastedConnections: Connection[] =
    clipboard.connections.flatMap((connection) => {
      const fromNode = nodeIdMap.get(connection.fromNode);
      const toNode = nodeIdMap.get(connection.toNode);

      const fromPin = pinIdMap.get(connection.fromPin);
      const toPin = pinIdMap.get(connection.toPin);

      if (!fromNode || !toNode || !fromPin || !toPin) {
        return [];
      }

      return [{
        id: uid('conn'),
        fromNode,
        fromPin,
        toNode,
        toPin
      }];
    });

  // --------------------------------------------------------------------------
  // COMMIT TO VISUAL PROJECT
  // --------------------------------------------------------------------------

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      ...pastedNodes
    ],

    connections: [
      ...connections,
      ...pastedConnections
    ]
  }));

  // После вставки выбираем только новые узлы.
  selectNodes(
    new Set(pastedNodes.map((node) => node.id))
  );

  return pastedNodes.length;
}

/**
 * Дублирует текущее выделение.
 *
 * Работает как Copy + Paste, но выполняется одной операцией
 * изменения VisualProject, поэтому Undo удаляет всю копию сразу.
 */
export function duplicateSelectedVisualNodes(
  offset = 36
): number {
  const copiedCount = copySelectedVisualNodes();

  if (copiedCount === 0) {
    return 0;
  }

  return pasteVisualNodes(offset);
}

/** Remove connection attached to a pin (Alt+LMB on pin) */
