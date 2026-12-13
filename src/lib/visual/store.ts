import { writable, get } from 'svelte/store';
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
} from './types';
import { generatePawnCode as genPawn } from './codegen';

import {
  generatePawnWithSourceMap as generateRustPawnSource
} from './api';

import type { PawnGeneratedSource } from './contracts';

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

import { visualNodeDiagnostics } from './diagnostics';

export {
  currentView,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking
} from './editor-state';

export type { GraphView } from './editor-state';

export const project = writable<VisualProject>(createEmptyProject('My Gamemode'));
const MAX_VISUAL_HISTORY = 100;

const visualUndoStack: VisualProject[] = [];
const visualRedoStack: VisualProject[] = [];

export const canUndoVisual = writable(false);
export const canRedoVisual = writable(false);

let lastProjectSnapshot = get(project);
let applyingVisualHistory = false;

let visualTransactionDepth = 0;
let visualTransactionStart: VisualProject | null = null;

// ============================================================================
// BLUEPRINT NODE CLIPBOARD
// ============================================================================

/**
 * Внутренний буфер узлов.
 *
 * Сохраняет принадлежность исходному графу, чтобы случайно
 * не вставлять ссылки на локальные переменные другого Function Graph.
 */
type VisualNodeClipboard = {
  view: GraphView;
  nodes: GraphNode[];
  connections: Connection[];
};

let visualNodeClipboard: VisualNodeClipboard | null = null;

function publishVisualHistory() {
  canUndoVisual.set(visualUndoStack.length > 0);
  canRedoVisual.set(visualRedoStack.length > 0);
}

function pushVisualUndo(snapshot: VisualProject) {
  visualUndoStack.push(snapshot);

  if (visualUndoStack.length > MAX_VISUAL_HISTORY) {
    visualUndoStack.shift();
  }
}

project.subscribe((next) => {
  if (next === lastProjectSnapshot) return;

  const previous = lastProjectSnapshot;
  lastProjectSnapshot = next;

  // Compiler diagnostics относятся к предыдущей версии Graph.
  visualNodeDiagnostics.set([]);

  if (applyingVisualHistory) {
    publishVisualHistory();
    return;
  }

  if (visualTransactionDepth > 0) {
    return;
  }

  pushVisualUndo(previous);
  visualRedoStack.length = 0;

  publishVisualHistory();
});

export function beginVisualHistoryTransaction() {
  if (visualTransactionDepth === 0) {
    visualTransactionStart = lastProjectSnapshot;
  }

  visualTransactionDepth++;
}

export function endVisualHistoryTransaction() {
  if (visualTransactionDepth === 0) return;

  visualTransactionDepth--;

  if (visualTransactionDepth !== 0) return;

  const before = visualTransactionStart;
  visualTransactionStart = null;

  if (before && before !== lastProjectSnapshot) {
    pushVisualUndo(before);
    visualRedoStack.length = 0;
  }

  publishVisualHistory();
}

function resetVisualHistory() {
  visualUndoStack.length = 0;
  visualRedoStack.length = 0;

  visualTransactionDepth = 0;
  visualTransactionStart = null;

  lastProjectSnapshot = get(project);

  publishVisualHistory();
}

function replaceProjectWithoutHistory(next: VisualProject) {
  applyingVisualHistory = true;
  project.set(next);
  applyingVisualHistory = false;

  resetVisualHistory();
}

export function undoVisual(): boolean {
  if (visualTransactionDepth > 0) return false;

  const snapshot = visualUndoStack.pop();

  if (!snapshot) return false;

  visualRedoStack.push(get(project));

  applyingVisualHistory = true;
  project.set(snapshot);
  applyingVisualHistory = false;

  lastProjectSnapshot = snapshot;
  publishVisualHistory();

  return true;
}

export function redoVisual(): boolean {
  if (visualTransactionDepth > 0) return false;

  const snapshot = visualRedoStack.pop();

  if (!snapshot) return false;

  pushVisualUndo(get(project));

  applyingVisualHistory = true;
  project.set(snapshot);
  applyingVisualHistory = false;

  lastProjectSnapshot = snapshot;
  publishVisualHistory();

  return true;
}

function resetVisualEditorState() {
  // Буфер старого проекта не должен переноситься в новый Blueprint.
  visualNodeClipboard = null;
  currentView.set('event');
  selectedNodeIds.set(new Set());
  selectedVarId.set(null);
  selectedFnId.set(null);
  detailsFocus.set(null);
  camera.set({ x: 0, y: 0, zoom: 1 });
  linking.set(null);

  clearPendingVisualNodeFocus();
}

export function resetVisualProject(name = 'My Gamemode') {
  replaceProjectWithoutHistory(createEmptyProject(name));
  resetVisualEditorState();
}

export function getActiveGraph(p: VisualProject, view: GraphView) {
  if (view === 'event') return p.eventGraph;
  const fn = p.functions.find((f) => f.id === view);
  return fn ? { nodes: fn.nodes, connections: fn.connections } : p.eventGraph;
}

export function updateActiveGraph(
  updater: (nodes: GraphNode[], connections: Connection[]) => {
    nodes: GraphNode[];
    connections: Connection[];
  }
) {
  const view = get(currentView);
  project.update((p) => {
    if (view === 'event') {
      const next = updater(p.eventGraph.nodes, p.eventGraph.connections);
      return { ...p, eventGraph: next };
    }
    return {
      ...p,
      functions: p.functions.map((f) => {
        if (f.id !== view) return f;
        const next = updater(f.nodes, f.connections);
        return { ...f, nodes: next.nodes, connections: next.connections };
      })
    };
  });
}

// ============================================================================
// VISUAL GRAPH INTEGRITY
// ============================================================================

type VisualGraphState = {
  nodes: GraphNode[];
  connections: Connection[];
};

/**
 * Удаляет соединения, которые больше не соответствуют графу.
 *
 * Проверяет:
 * - существование обоих узлов;
 * - существование обоих пинов;
 * - отсутствие соединения узла с самим собой;
 * - направление output -> input;
 * - совпадение типов пинов;
 * - только одно соединение на входной пин.
 *
 * Используем после операций, которые могут изменить структуру узлов.
 */
