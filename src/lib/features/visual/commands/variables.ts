import { get } from 'svelte/store';

import type { GraphVariable, PinType } from '../domain/contracts';
import {
  defaultValueFor,
  makeDataPin,
  makeExecPin,
  uid
} from '../domain/types';
import { project } from '../state/project';
import {
  currentView,
  detailsFocus,
  selectedVarId
} from '../state/editor';
import {
  removeDeletedNodesFromSelection,
  removeGraphNodes,
  syncVariableNodesInGraph
} from './graph-integrity';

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

/**
 * Создаёт исполняемый Array Node, привязанный к конкретной переменной.
 * Тип Item всегда берётся из типа элемента Array Variable.
 */
export function addArrayOperation(
  variableId: string,
  operation:
    | 'add'
    | 'remove_at'
    | 'clear'
    | 'length'
    | 'is_valid_index'
    | 'contains'
    | 'get'
    | 'set'
    | 'add_unique'
    | 'random_index',
  x?: number,
  y?: number
): string | null {
  const currentProject = get(project);
  const view = get(currentView);
  const variable =
    currentProject.globals.find((item) => item.id === variableId) ??
    currentProject.functions
      .flatMap((fn) => fn.localVariables)
      .find((item) => item.id === variableId);

  if (!variable || !variable.arrayCapacity || variable.arrayCapacity < 1) {
    return null;
  }

  if (variable.scope === 'local' && variable.functionId !== view) {
    return null;
  }

  // Add и Contains используют scalar/string ABI. Составные значения
  // пока доступны для Length, Is Valid Index, Remove At и Clear.
  if (
    (
      operation === 'add' ||
      operation === 'contains' ||
      operation === 'get' ||
      operation === 'set' ||
      operation === 'add_unique'
    ) &&
    !['boolean', 'integer', 'float', 'string'].includes(variable.type)
  ) {
    return null;
  }

  const kindByOperation = {
    add: 'array_add',
    remove_at: 'array_remove_at',
    clear: 'array_clear',
    length: 'array_length',
    is_valid_index: 'array_is_valid_index',
    contains: 'array_contains',
    get: 'array_get',
    set: 'array_set',
    add_unique: 'array_add_unique',
    random_index: 'array_random_index'
  } as const;

  const titleByOperation = {
    add: 'Add',
    remove_at: 'Remove At',
    clear: 'Clear',
    length: 'Length',
    is_valid_index: 'Is Valid Index',
    contains: 'Contains',
    get: 'Get',
    set: 'Set',
    add_unique: 'Add Unique',
    random_index: 'Random Index'
  } as const;

  const kind = kindByOperation[operation];
  const title = titleByOperation[operation];
  const pure = operation === 'length'
    || operation === 'is_valid_index'
    || operation === 'contains'
    || operation === 'get'
    || operation === 'random_index';

  const pins = pure
    ? operation === 'length'
      ? [makeDataPin('output', 'integer', 'Length')]
      : operation === 'is_valid_index'
        ? [
            makeDataPin('input', 'integer', 'Index'),
            makeDataPin('output', 'boolean', 'Valid')
          ]
        : operation === 'contains'
          ? [
              makeDataPin('input', variable.type, 'Value'),
              makeDataPin('output', 'boolean', 'Contains')
            ]
          : operation === 'get'
            ? [
                makeDataPin('input', 'integer', 'Index'),
                makeDataPin('output', variable.type, 'Value')
              ]
            : [makeDataPin('output', 'integer', 'Index')]
    : [
        makeExecPin('input', 'In'),
        ...(operation === 'add' || operation === 'add_unique'
          ? [makeDataPin('input', variable.type, 'Item')]
          : operation === 'remove_at' || operation === 'set'
            ? [
                makeDataPin('input', 'integer', 'Index'),
                ...(operation === 'set'
                  ? [makeDataPin('input', variable.type, 'Value')]
                  : [])
              ]
            : []),
        makeExecPin('output', 'Then')
      ];

  // Сначала разрешаем активный граф и проверяем его существование.
  // Только после этого вычисляем свободную позицию для нового узла.
  const graph = view === 'event'
    ? currentProject.eventGraph
    : currentProject.functions.find((fn) => fn.id === view);

  if (!graph) {
    return null;
  }

  const activeNodes = graph.nodes;
  const placementX = x ?? (
    activeNodes.length > 0
      ? Math.max(...activeNodes.map((item) => item.x + 280)) + 80
      : 160
  );
  const placementY = y ?? (
    activeNodes.length > 0
      ? Math.min(...activeNodes.map((item) => item.y))
      : 120
  );

  const node = {
    id: uid('node'),
    kind,
    title,
    subtitle: variable.name,
    x: placementX,
    y: placementY,
    varId: variable.id,
    pins,
    pinValues: {}
  };

  if (view === 'event') {
    project.update((current) => ({
      ...current,
      eventGraph: {
        ...current.eventGraph,
        nodes: [...current.eventGraph.nodes, node]
      }
    }));
  } else {
    project.update((current) => ({
      ...current,
      functions: current.functions.map((fn) =>
        fn.id === view
          ? { ...fn, nodes: [...fn.nodes, node] }
          : fn
      )
    }));
  }

  return node.id;
}

export function removeVariable(id: string) {
  let removedNodeIds = new Set<string>();

  project.update((p) => {
    // Удаляем Get / Set узлы из Event Graph.
    const eventResult = removeGraphNodes(
      p.eventGraph,
      (node) =>
        node.varId === id &&
        (node.kind === 'var_get' || node.kind === 'var_set' || node.kind.startsWith('array_'))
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
          (node.kind === 'var_get' || node.kind === 'var_set' || node.kind.startsWith('array_'))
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
