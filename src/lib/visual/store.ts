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
} from '$lib/features/visual/domain/types';
import { generatePawnCode as genPawn } from './codegen';

// Visual Application API.
// Основная генерация Pawn выполняется Rust Visual Compiler.
import {
  generatePawnWithSourceMap as generateRustPawnSource
} from '$lib/features/visual';

import type {
  PawnGeneratedSource
} from '$lib/features/visual';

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
 * Сопоставляет старые Call / Entry / Return Pins
 * с новой сигнатурой Function.
 *
 * Exec Pins не входят в сигнатуру параметров.
 * Это позволяет менять Pure / Impure без потери ID Data Pins.
 *
 * Существующие Data Pin ID сохраняются:
 * - соединения с данными остаются рабочими;
 * - значения pinValues остаются привязанными;
 * - новые параметры получают новые ID.
 */
function reconcileSignaturePins(
  node: GraphNode,
  previousSignature: Pin[],
  nextSignature: Pin[],
  direction: Pin['direction']
): Pin[] {
  const previousNodePins = node.pins.filter(
    (pin) =>
      pin.direction === direction &&
      pin.type !== 'exec'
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
 * Синхронизирует Entry Node с интерфейсом функции.
 *
 * Entry остаётся исполнительной точкой входа Function Graph,
 * даже если сама функция имеет Pure-режим.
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
    'output'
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
 * Синхронизирует Return Node с выходами функции.
 *
 * Return внутри Function Graph остаётся структурным
 * узлом завершения функции. Pure влияет только на Call Node.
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
    'input'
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
 * Обновляет Call Node после изменения интерфейса функции.
 *
 * Impure:
 * - Exec In;
 * - Input Data;
 * - Exec Then;
 * - Output Data.
 *
 * Pure:
 * - Input Data;
 * - Output Data.
 *
 * При переходе в Pure Exec Pins удаляются.
 * pruneGraphConnections() затем удалит только связи,
 * которые использовали удалённые Exec Pins.
 */
function syncFunctionCallNode(
  node: GraphNode,
  previousFunction: GraphFunction,
  nextFunction: GraphFunction
): GraphNode {
  const inputExecutionPin = nextFunction.pure
    ? null
    : (
        node.pins.find(
          (pin) =>
            pin.type === 'exec' &&
            pin.direction === 'input'
        ) ?? makeExecPin('input', 'In')
      );

  const outputExecutionPin = nextFunction.pure
    ? null
    : (
        node.pins.find(
          (pin) =>
            pin.type === 'exec' &&
            pin.direction === 'output'
        ) ?? makeExecPin('output', 'Then')
      );

  const inputPins = reconcileSignaturePins(
    node,
    previousFunction.inputs,
    nextFunction.inputs,
    'input'
  );

  const outputPins = reconcileSignaturePins(
    node,
    previousFunction.outputs,
    nextFunction.outputs,
    'output'
  );

  const pins: Pin[] = [
    ...(inputExecutionPin
      ? [inputExecutionPin]
      : []),

    ...inputPins,

    ...(outputExecutionPin
      ? [outputExecutionPin]
      : []),

    ...outputPins
  ];

  return withReconciledPins(
    {
      ...node,
      title: nextFunction.name,
      subtitle: nextFunction.pure ? 'Pure' : 'Function'
    },
    pins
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

/**
 * Создаёт Blueprint Node из библиотеки шаблонов.
 *
 * Возвращает ID созданной ноды, чтобы другие операции
 * могли сразу подключить её к существующему пину.
 */
export function addNodeFromTemplate(
  kind: string,
  x: number,
  y: number
): string | null {
  const template = NODE_LIBRARY.find(
    (item) => item.kind === kind
  );

  if (!template) {
    return null;
  }

  let pins = template.pins();
  let subtitle = template.subtitle;

  // Return Node получает актуальные Output Parameters функции.
  if (kind === 'return') {
    const currentProject = get(project);
    const view = get(currentView);

    const fn = view !== 'event'
      ? currentProject.functions.find(
          (item) => item.id === view
        )
      : undefined;

    pins = [
      makeExecPin('input', 'In'),

      ...(fn?.outputs.map((output) =>
        makeDataPin(
          'input',
          output.type,
          output.name
        )
      ) ?? [])
    ];

    subtitle = fn?.name;
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: template.kind,
    title: template.title,
    subtitle,
    x,
    y,
    pins,
    pinValues: {}
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
    connections
  }));

  selectNodes(
    new Set([node.id])
  );

  return node.id;
}

// ============================================================================
// CONNECT NODE FROM DRAGGED PIN
// ============================================================================

/**
 * Информация о пине, с которого пользователь начал протягивать соединение.
 */
export interface PinDragOrigin {
  nodeId: string;
  pinId: string;
  pinType: PinType;
  direction: Pin['direction'];
}

/**
 * Возвращает совместимые шаблоны для перетаскиваемого пина.
 *
 * Если пользователь тянет Output:
 *   ищем узлы с подходящим Input.
 *
 * Если пользователь тянет Input:
 *   ищем узлы с подходящим Output.
 *
 * Благодаря этому:
 * - Vector Output показывает Break Vector;
 * - Vector2D Output показывает Break Vector2D;
 * - Vector Input показывает Make Vector;
 * - Float Output показывает To Integer и Make Vector;
 * - Integer Output показывает To Float.
 */
export function getConnectableNodeKinds(
  pinType: PinType,
  direction: Pin['direction']
): string[] {
  const requiredDirection =
    direction === 'output'
      ? 'input'
      : 'output';

  return NODE_LIBRARY
    .filter((template) => {
      const pins = template.pins();

      return pins.some(
        (pin) =>
          pin.direction === requiredDirection &&
          pin.type === pinType
      );
    })
    .map((template) => template.kind);
}

/**
 * Создаёт выбранную ноду и автоматически соединяет её
 * с исходным пином, от которого пользователь тянул провод.
 *
 * Выполняется одной транзакцией Visual History.
 *
 * В результате:
 * - Node создаётся;
 * - подходящий Input/Output подключается;
 * - второй конец соединения остаётся свободным;
 * - новая Node выделяется;
 * - Undo отменяет создание и подключение одновременно.
 */
export function addNodeConnectedToPin(
  kind: string,
  x: number,
  y: number,
  origin: PinDragOrigin
): string | null {
  const currentProject = get(project);
  const view = get(currentView);

  const graph = getActiveGraph(
    currentProject,
    view
  );

  const sourceNode = graph.nodes.find(
    (node) => node.id === origin.nodeId
  );

  const sourcePin = sourceNode?.pins.find(
    (pin) => pin.id === origin.pinId
  );

  if (
    !sourceNode ||
    !sourcePin ||
    sourcePin.type !== origin.pinType ||
    sourcePin.direction !== origin.direction
  ) {
    return null;
  }

  const template = NODE_LIBRARY.find(
    (item) => item.kind === kind
  );

  if (!template) {
    return null;
  }

  const requiredDirection =
    sourcePin.direction === 'output'
      ? 'input'
      : 'output';

  // Проверяем совместимость до создания ноды.
  const templatePins = template.pins();

  const compatibleTemplatePin = templatePins.find(
    (pin) =>
      pin.direction === requiredDirection &&
      pin.type === sourcePin.type
  );

  if (!compatibleTemplatePin) {
    return null;
  }

  // Создание и подключение должны быть одной операцией Undo.
  beginVisualHistoryTransaction();

  const nodeId = addNodeFromTemplate(
    kind,
    x,
    y
  );

  if (!nodeId) {
    endVisualHistoryTransaction();
    return null;
  }

  const updatedGraph = getActiveGraph(
    get(project),
    view
  );

  const createdNode = updatedGraph.nodes.find(
    (node) => node.id === nodeId
  );

  const createdPin = createdNode?.pins.find(
    (pin) =>
      pin.direction === requiredDirection &&
      pin.type === sourcePin.type
  );

  if (!createdNode || !createdPin) {
    // Защита от неполного или устаревшего шаблона.
    updateActiveGraph((nodes, connections) => ({
      nodes: nodes.filter(
        (node) => node.id !== nodeId
      ),
      connections
    }));

    endVisualHistoryTransaction();

    return null;
  }

  const connection: Connection = {
    id: uid('conn'),

    fromNode:
      sourcePin.direction === 'output'
        ? sourceNode.id
        : createdNode.id,

    fromPin:
      sourcePin.direction === 'output'
        ? sourcePin.id
        : createdPin.id,

    toNode:
      sourcePin.direction === 'output'
        ? createdNode.id
        : sourceNode.id,

    toPin:
      sourcePin.direction === 'output'
        ? createdPin.id
        : sourcePin.id
  };

  updateActiveGraph((nodes, connections) => {
    // Если пользователь тянул провод от уже занятого Input,
    // новое подключение заменяет только этот вход.
    const retainedConnections = connections.filter(
      (item) =>
        !(
          item.toNode === connection.toNode &&
          item.toPin === connection.toPin
        )
    );

    return {
      nodes,

      connections: [
        ...retainedConnections,
        connection
      ]
    };
  });

  selectNodes(
    new Set([createdNode.id])
  );

  endVisualHistoryTransaction();

  return createdNode.id;
}

// ============================================================================
// DYNAMIC MATH INPUT PINS
// ============================================================================

/**
 * Проверяет, поддерживает ли нода дополнительные входы.
 *
 * Arithmetic:
 * - Add
 * - Subtract
 * - Multiply
 * - Divide
 *
 * Comparison:
 * - Equal
 * - Not Equal
 * - Less
 * - Less Or Equal
 * - Greater
 * - Greater Or Equal
 *
 * Boolean:
 * - AND
 * - OR
 */
function supportsDynamicMathInputs(
  kind: string
): boolean {
  return (
    /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/.test(kind) ||
    kind === 'and_bool' ||
    kind === 'or_bool'
  );
}

/**
 * Добавляет новый Input Pin в математическую ноду.
 *
 * A и B всегда остаются базовыми.
 * Новые входы получают имена C, D, E...
 *
 * Ограничиваем количество входов восемью,
 * чтобы не создавать бесконечные массивы пинов.
 */
export function addDynamicMathInput(
  nodeId: string
): string | null {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const targetNode = graph.nodes.find(
    (node) => node.id === nodeId
  );

  if (
    !targetNode ||
    !supportsDynamicMathInputs(targetNode.kind)
  ) {
    return null;
  }

  const inputPins = targetNode.pins.filter(
    (pin) => pin.direction === 'input'
  );

  if (
    inputPins.length < 2 ||
    inputPins.length >= 8
  ) {
    return null;
  }

  let pinType: PinType;

  if (targetNode.kind.endsWith('_int')) {
    pinType = 'integer';
  } else if (targetNode.kind.endsWith('_float')) {
    pinType = 'float';
  } else {
    pinType = 'boolean';
  }

  const pinName = String.fromCharCode(
    65 + inputPins.length
  );

  const newPin: Pin = {
    ...makeDataPin(
      'input',
      pinType,
      pinName
    ),
    dynamic: true
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((node) => {
      if (node.id !== nodeId) {
        return node;
      }

      const inputs = node.pins.filter(
        (pin) => pin.direction === 'input'
      );

      const outputs = node.pins.filter(
        (pin) => pin.direction === 'output'
      );

      return {
        ...node,

        // Все Input Pins находятся перед Output Pins.
        pins: [
          ...inputs,
          newPin,
          ...outputs
        ],

        pinValues: {
          ...(node.pinValues ?? {}),
          [newPin.id]: defaultValueFor(pinType)
        }
      };
    }),
    connections
  }));

  return newPin.id;
}