function pruneGraphConnections(
  graph: VisualGraphState
): VisualGraphState {
  const nodesById = new Map(
    graph.nodes.map((node) => [node.id, node])
  );

  const connectedInputs = new Map<string, Set<string>>();

  const connections = graph.connections.filter((connection) => {
    if (connection.fromNode === connection.toNode) {
      return false;
    }

    const sourceNode = nodesById.get(connection.fromNode);
    const targetNode = nodesById.get(connection.toNode);

    if (!sourceNode || !targetNode) {
      return false;
    }

    const sourcePin = sourceNode.pins.find(
      (pin) => pin.id === connection.fromPin
    );

    const targetPin = targetNode.pins.find(
      (pin) => pin.id === connection.toPin
    );

    if (!sourcePin || !targetPin) {
      return false;
    }

    if (
      sourcePin.direction !== 'output' ||
      targetPin.direction !== 'input'
    ) {
      return false;
    }

    if (sourcePin.type !== targetPin.type) {
      return false;
    }

    let targetPins = connectedInputs.get(connection.toNode);

    if (!targetPins) {
      targetPins = new Set<string>();
      connectedInputs.set(connection.toNode, targetPins);
    }

    if (targetPins.has(connection.toPin)) {
      return false;
    }

    targetPins.add(connection.toPin);

    return true;
  });

  return {
    ...graph,
    connections
  };
}

/**
 * Удаляет узлы по условию вместе со всеми связанными соединениями.
 */
function removeGraphNodes(
  graph: VisualGraphState,
  predicate: (node: GraphNode) => boolean
): {
  graph: VisualGraphState;
  removedNodeIds: Set<string>;
} {
  const removedNodeIds = new Set(
    graph.nodes
      .filter(predicate)
      .map((node) => node.id)
  );

  if (removedNodeIds.size === 0) {
    return {
      graph,
      removedNodeIds
    };
  }

  const nextGraph = pruneGraphConnections({
    nodes: graph.nodes.filter(
      (node) => !removedNodeIds.has(node.id)
    ),
    connections: graph.connections.filter(
      (connection) =>
        !removedNodeIds.has(connection.fromNode) &&
        !removedNodeIds.has(connection.toNode)
    )
  });

  return {
    graph: nextGraph,
    removedNodeIds
  };
}

/**
 * Сохраняет значения только для существующих пинов узла.
 */
function withReconciledPins(
  node: GraphNode,
  pins: Pin[]
): GraphNode {
  if (!node.pinValues) {
    return {
      ...node,
      pins
    };
  }

  const validPinIds = new Set(
    pins.map((pin) => pin.id)
  );

  const pinValues = Object.fromEntries(
    Object.entries(node.pinValues).filter(
      ([pinId]) => validPinIds.has(pinId)
    )
  );

  return {
    ...node,
    pins,
    pinValues
  };
}

/**
 * Сопоставляет старые пины узла с пинами интерфейса функции.
 *
 * Важно:
 * ID узловых пинов не совпадают с ID интерфейсных пинов функции.
 * Поэтому связь восстанавливается через соответствие:
 *
 * previousSignature[index] -> existingNodePins[index]
 *
 * После переименования или изменения типа ID существующего
 * узлового пина сохраняется, а его соединения остаются рабочими.
 *
 * При удалении параметра соответствующий пин исчезает.
 * При добавлении нового параметра создаётся новый ID.
 */
function reconcileSignaturePins(
  node: GraphNode,
  previousSignature: Pin[],
  nextSignature: Pin[],
  direction: Pin['direction'],
  executionPin: Pin
): Pin[] {
  const previousNodePins = node.pins.filter(
    (pin) =>
      pin !== executionPin &&
      pin.direction === direction
  );

  const previousPinsBySignatureId = new Map<string, Pin>();

  previousSignature.forEach((signaturePin, index) => {
    const nodePin = previousNodePins[index];

    if (nodePin) {
      previousPinsBySignatureId.set(
        signaturePin.id,
        nodePin
      );
    }
  });

  return nextSignature.map((signaturePin) => {
    const previousNodePin = previousPinsBySignatureId.get(
      signaturePin.id
    );

    return {
      id: previousNodePin?.id ?? uid('pin'),
      name: signaturePin.name,
      type: signaturePin.type,
      direction
    };
  });
}

/**
 * Обновляет Entry node функции.
 */
function syncFunctionEntryNode(
  node: GraphNode,
  previousFunction: GraphFunction,
  nextFunction: GraphFunction
): GraphNode {
  const executionPin =
    node.pins.find(
      (pin) =>
        pin.type === 'exec' &&
        pin.direction === 'output'
    ) ?? makeExecPin('output', 'Then');

  const dataPins = reconcileSignaturePins(
    node,
    previousFunction.inputs,
    nextFunction.inputs,
    'output',
    executionPin
  );

  return withReconciledPins(
    {
      ...node,
      title: nextFunction.name,
      subtitle: 'Entry'
    },
    [
      executionPin,
      ...dataPins
    ]
  );
}

/**
 * Обновляет Return node функции.
 */
function syncFunctionReturnNode(
  node: GraphNode,
  previousFunction: GraphFunction,
  nextFunction: GraphFunction
): GraphNode {
  const executionPin =
    node.pins.find(
      (pin) =>
        pin.type === 'exec' &&
        pin.direction === 'input'
    ) ?? makeExecPin('input', 'In');

  const dataPins = reconcileSignaturePins(
    node,
    previousFunction.outputs,
    nextFunction.outputs,
    'input',
    executionPin
  );

  return withReconciledPins(
    {
      ...node,
      title: 'Return',
      subtitle: nextFunction.name
    },
    [
      executionPin,
      ...dataPins
    ]
  );
}

/**
 * Обновляет Call node, ссылающийся на функцию.
 */
function syncFunctionCallNode(
  node: GraphNode,
  previousFunction: GraphFunction,
  nextFunction: GraphFunction
): GraphNode {
  const inputExecutionPin =
    node.pins.find(
      (pin) =>
        pin.type === 'exec' &&
        pin.direction === 'input'
    ) ?? makeExecPin('input', 'In');

  const outputExecutionPin =
    node.pins.find(
      (pin) =>
        pin.type === 'exec' &&
        pin.direction === 'output'
    ) ?? makeExecPin('output', 'Then');

  const inputPins = reconcileSignaturePins(
    node,
    previousFunction.inputs,
    nextFunction.inputs,
    'input',
    inputExecutionPin
  );

  const outputPins = reconcileSignaturePins(
    node,
    previousFunction.outputs,
    nextFunction.outputs,
    'output',
    outputExecutionPin
  );

  return withReconciledPins(
    {
      ...node,
      title: nextFunction.name,
      subtitle: 'Function'
    },
    [
      inputExecutionPin,
      ...inputPins,
      outputExecutionPin,
      ...outputPins
    ]
  );
}

