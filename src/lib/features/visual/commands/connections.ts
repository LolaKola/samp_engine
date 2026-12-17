import { get } from 'svelte/store';

import type {
  Connection,
  GraphNode,
  Pin,
  VisualProject
} from '../domain/contracts';
import {
  canConnect,
  defaultValueFor,
  NODE_LIBRARY,
  uid
} from '../domain/types';
import { project } from '../state/project';
import {
  currentView,
  selectedNodeIds
} from '../state/editor';
import {
  getActiveGraph,
  updateActiveGraph
} from './graph-context';
import { selectNodes } from './selection';

function isArrayVariable(variable: { containerKind?: string; arrayCapacity?: number }): boolean {
  return variable.containerKind === 'array' ||
    (variable.containerKind === undefined &&
      Number.isInteger(variable.arrayCapacity) &&
      (variable.arrayCapacity ?? 0) > 0);
}

function pinContainerKind(
  owner: GraphNode,
  pin: Pin,
  projectState: VisualProject
): 'single' | 'array' {
  // Element у For Each — скалярный элемент массива, а не Array handle.
  if (
    owner.kind === 'array_for_each' ||
    owner.kind === 'array_for_each_with_break'
  ) {
    if (
      pin.direction === 'output' &&
      ['element', 'array element'].includes(pin.name.toLowerCase())
    ) {
      return 'single';
    }
  }

  if (pin.containerKind === 'array') return 'array';

  if (
    owner.kind.startsWith('array_') &&
    pin.direction === 'input' &&
    pin.name.toLowerCase() === 'array'
  ) {
    return 'array';
  }

  if (owner.kind === 'var_get' || owner.kind === 'var_set') {
    const variable = [
      ...projectState.globals,
      ...projectState.functions.flatMap((fn) => fn.localVariables)
    ].find((item) => item.id === owner.varId);

    if (variable && isArrayVariable(variable)) return 'array';
  }

  return 'single';
}

function resolvedArrayElementType(
  graph: { nodes: GraphNode[]; connections: Connection[] },
  owner: GraphNode
): Pin['type'] {
  const arrayPin = owner.pins.find((pin) =>
    pin.direction === 'input' &&
    pin.name.toLowerCase() === 'array'
  );
  if (!arrayPin) return 'wildcard';

  const edge = graph.connections.find((connection) =>
    connection.toNode === owner.id &&
    connection.toPin === arrayPin.id
  );
  if (!edge) return 'wildcard';

  const sourceNode = graph.nodes.find((node) => node.id === edge.fromNode);
  const sourcePin = sourceNode?.pins.find((pin) => pin.id === edge.fromPin);
  if (sourceNode?.kind !== 'var_get' || !sourcePin) return 'wildcard';

  return sourcePin.type === 'exec' ? 'wildcard' : sourcePin.type;
}

function effectiveConnectionPinType(
  graph: { nodes: GraphNode[]; connections: Connection[] },
  owner: GraphNode,
  pin: Pin
): Pin['type'] {
  // Сам Array handle остаётся wildcard, чтобы его можно было заменить массивом другого типа.
  if (
    owner.kind.startsWith('array_') &&
    pin.direction === 'input' &&
    pin.name.toLowerCase() === 'array'
  ) {
    return 'wildcard';
  }

  if (owner.kind.startsWith('array_') && pin.type === 'wildcard') {
    return resolvedArrayElementType(graph, owner);
  }

  return pin.type;
}

function canConnectGraphPins(
  projectState: VisualProject,
  graph: { nodes: GraphNode[]; connections: Connection[] },
  sourceNode: GraphNode,
  sourcePin: Pin,
  targetNode: GraphNode,
  targetPin: Pin
): boolean {
  return canConnect(
    effectiveConnectionPinType(graph, sourceNode, sourcePin),
    effectiveConnectionPinType(graph, targetNode, targetPin)
  ) &&
    pinContainerKind(sourceNode, sourcePin, projectState) ===
      pinContainerKind(targetNode, targetPin, projectState);
}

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