/**
 * Удаляет дополнительный Input Pin через контекстное меню.
 *
 * Базовые A/B удалить нельзя.
 * После удаления динамические входы перенумеровываются:
 * C, D, E...
 *
 * ID оставшихся пинов и их значения сохраняются.
 */
export function removeDynamicMathInput(
  nodeId: string,
  pinId: string
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const node = graph.nodes.find(
    (item) => item.id === nodeId
  );

  if (!node || !supportsDynamicMathInputs(node.kind)) {
    return false;
  }

  const pin = node.pins.find(
    (item) => item.id === pinId
  );

  if (
    !pin ||
    pin.direction !== 'input' ||
    pin.dynamic !== true
  ) {
    return false;
  }

  const inputCount = node.pins.filter(
    (item) => item.direction === 'input'
  ).length;

  if (inputCount <= 2) {
    return false;
  }

  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((item) => {
      if (item.id !== nodeId) {
        return item;
      }

      const pinValues = {
        ...(item.pinValues ?? {})
      };

      delete pinValues[pinId];

      const remainingInputs = item.pins
        .filter(
          (itemPin) =>
            itemPin.direction === 'input' &&
            itemPin.id !== pinId
        )
        .map((itemPin, index) => ({
          ...itemPin,
          name: String.fromCharCode(65 + index),
          dynamic: index >= 2
        }));

      const outputs = item.pins.filter(
        (itemPin) => itemPin.direction === 'output'
      );

      return {
        ...item,

        // Сохраняем ID и значения, меняем только названия.
        pins: [
          ...remainingInputs,
          ...outputs
        ],

        pinValues
      };
    }),

    // Удаляем Wire только удалённого пина.
    connections: connections.filter(
      (connection) =>
        !(
          (
            connection.fromNode === nodeId &&
            connection.fromPin === pinId
          ) ||
          (
            connection.toNode === nodeId &&
            connection.toPin === pinId
          )
        )
    )
  }));

  return true;
}