/**
 * Синхронизирует все ссылки на изменённую функцию в одном графе.
 *
 * definitionGraph означает, что граф принадлежит изменяемой функции.
 * Только в нём обновляются Entry и Return.
 *
 * Call nodes обновляются во всех графах, включая Event Graph
 * и графы остальных функций.
 */
function syncFunctionNodesInGraph(
  graph: VisualGraphState,
  previousFunction: GraphFunction,
  nextFunction: GraphFunction,
  definitionGraph: boolean
): VisualGraphState {
  const nodes = graph.nodes.map((node) => {
    if (definitionGraph && node.kind === 'entry') {
      return syncFunctionEntryNode(
        node,
        previousFunction,
        nextFunction
      );
    }

    if (definitionGraph && node.kind === 'return') {
      return syncFunctionReturnNode(
        node,
        previousFunction,
        nextFunction
      );
    }

    if (
      node.kind === 'call' &&
      node.functionId === previousFunction.id
    ) {
      return syncFunctionCallNode(
        node,
        previousFunction,
        nextFunction
      );
    }

    return node;
  });

  return pruneGraphConnections({
    nodes,
    connections: graph.connections
  });
}

/**
 * Синхронизирует var_get / var_set со свежим описанием переменной.
 */
function syncVariableNodesInGraph(
  graph: VisualGraphState,
  variable: GraphVariable,
  resetDefaultValue: boolean
): VisualGraphState {
  const dataType: PinType =
    variable.type === 'exec'
      ? 'integer'
      : variable.type;

  const nodes = graph.nodes.map((node) => {
    if (
      node.varId !== variable.id ||
      (node.kind !== 'var_get' && node.kind !== 'var_set')
    ) {
      return node;
    }

    const direction: Pin['direction'] =
      node.kind === 'var_get'
        ? 'output'
        : 'input';

    const pinIndex = node.pins.findIndex(
      (pin) =>
        pin.direction === direction &&
        pin.type !== 'exec'
    );

    if (pinIndex === -1) {
      return {
        ...node,
        subtitle: variable.name
      };
    }

    const previousPin = node.pins[pinIndex];

    const nextPin: Pin = {
      ...previousPin,
      name: variable.name,
      type: dataType
    };

    const pins = [...node.pins];
    pins[pinIndex] = nextPin;

    let pinValues = node.pinValues;

    // Если тип переменной изменился, старое значение может
    // не соответствовать новому типу. Сбрасываем default value
    // только у Set node и только у соответствующего пина.
    if (
      resetDefaultValue &&
      node.kind === 'var_set'
    ) {
      pinValues = {
        ...(pinValues ?? {}),
        [nextPin.id]: defaultValueFor(dataType)
      };
    }

    return {
      ...node,
      subtitle: variable.name,
      pins,
      ...(pinValues ? { pinValues } : {})
    };
  });

  return pruneGraphConnections({
    nodes,
    connections: graph.connections
  });
}

/**
 * Убирает ссылки на узлы, удалённые из текущего выделения.
 */
function removeDeletedNodesFromSelection(
  removedNodeIds: Set<string>
) {
  if (removedNodeIds.size === 0) {
    return;
  }

  selectedNodeIds.update((current) => {
    const next = new Set(current);

    for (const id of removedNodeIds) {
      next.delete(id);
    }

    return next;
  });

  if (
    get(selectedNodeIds).size === 0 &&
    get(detailsFocus) === 'node'
  ) {
    detailsFocus.set(null);
  }
}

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
}

export function addNodeFromTemplate(kind: string, x: number, y: number) {
  const tpl = NODE_LIBRARY.find((t) => t.kind === kind);
  if (!tpl) return;

  let pins = tpl.pins();
  let title = tpl.title;
  let subtitle = tpl.subtitle;

  // Return node picks up current function outputs
  if (kind === 'return') {
    const p = get(project);
    const view = get(currentView);
    const fn = view !== 'event' ? p.functions.find((f) => f.id === view) : undefined;
    pins = [
      makeExecPin('input', 'In'),
      ...(fn?.outputs.map((op) => makeDataPin('input', op.type, op.name)) ?? [])
    ];
    subtitle = fn?.name;
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: tpl.kind,
    title,
    subtitle,
    x,
    y,
    pins,
    pinValues: {}
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addVariableGet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  // UE5-style pure Get node: compact, title Get, subtitle var name
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_get',
    title: 'Get',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [makeDataPin('output', t, v.name)]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addVariableSet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_set',
    title: 'Set',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [
      makeExecPin('input', 'In'),
      makeDataPin('input', t, v.name),
      makeExecPin('output', 'Then')
    ]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addFunctionCall(fnId: string, x: number, y: number) {
  const p = get(project);
  const fn = p.functions.find((f) => f.id === fnId);
  if (!fn) return;
  const pins: Pin[] = [
    makeExecPin('input', 'In'),
    ...fn.inputs.map((ip) => makeDataPin('input', ip.type, ip.name)),
    makeExecPin('output', 'Then'),
    ...fn.outputs.map((op) => makeDataPin('output', op.type, op.name))
  ];
  const node: GraphNode = {
    id: uid('node'),
    kind: 'call',
    title: fn.name,
    subtitle: 'Function',
    x,
    y,
    functionId: fn.id,
    pins
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

/**
 * Применяет рассчитанные координаты к активному Visual Graph.
 *
 * Важно:
 * - меняются исключительно координаты x/y;
 * - Node ID остаются прежними;
 * - Pin ID остаются прежними;
 * - Connection ID и связи не изменяются;
 * - все перемещения записываются одним изменением проекта;
 * - автоматическая раскладка поддерживает Undo/Redo.
 *
 * Возвращает количество реально перемещённых узлов.
 */
export function applyActiveGraphLayout(
  positions: ReadonlyMap<
    string,
    {
      x: number;
      y: number;
    }
  >
): number {
  if (positions.size === 0) {
    return 0;
  }

  const view = get(currentView);

  const activeGraph = getActiveGraph(
    get(project),
    view
  );

  let movedCount = 0;

  const nextNodes = activeGraph.nodes.map((node) => {
    const position = positions.get(node.id);

    if (
      !position ||
      !Number.isFinite(position.x) ||
      !Number.isFinite(position.y)
    ) {
      return node;
    }

    const nextX = Math.round(position.x);
    const nextY = Math.round(position.y);

    if (
      node.x === nextX &&
      node.y === nextY
    ) {
      return node;
    }

    movedCount++;

    return {
      ...node,
      x: nextX,
      y: nextY
    };
  });

  // Не создаём запись Undo, если расположение уже совпадает.
  if (movedCount === 0) {
    return 0;
  }

  // Один project.update — одна операция Undo.
  updateActiveGraph(() => ({
    nodes: nextNodes,
    connections: activeGraph.connections
  }));

  return movedCount;
}

export function moveNodes(ids: Set<string>, dx: number, dy: number) {
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((n) =>
      ids.has(n.id) ? { ...n, x: n.x + dx, y: n.y + dy } : n
    ),
    connections
  }));
}

export function deleteSelected() {
  const ids = get(selectedNodeIds);
  if (ids.size === 0) return;
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.filter((n) => !ids.has(n.id)),
    connections: connections.filter(
      (c) => !ids.has(c.fromNode) && !ids.has(c.toNode)
    )
  }));
  selectedNodeIds.set(new Set());
}

