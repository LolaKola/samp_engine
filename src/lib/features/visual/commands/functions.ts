import { get } from 'svelte/store';

import type {
  Connection,
  GraphFunction,
  GraphNode,
  Pin
} from '../domain/contracts';
import {
  createFunctionEntryNodes,
  makeDataPin,
  makeExecPin,
  uid
} from '../domain/types';
import { project } from '../state/project';
import { getActiveGraph } from './graph-context';
import {
  currentView,
  nestedGraphPath,
  detailsFocus,
  selectedFnId,
  selectedNodeIds,
  selectedVarId
} from '../state/editor';
import {
  removeDeletedNodesFromSelection,
  removeGraphNodes,
  syncFunctionNodesInGraph
} from './graph-integrity';
import { focusFunction } from './selection';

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


/** Сворачивает выбранные ноды в Function с сохранением внешних Data/Exec связей. */
export function collapseSelectedNodesToFunction(): { ok: boolean; message: string } {
  if (get(nestedGraphPath).length > 0) {
    return { ok: false, message: 'Collapse to Function пока доступен только в корневом графе. Для вложенной группы используйте Collapse to Nodes.' };
  }
  const view = get(currentView), selected = get(selectedNodeIds), current = get(project);
  if (!selected.size) return { ok: false, message: 'Сначала выделите ноды.' };
  const graph = getActiveGraph(current, view);
  const nodes = graph.nodes.filter((node) => selected.has(node.id));
  const ids = new Set(nodes.map((node) => node.id));
  if (nodes.length !== selected.size) return { ok: false, message: 'Выделение содержит отсутствующие ноды.' };
  if (nodes.some((node) => node.kind === 'entry' || node.kind === 'return' || node.kind.startsWith('event_'))) {
    return { ok: false, message: 'Entry, Return и Event Nodes нельзя сворачивать.' };
  }
  const parent = view === 'event' ? undefined : current.functions.find((item) => item.id === view);
  if (view !== 'event' && !parent) return { ok: false, message: 'Родительский Function Graph не найден.' };
  const locals = new Set((parent?.localVariables ?? []).map((item) => item.id));
  if (nodes.some((node) => node.varId && locals.has(node.varId))) {
    return { ok: false, message: 'Выбранные ноды используют локальные переменные родительской функции. Перенесите их в параметры или Globals.' };
  }
  const nodeById = new Map(graph.nodes.map((node) => [node.id, node]));
  const pin = (nodeId: string, pinId: string) => nodeById.get(nodeId)?.pins.find((item) => item.id === pinId);
  const incoming = graph.connections.filter((edge) => !ids.has(edge.fromNode) && ids.has(edge.toNode));
  const outgoing = graph.connections.filter((edge) => ids.has(edge.fromNode) && !ids.has(edge.toNode));
  const internal = graph.connections.filter((edge) => ids.has(edge.fromNode) && ids.has(edge.toNode));
  const execIn = incoming.filter((edge) => pin(edge.toNode, edge.toPin)?.type === 'exec');
  const execOut = outgoing.filter((edge) => pin(edge.fromNode, edge.fromPin)?.type === 'exec');
  const hasExec = nodes.some((node) => node.pins.some((item) => item.type === 'exec'));
  if (hasExec && execIn.length !== 1) return { ok: false, message: 'Для Exec Function требуется ровно один внешний Exec-вход.' };
  if (!hasExec && (execIn.length || execOut.length)) return { ok: false, message: 'Pure Function не может содержать Exec-соединения.' };

  const functionId = uid('fn'), existing = new Set(current.functions.map((item) => item.name.toLowerCase()));
  let name = 'CollapsedFunction', suffix = 2;
  while (existing.has(name.toLowerCase())) name = 'CollapsedFunction_' + suffix++;

  const inputs: GraphFunction['inputs'] = [], outputs: GraphFunction['outputs'] = [];
  const inputMap = new Map<string, { index: number; edge: Connection }>();
  const outputMap = new Map<string, { index: number; edges: Connection[] }>();
  const callInputs: Pin[] = [], callOutputs: Pin[] = [];
  for (const edge of incoming) {
    const target = pin(edge.toNode, edge.toPin), source = pin(edge.fromNode, edge.fromPin);
    if (!target || !source) return { ok: false, message: 'Связь ссылается на отсутствующий пин.' };
    if (target.type === 'exec') continue;
    const key = edge.toNode + ':' + edge.toPin;
    if (inputMap.has(key)) return { ok: false, message: 'Несколько источников подключены к одному входному пину.' };
    const signature = { ...makeDataPin('input', target.type, 'Input_' + (inputs.length + 1), target.containerKind), structureId: target.structureId };
    inputs.push(signature); callInputs.push({ ...signature, id: uid('pin'), direction: 'input' });
    inputMap.set(key, { index: inputs.length - 1, edge });
  }
  for (const edge of outgoing) {
    const source = pin(edge.fromNode, edge.fromPin), target = pin(edge.toNode, edge.toPin);
    if (!source || !target) return { ok: false, message: 'Связь ссылается на отсутствующий пин.' };
    if (source.type === 'exec') continue;
    const key = edge.fromNode + ':' + edge.fromPin, prior = outputMap.get(key);
    if (prior) { prior.edges.push(edge); continue; }
    const signature = { ...makeDataPin('output', source.type, 'Output_' + (outputs.length + 1), source.containerKind), structureId: source.structureId };
    outputs.push(signature); callOutputs.push({ ...signature, id: uid('pin'), direction: 'output' });
    outputMap.set(key, { index: outputs.length - 1, edges: [edge] });
  }
  if (!hasExec && outputs.length === 0) return { ok: false, message: 'Pure Function должна иметь хотя бы один внешний Data Output.' };

  const fn: GraphFunction = { id: functionId, name, pure: !hasExec, inputs, outputs, nodes: [], connections: [], localVariables: [] };
  const scaffold = createFunctionEntryNodes(fn), entry = scaffold.nodes.find((node) => node.kind === 'entry'), ret = scaffold.nodes.find((node) => node.kind === 'return');
  if (!entry || !ret) return { ok: false, message: 'Не удалось создать Entry/Return.' };
  const entryExec = entry.pins.find((item) => item.type === 'exec'), returnExec = ret.pins.find((item) => item.type === 'exec');
  const entryData = entry.pins.filter((item) => item.type !== 'exec'), returnData = ret.pins.filter((item) => item.type !== 'exec');
  const minX = Math.min(...nodes.map((node) => node.x)), minY = Math.min(...nodes.map((node) => node.y)), maxX = Math.max(...nodes.map((node) => node.x));
  const moved = nodes.map((node) => ({ ...node, x: Math.round(node.x - minX + 240), y: Math.round(node.y - minY + 120), pins: node.pins.map((item) => ({ ...item })), pinValues: { ...(node.pinValues ?? {}) } }));
  const fnConnections: Connection[] = internal.map((edge) => ({ ...edge }));
  for (const [key, boundary] of inputMap) {
    const [nodeId, pinId] = key.split(':'), entryPin = entryData[boundary.index];
    if (!entryPin) return { ok: false, message: 'Не сопоставлен Function Input.' };
    fnConnections.push({ id: uid('conn'), fromNode: entry.id, fromPin: entryPin.id, toNode: nodeId, toPin: pinId });
  }
  for (const [key, boundary] of outputMap) {
    const [nodeId, pinId] = key.split(':'), returnPin = returnData[boundary.index];
    if (!returnPin) return { ok: false, message: 'Не сопоставлен Function Output.' };
    fnConnections.push({ id: uid('conn'), fromNode: nodeId, fromPin: pinId, toNode: ret.id, toPin: returnPin.id });
  }
  if (hasExec) {
    const edge = execIn[0];
    if (!entryExec || !returnExec) return { ok: false, message: 'Не созданы Exec Entry/Return Pins.' };
    fnConnections.push({ id: uid('conn'), fromNode: entry.id, fromPin: entryExec.id, toNode: edge.toNode, toPin: edge.toPin });
    for (const edgeOut of execOut) fnConnections.push({ id: uid('conn'), fromNode: edgeOut.fromNode, fromPin: edgeOut.fromPin, toNode: ret.id, toPin: returnExec.id });
  }
  entry.x = 80; entry.y = 120; ret.x = Math.max(520, maxX - minX + 480); ret.y = 120;
  fn.nodes = [entry, ...moved, ret]; fn.connections = fnConnections;

  const callPins: Pin[] = [...(hasExec ? [makeExecPin('input', 'In')] : []), ...callInputs, ...(hasExec ? [makeExecPin('output', 'Then')] : []), ...callOutputs];
  const callNode: GraphNode = { id: uid('node'), kind: 'call', title: name, subtitle: hasExec ? 'Function' : 'Pure', x: Math.round(minX), y: Math.round(minY), functionId, pins: callPins, pinValues: {} };
  const nextConnections: Connection[] = graph.connections.filter((edge) => !ids.has(edge.fromNode) && !ids.has(edge.toNode));
  for (const boundary of inputMap.values()) nextConnections.push({ id: uid('conn'), fromNode: boundary.edge.fromNode, fromPin: boundary.edge.fromPin, toNode: callNode.id, toPin: callInputs[boundary.index].id });
  for (const boundary of outputMap.values()) for (const edge of boundary.edges) nextConnections.push({ id: uid('conn'), fromNode: callNode.id, fromPin: callOutputs[boundary.index].id, toNode: edge.toNode, toPin: edge.toPin });
  if (hasExec) {
    const edge = execIn[0], callIn = callPins.find((item) => item.type === 'exec' && item.direction === 'input'), callThen = callPins.find((item) => item.type === 'exec' && item.direction === 'output');
    if (!callIn || !callThen) return { ok: false, message: 'Не созданы Exec Pins Call Function.' };
    nextConnections.push({ id: uid('conn'), fromNode: edge.fromNode, fromPin: edge.fromPin, toNode: callNode.id, toPin: callIn.id });
    for (const edgeOut of execOut) nextConnections.push({ id: uid('conn'), fromNode: callNode.id, fromPin: callThen.id, toNode: edgeOut.toNode, toPin: edgeOut.toPin });
  }
  const nextNodes = graph.nodes.filter((node) => !ids.has(node.id)).concat(callNode);
  project.update((current) => {
    const updated = { ...current, functions: [...current.functions, fn] };
    if (view === 'event') return { ...updated, eventGraph: { ...current.eventGraph, nodes: nextNodes, connections: nextConnections } };
    return { ...updated, functions: updated.functions.map((item) => item.id === view ? { ...item, nodes: nextNodes, connections: nextConnections } : item) };
  });
  selectedNodeIds.set(new Set([callNode.id]));
  return { ok: true, message: 'Создана функция «' + name + '», свёрнуто нод: ' + nodes.length + '.' };
}