/** Удаляет все Wire, которые входят в выбранные ноды или выходят из них. */
export function breakSelectedNodeLinks(): number {
  const selectedIds = get(selectedNodeIds);
  if (selectedIds.size === 0) return 0;

  const graph = getActiveGraph(get(project), get(currentView));
  const removedCount = graph.connections.filter((connection) =>
    selectedIds.has(connection.fromNode) || selectedIds.has(connection.toNode)
  ).length;

  if (removedCount === 0) return 0;

  updateActiveGraph((nodes, connections) => ({
    nodes,
    connections: connections.filter((connection) =>
      !selectedIds.has(connection.fromNode) &&
      !selectedIds.has(connection.toNode)
    )
  }));

  return removedCount;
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
  if (!canConnectGraphPins(p, graph, a, pinA, b, pinB)) return false;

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

  const arrayTargetNode = pinA.direction === 'input' ? a : b;
  const arrayTargetPin = pinA.direction === 'input' ? pinA : pinB;
  const arraySourcePin = pinA.direction === 'input' ? pinB : pinA;
  const updatesArrayElementType =
    arrayTargetNode.kind.startsWith('array_') &&
    arrayTargetPin.direction === 'input' &&
    arrayTargetPin.name.toLowerCase() === 'array' &&
    resolvedArrayElementType(graph, arrayTargetNode) !== arraySourcePin.type;

  updateActiveGraph((nodes, connections) => ({
    nodes: updatesArrayElementType
      ? nodes.map((node) => {
          if (node.id !== arrayTargetNode.id) return node;

          // При первом подключении/смене типа массива сбрасываем старые wildcard literals.
          // После этого редактор создаёт корректный Boolean/Integer/Float/String input.
          const pinValues = { ...(node.pinValues ?? {}) };
          for (const pin of node.pins) {
            if (
              pin.direction === 'input' &&
              pin.type === 'wildcard' &&
              pin.name.toLowerCase() !== 'array'
            ) {
              pinValues[pin.id] = defaultValueFor(arraySourcePin.type);
            }
          }
          return { ...node, pinValues };
        })
      : nodes,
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
    !canConnect(sourcePin.type, targetPin.type)
  ) {
    return [];
  }

  const projectState = get(project);
  if (
    pinContainerKind(sourceNode, sourcePin, projectState) === 'array' ||
    pinContainerKind(targetNode, targetPin, projectState) === 'array'
  ) {
    // Array handle — не scalar wire; обычная промежуточная нода его не преобразует.
    return [];
  }

  const connectionType = sourcePin.type;

  return NODE_LIBRARY
    .filter((template) => {
      const pins = template.pins();

      const hasInput = pins.some(
        (pin) =>
          pin.direction === 'input' &&
          canConnect(connectionType, pin.type)
      );

      const hasOutput = pins.some(
        (pin) =>
          pin.direction === 'output' &&
          canConnect(pin.type, connectionType)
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
    !canConnectGraphPins(get(project), graph, sourceNode, sourcePin, targetNode, targetPin)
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
    const targetNode = graph.nodes.find((node) => node.id === connection.toNode);
    const targetPin = targetNode?.pins.find((pin) => pin.id === connection.toPin);
    if (
      selectedPin.direction !== 'output' ||
      !targetNode ||
      !targetPin ||
      !canConnectGraphPins(get(project), graph, selectedNode, selectedPin, targetNode, targetPin)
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
    const originalSourceNode = graph.nodes.find((node) => node.id === connection.fromNode);
    const originalSourcePin = originalSourceNode?.pins.find((pin) => pin.id === connection.fromPin);

    if (
      selectedPin.direction !== 'input' ||
      !originalSourceNode ||
      !originalSourcePin ||
      !canConnectGraphPins(get(project), graph, originalSourceNode, originalSourcePin, selectedNode, selectedPin)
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