// ============================================================================
// BLUEPRINT NODE CLIPBOARD OPERATIONS
// ============================================================================

/**
 * Копирует выделенные узлы активного графа.
 *
 * Сохраняются:
 * - параметры и координаты узлов;
 * - типы и направления пинов;
 * - значения входных пинов;
 * - соединения между скопированными узлами.
 *
 * Entry и Event Nodes не копируются:
 * они являются структурными точками входа графов, и их
 * дублирование может создать повторные определения Pawn callbacks.
 */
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
export function disconnectPin(nodeId: string, pinId: string) {
  updateActiveGraph((nodes, connections) => ({
    nodes,
    connections: connections.filter(
      (c) =>
        !(
          (c.fromNode === nodeId && c.fromPin === pinId) ||
          (c.toNode === nodeId && c.toPin === pinId)
        )
    )
  }));
}

export function tryConnect(
  fromNode: string,
  fromPin: string,
  toNode: string,
  toPin: string
) {
  if (fromNode === toNode) return false;
  const view = get(currentView);
  const p = get(project);
  const graph = getActiveGraph(p, view);
  const a = graph.nodes.find((n) => n.id === fromNode);
  const b = graph.nodes.find((n) => n.id === toNode);
  if (!a || !b) return false;
  const pinA = a.pins.find((x) => x.id === fromPin);
  const pinB = b.pins.find((x) => x.id === toPin);
  if (!pinA || !pinB) return false;
  if (pinA.direction === pinB.direction) return false;
  if (!canConnect(pinA.type, pinB.type)) return false;

  let fn = fromNode,
    fp = fromPin,
    tn = toNode,
    tp = toPin;
  if (pinA.direction === 'input') {
    fn = toNode;
    fp = toPin;
    tn = fromNode;
    tp = fromPin;
  }

  updateActiveGraph((nodes, connections) => ({
    nodes,
    connections: [
      ...connections.filter((c) => !(c.toNode === tn && c.toPin === tp)),
      { id: uid('conn'), fromNode: fn, fromPin: fp, toNode: tn, toPin: tp }
    ]
  }));
  return true;
}

// ============================================================================
// BLUEPRINT NODE GRAPH ASSISTANT TOOLS
// ============================================================================

/**
 * Возвращает типы узлов, которые можно безопасно вставить
 * непосредственно в существующее соединение.
 *
 * Условия:
 * - соединение существует;
 * - исходный пин является output;
 * - целевой пин является input;
 * - типы соединения совпадают;
 * - шаблон содержит совместимые input и output пины.
 *
 * Node Event и другие структурные узлы без входного или
 * выходного пина автоматически исключаются.
 */
export function getInsertableNodeKinds(
  connectionId: string
): string[] {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const connection = graph.connections.find(
    (item) => item.id === connectionId
  );

  if (!connection) {
    return [];
  }

  const sourceNode = graph.nodes.find(
    (node) => node.id === connection.fromNode
  );

  const targetNode = graph.nodes.find(
    (node) => node.id === connection.toNode
  );

  if (!sourceNode || !targetNode) {
    return [];
  }

  const sourcePin = sourceNode.pins.find(
    (pin) => pin.id === connection.fromPin
  );

  const targetPin = targetNode.pins.find(
    (pin) => pin.id === connection.toPin
  );

  if (
    !sourcePin ||
    !targetPin ||
    sourcePin.direction !== 'output' ||
    targetPin.direction !== 'input' ||
    sourcePin.type !== targetPin.type
  ) {
    return [];
  }

  const connectionType = sourcePin.type;

  return NODE_LIBRARY
    .filter((template) => {
      const pins = template.pins();

      const hasInput = pins.some(
        (pin) =>
          pin.direction === 'input' &&
          pin.type === connectionType
      );

      const hasOutput = pins.some(
        (pin) =>
          pin.direction === 'output' &&
          pin.type === connectionType
      );

      return hasInput && hasOutput;
    })
    .map((template) => template.kind);
}

/**
 * Вставляет новый Node непосредственно в существующий Wire.
 *
 * Было:
 *
 * Source.Output ───────────────── Target.Input
 *
 * Станет:
 *
 * Source.Output ── Node.Input
 *                  Node.Output ── Target.Input
 *
 * Существующий Connection ID сохраняется на первой части
 * соединения. Для второй части создаётся новый ID.
 *
 * Все Node ID и Pin ID нового узла генерируются отдельно.
 */
export function insertNodeIntoConnection(
  connectionId: string,
  kind: string,
  worldX: number,
  worldY: number
): string | null {
  if (
    !Number.isFinite(worldX) ||
    !Number.isFinite(worldY)
  ) {
    return null;
  }

  const view = get(currentView);

  const graph = getActiveGraph(
    get(project),
    view
  );

  const connection = graph.connections.find(
    (item) => item.id === connectionId
  );

  if (!connection) {
    return null;
  }

  const sourceNode = graph.nodes.find(
    (node) => node.id === connection.fromNode
  );

  const targetNode = graph.nodes.find(
    (node) => node.id === connection.toNode
  );

  if (!sourceNode || !targetNode) {
    return null;
  }

  const sourcePin = sourceNode.pins.find(
    (pin) => pin.id === connection.fromPin
  );

  const targetPin = targetNode.pins.find(
    (pin) => pin.id === connection.toPin
  );

  if (
    !sourcePin ||
    !targetPin ||
    sourcePin.direction !== 'output' ||
    targetPin.direction !== 'input' ||
    sourcePin.type !== targetPin.type
  ) {
    return null;
  }

  const template = NODE_LIBRARY.find(
    (item) => item.kind === kind
  );

  if (!template) {
    return null;
  }

  // Создаём новые пины только после выбора подходящего шаблона.
  const pins = template.pins();

  const bridgeInput = pins.find(
    (pin) =>
      pin.direction === 'input' &&
      pin.type === sourcePin.type
  );

  const bridgeOutput = pins.find(
    (pin) =>
      pin.direction === 'output' &&
      pin.type === targetPin.type
  );

  if (!bridgeInput || !bridgeOutput) {
    return null;
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: template.kind,
    title: template.title,
    subtitle: template.subtitle,

    // Позиционируем центр новой Node около места,
    // на котором пользователь открыл контекстное меню Wire.
    x: Math.round(worldX - 100),
    y: Math.round(worldY - 40),

    pins,
    pinValues: {}
  };

  // Первая часть сохраняет исходный Connection ID.
  const upstreamConnection: Connection = {
    ...connection,

    toNode: node.id,
    toPin: bridgeInput.id
  };

  // Вторая часть получает новый идентификатор.
  const downstreamConnection: Connection = {
    id: uid('conn'),

    fromNode: node.id,
    fromPin: bridgeOutput.id,

    toNode: connection.toNode,
    toPin: connection.toPin
  };

  // Выполняем всю операцию одним обновлением проекта.
  // Undo удалит новый узел и восстановит исходный Wire.
  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],

    connections: connections.flatMap((item) => {
      if (item.id !== connectionId) {
        return [item];
      }

      return [
        upstreamConnection,
        downstreamConnection
      ];
    })
  }));

  selectNodes(new Set([node.id]));

  return node.id;
}