/**
 * Переключает математическую ноду между Integer и Float.
 *
 * Node ID и Pin ID сохраняются.
 * Значения входов преобразуются.
 * Несовместимые Wire удаляются через Graph Integrity.
 *
 * Для преобразования значений между разными узлами
 * используйте отдельные To Float / To Integer.
 */
export function convertMathNodeType(
  nodeId: string,
  targetType: 'integer' | 'float'
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const node = graph.nodes.find(
    (item) => item.id === nodeId
  );

  if (!node) {
    return false;
  }

  const match = node.kind.match(
    /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/
  );

  if (!match) {
    return false;
  }

  const currentType =
    match[2] === 'int'
      ? 'integer'
      : 'float';

  if (currentType === targetType) {
    return false;
  }

  const nextSuffix =
    targetType === 'integer'
      ? 'int'
      : 'float';

  const nextKind = `${match[1]}_${nextSuffix}`;

  const isComparison = /^(eq|neq|lt|lte|gt|gte)_/.test(
    node.kind
  );

  const typeLabel =
    targetType === 'integer'
      ? 'Integer'
      : 'Float';

  const operator = node.title.replace(
    /^(Integer|Float)\s+/,
    ''
  );

  const nextTitle = isComparison
    ? operator
    : `${typeLabel} ${operator}`;

  const nextConnections = graph.connections;

  const nextNodes = graph.nodes.map((item) => {
    if (item.id !== nodeId) {
      return item;
    }

    const nextPinValues = {
      ...(item.pinValues ?? {})
    };

    for (const pin of item.pins) {
      if (
        pin.direction !== 'input' ||
        pin.type !== currentType
      ) {
        continue;
      }

      const rawValue = nextPinValues[pin.id];

      if (rawValue === undefined) {
        continue;
      }

      const parsed = Number(rawValue);

      if (!Number.isFinite(parsed)) {
        nextPinValues[pin.id] = defaultValueFor(targetType);
      } else if (targetType === 'integer') {
        nextPinValues[pin.id] = String(
          Math.trunc(parsed)
        );
      } else {
        nextPinValues[pin.id] = Number.isInteger(parsed)
          ? `${parsed}.0`
          : String(parsed);
      }
    }

    const nextPins = item.pins.map((pin) => {
      if (
        pin.direction === 'input' &&
        pin.type === currentType
      ) {
        return {
          ...pin,
          type: targetType
        };
      }

      if (
        !isComparison &&
        pin.direction === 'output' &&
        pin.type === currentType
      ) {
        return {
          ...pin,
          type: targetType
        };
      }

      return pin;
    });

    return {
      ...item,

      kind: nextKind,
      title: nextTitle,

      subtitle: isComparison
        ? typeLabel
        : item.subtitle,

      pins: nextPins,
      pinValues: nextPinValues
    };
  });

  const safeGraph = pruneGraphConnections({
    nodes: nextNodes,
    connections: nextConnections
  });

  updateActiveGraph(() => safeGraph);

  return true;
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

/**
 * Создаёт Call Node пользовательской функции.
 *
 * Pure Call Node работает только через Data Pins.
 * Impure Call Node использует Exec In / Then.
 */
export function addFunctionCall(
  fnId: string,
  x: number,
  y: number
): void {
  const currentProject = get(project);

  const fn = currentProject.functions.find(
    (item) => item.id === fnId
  );

  if (!fn) {
    return;
  }

  if (fn.pure && fn.outputs.length === 0) {
    return;
  }

  const pins: Pin[] = [
    ...(
      fn.pure
        ? []
        : [makeExecPin('input', 'In')]
    ),

    ...fn.inputs.map((input) =>
      makeDataPin(
        'input',
        input.type,
        input.name
      )
    ),

    ...(
      fn.pure
        ? []
        : [makeExecPin('output', 'Then')]
    ),

    ...fn.outputs.map((output) =>
      makeDataPin(
        'output',
        output.type,
        output.name
      )
    )
  ];

  const node: GraphNode = {
    id: uid('node'),

    kind: 'call',

    title: fn.name,

    subtitle: fn.pure
      ? 'Pure'
      : 'Function',

    x,
    y,

    functionId: fn.id,

    pins
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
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
    pure: false,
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
    pure: source.pure,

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
  patch: Partial<
    Pick<
      GraphFunction,
      'name' | 'inputs' | 'outputs' | 'pure'
    >
  >
) {
  project.update((p) => {
    const previousFunction = p.functions.find(
      (fn) => fn.id === id
    );

    if (!previousFunction) {
      return p;
    }

    // Pure обязана возвращать хотя бы одно значение.
    // Это значение будет доступно через Data Output Pin.
    const nextOutputs = patch.outputs ?? previousFunction.outputs;

    const nextPure = patch.pure ?? previousFunction.pure;

    if (nextPure && nextOutputs.length === 0) {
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

    functions: (data?.functions ?? []).map((fn) => ({
      ...fn,

      // Старые VisualProject автоматически остаются Impure.
      pure: fn.pure === true
    }))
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
    
    functions: (data?.functions ?? []).map((fn) => ({
      ...fn,

      // Старые VisualProject автоматически остаются Impure.
      pure: fn.pure === true
    }))
  };

  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }

  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
}


/**
 * Создаёт Blueprint-ноду для Pawn Native или Function из Include.
 *
 * Native:
 * - сначала идут ref/out выходы;
 * - последним идёт ReturnValue или Success.
 *
 * Function:
 * - первым идёт возвращаемое значение;
 * - затем идут ref/out выходы.
 *
 * Это соответствует существующему Rust Pawn Codegen ABI.
 */
export function addNativeCall(
  name: string,
  returnType: string,
  params: {
    name: string;
    type_hint: string;
    is_ref?: boolean;
    is_const?: boolean;
    is_variadic?: boolean;
  }[],
  x: number,
  y: number,
  callKind: 'native' | 'function' = 'native'
): void {
  // Преобразуем Pawn-типы в Blueprint Data Pin.
  const mapType = (hint: string): PinType => {
    if (hint === 'float') return 'float';
    if (hint === 'boolean') return 'boolean';
    if (hint === 'string') return 'string';
    if (hint === 'vector') return 'vector';
    if (hint === 'vector2d') return 'vector2d';

    return 'integer';
  };

  // Variadic параметры пока не имеют отдельного Data Pin.
  const usableParams = params.filter(
    (parameter) =>
      parameter.type_hint !== 'varargs' &&
      !parameter.is_variadic
  );

  // Обычные входные значения.
  const inputParams = usableParams.filter(
    (parameter) => !parameter.is_ref
  );

  // Параметры, которые возвращаются через ссылку.
  const outputParams = usableParams.filter(
    (parameter) => parameter.is_ref
  );

  const inputPins: Pin[] = inputParams.map((parameter) =>
    makeDataPin(
      'input',
      mapType(parameter.type_hint),
      parameter.name
    )
  );

  const outputReferencePins: Pin[] = outputParams.map((parameter) =>
    makeDataPin(
      'output',
      mapType(parameter.type_hint),
      parameter.name
    )
  );

  const resultType = mapType(returnType || 'integer');

  // Native с ref/out-параметрами использует Success,
  // если возвращаемое значение integer.
  const resultPinName =
    callKind === 'native' &&
    outputReferencePins.length > 0 &&
    resultType === 'integer'
      ? 'Success'
      : 'ReturnValue';

  const returnPin = makeDataPin(
    'output',
    resultType,
    resultPinName
  );

  // Порядок выходов зависит от вида Pawn-вызова.
  const outputPins =
    callKind === 'native'
      ? [
          ...outputReferencePins,
          returnPin
        ]
      : [
          returnPin,
          ...outputReferencePins
        ];

  const pins: Pin[] = [
    makeExecPin('input', 'In'),

    ...inputPins,

    makeExecPin('output', 'Then'),

    ...outputPins
  ];

  const node: GraphNode = {
    id: uid('node'),

    kind: 'call',

    title: name,

    // Codegen различает Native и обычный вызов функции.
    subtitle: callKind,

    x,
    y,

    pins,

    pinValues: {}
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
    connections
  }));

  selectNodes(new Set([node.id]));
}

export { PIN_COLORS };
