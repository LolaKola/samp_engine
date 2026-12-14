import { get } from 'svelte/store';

import type {
  Connection,
  GraphFunction,
  GraphNode,
  Pin
} from '../domain/contracts';
import {
  createFunctionEntryNodes,
  uid
} from '../domain/types';
import { project } from '../state/project';
import {
  currentView,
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