/**
 * Удаляет конкретное соединение по его ID.
 *
 * В отличие от disconnectPin(), эта операция не удаляет
 * остальные соединения, подключённые к соседним пинам.
 */
export function deleteConnectionById(
  connectionId: string
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  if (
    !graph.connections.some(
      (connection) => connection.id === connectionId
    )
  ) {
    return false;
  }

  updateActiveGraph((nodes, connections) => ({
    nodes,

    connections: connections.filter(
      (connection) => connection.id !== connectionId
    )
  }));

  return true;
}

/**
 * Переподключает один конец существующего Wire.
 *
 * source:
 *   Выбирается новый output pin.
 *
 * target:
 *   Выбирается новый input pin.
 *
 * ID самого соединения сохраняется.
 *
 * Переподключение к занятому input pin запрещено:
 * существующее соединение другого узла не удаляется автоматически.
 */
export function reconnectConnectionEndpoint(
  connectionId: string,
  endpoint: 'source' | 'target',
  nodeId: string,
  pinId: string
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const connection = graph.connections.find(
    (item) => item.id === connectionId
  );

  if (!connection) {
    return false;
  }

  const selectedNode = graph.nodes.find(
    (node) => node.id === nodeId
  );

  if (!selectedNode) {
    return false;
  }

  const selectedPin = selectedNode.pins.find(
    (pin) => pin.id === pinId
  );

  if (!selectedPin) {
    return false;
  }

  const sourceNodeId =
    endpoint === 'source'
      ? nodeId
      : connection.fromNode;

  const targetNodeId =
    endpoint === 'target'
      ? nodeId
      : connection.toNode;

  // Соединение узла с самим собой запрещено.
  if (sourceNodeId === targetNodeId) {
    return false;
  }

  if (endpoint === 'source') {
    if (
      selectedPin.direction !== 'output' ||
      selectedPin.type !== (
        graph.nodes
          .find((node) => node.id === connection.toNode)
          ?.pins.find((pin) => pin.id === connection.toPin)
          ?.type
      )
    ) {
      return false;
    }

    // Не создаём дублирующийся Wire.
    const duplicateExists = graph.connections.some(
      (item) =>
        item.id !== connectionId &&
        item.fromNode === nodeId &&
        item.fromPin === pinId &&
        item.toNode === connection.toNode &&
        item.toPin === connection.toPin
    );

    if (duplicateExists) {
      return false;
    }
  } else {
    const originalSourcePin = graph.nodes
      .find((node) => node.id === connection.fromNode)
      ?.pins.find((pin) => pin.id === connection.fromPin);

    if (
      selectedPin.direction !== 'input' ||
      !originalSourcePin ||
      selectedPin.type !== originalSourcePin.type
    ) {
      return false;
    }

    // Один input pin принимает только один Wire.
    const occupied = graph.connections.some(
      (item) =>
        item.id !== connectionId &&
        item.toNode === nodeId &&
        item.toPin === pinId
    );

    if (occupied) {
      return false;
    }
  }

  updateActiveGraph((nodes, connections) => ({
    nodes,

    connections: connections.map((item) => {
      if (item.id !== connectionId) {
        return item;
      }

      if (endpoint === 'source') {
        return {
          ...item,
          fromNode: nodeId,
          fromPin: pinId
        };
      }

      return {
        ...item,
        toNode: nodeId,
        toPin: pinId
      };
    })
  }));

  return true;
}

/**
 * Выбирает все узлы, входящие в связанную компоненту Wire.
 *
 * Поиск проходит в обе стороны:
 * - upstream;
 * - downstream.
 *
 * Поэтому выбирается вся доступная цепочка, а не только
 * два узла, непосредственно соединённых выбранным Wire.
 */
export function selectConnectedNodes(
  connectionId: string
): number {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const connection = graph.connections.find(
    (item) => item.id === connectionId
  );

  if (!connection) {
    return 0;
  }

  const adjacency = new Map<string, Set<string>>();

  for (const node of graph.nodes) {
    adjacency.set(node.id, new Set());
  }

  for (const item of graph.connections) {
    adjacency.get(item.fromNode)?.add(item.toNode);
    adjacency.get(item.toNode)?.add(item.fromNode);
  }

  const visited = new Set<string>([
    connection.fromNode,
    connection.toNode
  ]);

  const queue = [
    connection.fromNode,
    connection.toNode
  ];

  while (queue.length > 0) {
    const currentNodeId = queue.shift();

    if (!currentNodeId) {
      continue;
    }

    const neighbors = adjacency.get(currentNodeId);

    if (!neighbors) {
      continue;
    }

    for (const neighborId of neighbors) {
      if (visited.has(neighborId)) {
        continue;
      }

      visited.add(neighborId);
      queue.push(neighborId);
    }
  }

  selectNodes(visited);

  return visited.size;
}

/**
 * Копирует входящие связи первого выделенного узла
 * на остальные выделенные узлы того же типа.
 *
 * Пример:
 *
 * GetPlayerName ──► Print A
 *
 * Пользователь выделяет сначала Print A,
 * затем Print B и Print C.
 *
 * Результат:
 *
 * GetPlayerName ──► Print A
 *              ├─► Print B
 *              └─► Print C
 *
 * Требования:
 * - первым должен быть выбран узел-шаблон;
 * - остальные узлы должны иметь такой же kind;
 * - соответствующий input pin должен иметь такое же имя и тип;
 * - целевой input pin должен быть свободен.
 *
 * Существующие связи не перезаписываются.
 */
export function duplicateConnectionsFromSelection(): number {
  const selectedOrder = [
    ...get(selectedNodeIds)
  ];

  if (selectedOrder.length < 2) {
    return 0;
  }

  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const nodesById = new Map(
    graph.nodes.map((node) => [node.id, node])
  );

  const referenceNode = nodesById.get(
    selectedOrder[0]
  );

  if (!referenceNode) {
    return 0;
  }

  const replicas = selectedOrder
    .slice(1)
    .map((id) => nodesById.get(id))
    .filter(
      (node): node is GraphNode =>
        Boolean(node) &&
        node!.kind === referenceNode.kind
    );

  if (replicas.length === 0) {
    return 0;
  }

  // Используем отдельный список, чтобы учитывать
  // уже подготовленные новые подключения при проверке занятости.
  const pendingConnections = [
    ...graph.connections
  ];

  const additions: Connection[] = [];

  for (const connection of graph.connections) {
    // Копируем только входящие соединения шаблонного узла.
    if (connection.toNode !== referenceNode.id) {
      continue;
    }

    const referencePin = referenceNode.pins.find(
      (pin) => pin.id === connection.toPin
    );

    const sourceNode = nodesById.get(
      connection.fromNode
    );

    const sourcePin = sourceNode?.pins.find(
      (pin) => pin.id === connection.fromPin
    );

    if (
      !referencePin ||
      !sourceNode ||
      !sourcePin ||
      referencePin.direction !== 'input' ||
      sourcePin.direction !== 'output' ||
      referencePin.type !== sourcePin.type
    ) {
      continue;
    }

    for (const replica of replicas) {
      if (replica.id === sourceNode.id) {
        continue;
      }

      const equivalentPin = replica.pins.find(
        (pin) =>
          pin.direction === 'input' &&
          pin.type === referencePin.type &&
          pin.name.trim().toLowerCase() ===
            referencePin.name.trim().toLowerCase()
      );

      if (!equivalentPin) {
        continue;
      }

      const newConnection: Connection = {
        id: uid('conn'),

        fromNode: sourceNode.id,
        fromPin: sourcePin.id,

        toNode: replica.id,
        toPin: equivalentPin.id
      };

      // Не подключаем узел к самому себе.
      if (
        newConnection.fromNode ===
        newConnection.toNode
      ) {
        continue;
      }

      // Не перезаписываем уже занятые input pins.
      const inputOccupied = pendingConnections.some(
        (item) =>
          item.toNode === newConnection.toNode &&
          item.toPin === newConnection.toPin
      );

      if (inputOccupied) {
        continue;
      }

      // Защита от дублирования одинаковой связи.
      const duplicateExists = pendingConnections.some(
        (item) =>
          item.fromNode === newConnection.fromNode &&
          item.fromPin === newConnection.fromPin &&
          item.toNode === newConnection.toNode &&
          item.toPin === newConnection.toPin
      );

      if (duplicateExists) {
        continue;
      }

      additions.push(newConnection);
      pendingConnections.push(newConnection);
    }
  }

  if (additions.length === 0) {
    return 0;
  }

  // Все новые соединения записываются одним изменением проекта.
  updateActiveGraph((nodes, connections) => ({
    nodes,

    connections: [
      ...connections,
      ...additions
    ]
  }));

  return additions.length;
}

export function addGlobalVariable(name: string, type: PinType) {
  project.update((p) => ({
    ...p,
    globals: [
      ...p.globals,
      {
        id: uid('var'),
        name,
        type,
        scope: 'global',
        defaultValue: defaultValueFor(type)
      }
    ]
  }));
}

export function addLocalVariable(fnId: string, name: string, type: PinType) {
  project.update((p) => ({
    ...p,
    functions: p.functions.map((f) =>
      f.id === fnId
        ? {
            ...f,
            localVariables: [
              ...f.localVariables,
              {
                id: uid('var'),
                name,
                type,
                scope: 'local',
                functionId: fnId,
                defaultValue: defaultValueFor(type)
              }
            ]
          }
        : f
    )
  }));
}

export function removeVariable(id: string) {
  let removedNodeIds = new Set<string>();

  project.update((p) => {
    // Удаляем Get / Set узлы из Event Graph.
    const eventResult = removeGraphNodes(
      p.eventGraph,
      (node) =>
        node.varId === id &&
        (node.kind === 'var_get' || node.kind === 'var_set')
    );

    for (const nodeId of eventResult.removedNodeIds) {
      removedNodeIds.add(nodeId);
    }

    // Удаляем ссылки из каждого Function Graph.
    const functions = p.functions.map((fn) => {
      const result = removeGraphNodes(
        fn,
        (node) =>
          node.varId === id &&
          (node.kind === 'var_get' || node.kind === 'var_set')
      );

      for (const nodeId of result.removedNodeIds) {
        removedNodeIds.add(nodeId);
      }

      return {
        ...fn,
        localVariables: fn.localVariables.filter(
          (variable) => variable.id !== id
        ),
        nodes: result.graph.nodes,
        connections: result.graph.connections
      };
    });

    return {
      ...p,
      globals: p.globals.filter(
        (variable) => variable.id !== id
      ),
      eventGraph: eventResult.graph,
      functions
    };
  });

  // Удалённые узлы больше не должны оставаться выделенными.
  removeDeletedNodesFromSelection(removedNodeIds);

  if (get(selectedVarId) === id) {
    selectedVarId.set(null);
    detailsFocus.set(null);
  }
}

export function updateVariable(
  id: string,
  patch: Partial<GraphVariable>
) {
  const currentProject = get(project);

  const previousVariable =
    currentProject.globals.find(
      (variable) => variable.id === id
    ) ??
    currentProject.functions
      .flatMap((fn) => fn.localVariables)
      .find((variable) => variable.id === id);

  if (!previousVariable) {
    return;
  }

  // ID, scope и functionId принадлежат структуре проекта.
  // Редактирование обычных полей не должно менять их случайно.
  const nextVariable: GraphVariable = {
    ...previousVariable,
    ...patch,
    id: previousVariable.id,
    scope: previousVariable.scope,
    functionId: previousVariable.functionId
  };

  const typeChanged =
    previousVariable.type !== nextVariable.type;

  project.update((p) => {
    const globals = p.globals.map((variable) =>
      variable.id === id
        ? nextVariable
        : variable
    );

    const eventGraph = syncVariableNodesInGraph(
      p.eventGraph,
      nextVariable,
      typeChanged
    );

    const functions = p.functions.map((fn) => {
      const localVariables = fn.localVariables.map(
        (variable) =>
          variable.id === id
            ? nextVariable
            : variable
      );

      const graph = syncVariableNodesInGraph(
        fn,
        nextVariable,
        typeChanged
      );

      return {
        ...fn,
        localVariables,
        nodes: graph.nodes,
        connections: graph.connections
      };
    });

    return {
      ...p,
      globals,
      eventGraph,
      functions
    };
  });
}

export function addFunction(name: string) {
  const id = uid('fn');
  const fn: GraphFunction = {
    id,
    name,
    inputs: [],
    outputs: [],
    nodes: [],
    connections: [],
    localVariables: []
  };
  const { nodes, connections } = createFunctionEntryNodes(fn);
  fn.nodes = nodes;
  fn.connections = connections;
  project.update((p) => ({ ...p, functions: [...p.functions, fn] }));
  focusFunction(id);
  return id;
}

export function removeFunction(id: string) {
  const currentProject = get(project);

  const removedFunction = currentProject.functions.find(
    (fn) => fn.id === id
  );

  if (!removedFunction) {
    return;
  }

  const removedLocalVariableIds = new Set(
    removedFunction.localVariables.map(
      (variable) => variable.id
    )
  );

  let removedCallNodeIds = new Set<string>();

  project.update((p) => {
    // Удаляем вызовы удаляемой функции из Event Graph.
    const eventResult = removeGraphNodes(
      p.eventGraph,
      (node) =>
        node.kind === 'call' &&
        node.functionId === id
    );

    for (const nodeId of eventResult.removedNodeIds) {
      removedCallNodeIds.add(nodeId);
    }

    // Удаляем вызовы из остальных Function Graph.
    const functions = p.functions
      .filter((fn) => fn.id !== id)
      .map((fn) => {
        const result = removeGraphNodes(
          fn,
          (node) =>
            node.kind === 'call' &&
            node.functionId === id
        );

        for (const nodeId of result.removedNodeIds) {
          removedCallNodeIds.add(nodeId);
        }

        return {
          ...fn,
          nodes: result.graph.nodes,
          connections: result.graph.connections
        };
      });

    return {
      ...p,
      eventGraph: eventResult.graph,
      functions
    };
  });

  removeDeletedNodesFromSelection(removedCallNodeIds);

  // Если удалили открытую функцию, возвращаемся в Event Graph.
  if (get(currentView) === id) {
    currentView.set('event');
    selectedNodeIds.set(new Set());

    if (get(detailsFocus) === 'node') {
      detailsFocus.set(null);
    }
  }

  // Очищаем состояние панели деталей.
  if (get(selectedFnId) === id) {
    selectedFnId.set(null);
    detailsFocus.set(null);
  }

  // Если была выбрана локальная переменная удалённой функции,
  // она также больше не должна отображаться в DetailsPanel.
  const selectedVariable = get(selectedVarId);

  if (
    selectedVariable &&
    removedLocalVariableIds.has(selectedVariable)
  ) {
    selectedVarId.set(null);
    detailsFocus.set(null);
  }
}

// ============================================================================
// BLUEPRINT FUNCTION GRAPH DUPLICATION
// ============================================================================

/**
 * Создаёт независимую копию Function Graph.
 *
 * Копируются:
 * - Function Inputs / Outputs;
 * - Entry / Return Nodes;
 * - все обычные Nodes;
 * - Local Variables;
 * - внутренние Connections.
 *
 * Сохраняются ссылки на Global Variables и другие Functions.
 * Рекурсивные Function Calls переключаются на новую функцию.
 */
export function duplicateFunction(id: string): string | null {
  const currentProject = get(project);

  const source = currentProject.functions.find(
    (fn) => fn.id === id
  );

  if (!source) {
    return null;
  }

  const newFunctionId = uid('fn');

  // Создаём уникальное имя с учётом правил Pawn.
  // Сравнение регистронезависимое, как у Pawn identifiers.
  const existingNames = new Set(
    currentProject.functions.map(
      (fn) => fn.name.toLowerCase()
    )
  );

  const baseName = `${source.name}_Copy`;

  let newName = baseName;
  let suffix = 2;

  while (existingNames.has(newName.toLowerCase())) {
    newName = `${baseName}_${suffix}`;
    suffix++;
  }

  // --------------------------------------------------------------------------
  // LOCAL VARIABLE ID REMAPPING
  // --------------------------------------------------------------------------

  const variableIdMap = new Map<string, string>();

  for (const variable of source.localVariables) {
    variableIdMap.set(
      variable.id,
      uid('var')
    );
  }

  // --------------------------------------------------------------------------
  // NODE ID REMAPPING
  // --------------------------------------------------------------------------

  const nodeIdMap = new Map<string, string>();

  for (const node of source.nodes) {
    nodeIdMap.set(
      node.id,
      uid('node')
    );
  }

  // --------------------------------------------------------------------------
  // PIN ID REMAPPING
  // --------------------------------------------------------------------------

  const pinIdMap = new Map<string, string>();

  for (const node of source.nodes) {
    for (const pin of node.pins) {
      pinIdMap.set(
        pin.id,
        uid('pin')
      );
    }
  }

  // --------------------------------------------------------------------------
  // FUNCTION INPUTS / OUTPUTS
  // --------------------------------------------------------------------------

  const inputs = source.inputs.map((pin) => ({
    ...pin,
    id: uid('pin')
  }));

  const outputs = source.outputs.map((pin) => ({
    ...pin,
    id: uid('pin')
  }));

  // --------------------------------------------------------------------------
  // LOCAL VARIABLES
  // --------------------------------------------------------------------------

  const localVariables = source.localVariables.map((variable) => ({
    ...variable,
    id: variableIdMap.get(variable.id)!,
    functionId: newFunctionId
  }));

  // --------------------------------------------------------------------------
  // GRAPH NODES
  // --------------------------------------------------------------------------

  const nodes: GraphNode[] = source.nodes.map((node) => {
    const isRecursiveCall =
      node.kind === 'call' &&
      node.functionId === source.id;

    const pins = node.pins.map((pin) => ({
      ...pin,
      id: pinIdMap.get(pin.id)!
    }));

    const pinValues = Object.fromEntries(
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

      // Локальные переменные копии получают новые ID.
      // Глобальные переменные продолжают ссылаться на исходные ID.
      varId: node.varId
        ? variableIdMap.get(node.varId) ?? node.varId
        : undefined,

      // Рекурсивный вызов должен обращаться к новой функции.
      functionId: node.functionId === source.id
        ? newFunctionId
        : node.functionId,

      // Entry должен отображать новое имя функции.
      title: node.kind === 'entry' || isRecursiveCall
        ? newName
        : node.title,

      // Return Node должен отображать имя новой функции.
      subtitle: node.kind === 'return'
        ? newName
        : node.subtitle,

      pins,
      pinValues
    };
  });

  // --------------------------------------------------------------------------
  // GRAPH CONNECTIONS
  // --------------------------------------------------------------------------

  const connections: Connection[] = source.connections.map(
    (connection) => ({
      id: uid('conn'),

      fromNode: nodeIdMap.get(connection.fromNode)!,
      fromPin: pinIdMap.get(connection.fromPin)!,

      toNode: nodeIdMap.get(connection.toNode)!,
      toPin: pinIdMap.get(connection.toPin)!
    })
  );

  // --------------------------------------------------------------------------
  // CREATE FUNCTION
  // --------------------------------------------------------------------------

  const duplicatedFunction: GraphFunction = {
    id: newFunctionId,
    name: newName,

    inputs,
    outputs,

    nodes,
    connections,

    localVariables
  };

  project.update((current) => ({
    ...current,
    functions: [
      ...current.functions,
      duplicatedFunction
    ]
  }));

  // Сразу открываем созданный Function Graph.
  focusFunction(newFunctionId);

  return newFunctionId;
}

export function updateFunctionMeta(
  id: string,
  patch: Partial<Pick<GraphFunction, 'name' | 'inputs' | 'outputs'>>
) {
  project.update((p) => {
    const previousFunction = p.functions.find(
      (fn) => fn.id === id
    );

    if (!previousFunction) {
      return p;
    }

    // Создаём новую сигнатуру, сохраняя ID функции.
    const nextFunction: GraphFunction = {
      ...previousFunction,
      ...patch,
      id: previousFunction.id
    };

    // Синхронизируем ссылки в Event Graph.
    const eventGraph = syncFunctionNodesInGraph(
      p.eventGraph,
      previousFunction,
      nextFunction,
      false
    );

    // Обновляем все Function Graph:
    // - Entry node целевой функции;
    // - Return node целевой функции;
    // - Call nodes во всех функциях, включая рекурсивные вызовы.
    const functions = p.functions.map((fn) => {
      const isDefinitionGraph = fn.id === id;

      const graph = syncFunctionNodesInGraph(
        fn,
        previousFunction,
        nextFunction,
        isDefinitionGraph
      );

      const updatedFunction = isDefinitionGraph
        ? nextFunction
        : fn;

      return {
        ...updatedFunction,
        nodes: graph.nodes,
        connections: graph.connections
      };
    });

    return {
      ...p,
      eventGraph,
      functions
    };
  });
}

export function loadProject(data: VisualProject) {
  const next = {
    version: 1 as const,
    name: data?.name || 'main',
    globals: data?.globals || [],
    eventGraph: data?.eventGraph || { nodes: [], connections: [] },
    functions: data?.functions || []
  };
  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }
  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
}

export function toJSON(): string {
  return JSON.stringify(get(project), null, 2);
}


export function setPinValue(nodeId: string, pinId: string, value: string) {
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((n) => {
      if (n.id !== nodeId) return n;
      return {
        ...n,
        pinValues: { ...(n.pinValues ?? {}), [pinId]: value }
      };
    }),
    connections
  }));
}

/** Collect all pin defaults from all graphs for codegen */
export function collectPinDefaults(): Record<string, string> {
  const p = get(project);
  const out: Record<string, string> = {};
  const take = (nodes: GraphNode[]) => {
    for (const n of nodes) {
      if (!n.pinValues) continue;
      for (const [pid, val] of Object.entries(n.pinValues)) {
        out[pid] = val;
      }
    }
  };
  take(p.eventGraph.nodes);
  for (const f of p.functions) take(f.nodes);
  return out;
}

/**
 * Генерирует Pawn Source через основной Rust Visual Compiler.
 *
 * Возвращает полный Generated Source вместе с SourceMap.
 */
export async function generatePawnSource(): Promise<PawnGeneratedSource> {
  return generateRustPawnSource(get(project));
}

/**
 * Возвращает только Pawn-код из основного Rust Codegen.
 */
export async function generatePawnCode(): Promise<string> {
  const generated = await generatePawnSource();

  return generated.code;
}

/**
 * Старый TypeScript Codegen.
 *
 * Оставлен исключительно для preview / parity / migration tests.
 * Не использовать как production-генератор.
 */
export function generatePawnPreviewCode(): string {
  return genPawn(
    get(project),
    collectPinDefaults()
  );
}

export function serializeVisualProject() {
  return get(project);
}

export function loadVisualProject(data: VisualProject) {
  if (!data || data.version == null) return;

  const next: VisualProject = {
    version: 1,
    name: data.name || 'main',
    globals: data.globals || [],
    eventGraph: data.eventGraph || { nodes: [], connections: [] },
    functions: data.functions || []
  };

  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }

  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
}

// Seed default events if graph empty

export function addNativeCall(
  name: string,
  returnType: string,
  params: { name: string; type_hint: string; is_ref?: boolean; is_const?: boolean }[],
  x: number,
  y: number
) {
  const mapType = (h: string): PinType => {
    if (h === 'float') return 'float';
    if (h === 'boolean') return 'boolean';
    if (h === 'string') return 'string';
    if (h === 'vector') return 'vector';
    return 'integer';
  };

  const inputs = params.filter((p) => p.type_hint !== 'varargs' && !p.is_ref);
  const refOuts = params.filter((p) => p.is_ref && p.type_hint !== 'varargs');

  const pins: Pin[] = [
    makeExecPin('input', 'In'),
    ...inputs.map((p) => makeDataPin('input', mapType(p.type_hint), p.name)),
    makeExecPin('output', 'Then'),
    ...refOuts.map((p) => makeDataPin('output', mapType(p.type_hint), p.name))
  ];

  // integer/bool return as success pin when useful
  const rt = mapType(returnType || 'integer');
  if (rt === 'boolean' || rt === 'float' || rt === 'string') {
    pins.push(makeDataPin('output', rt, 'ReturnValue'));
  } else if (refOuts.length === 0) {
    pins.push(makeDataPin('output', 'integer', 'ReturnValue'));
  } else {
    // e.g. GetPlayerPos — still expose success
    pins.push(makeDataPin('output', 'integer', 'Success'));
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: 'call',
    title: name,
    subtitle: 'native',
    x,
    y,
    pins,
    pinValues: {}
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}


export { PIN_COLORS };
