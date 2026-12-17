import { get } from 'svelte/store';

import type { GraphVariable, Pin, PinType } from '../domain/contracts';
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
        containerKind: 'single',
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
                containerKind: 'single',
                defaultValue: defaultValueFor(type)
              }
            ]
          }
        : f
    )
  }));
}

/**
 * Все поддерживаемые bounded Blueprint Array Operations.
 * Операции делятся на Exec mutation и Pure Data expressions.
 */
export type ArrayOperationKind =
  | 'add' | 'remove_at' | 'clear' | 'length' | 'is_valid_index'
  | 'contains' | 'get' | 'set' | 'add_unique' | 'random_index'
  | 'insert' | 'swap' | 'reverse' | 'find_index' | 'remove_value' | 'shuffle' | 'for_each' | 'for_each_with_break';

/**
 * Создаёт функциональную Array Operation независимо от объявленных переменных.
 * Array handle подключается отдельным Data Pin; Rust Lowering извлекает Variable ID
 * из подключённого Array Variable Get и выводит тип элемента по его Output Pin.
 */
export function addArrayOperation(
  operation: ArrayOperationKind,
  x?: number,
  y?: number
): string | null {
  const currentProject = get(project);
  const view = get(currentView);

  const kindByOperation: Record<ArrayOperationKind, string> = {
    add: 'array_add',
    remove_at: 'array_remove_at',
    clear: 'array_clear',
    length: 'array_length',
    is_valid_index: 'array_is_valid_index',
    contains: 'array_contains',
    get: 'array_get',
    set: 'array_set',
    add_unique: 'array_add_unique',
    random_index: 'array_random_index',
    insert: 'array_insert',
    swap: 'array_swap',
    reverse: 'array_reverse',
    find_index: 'array_find_index',
    remove_value: 'array_remove_value',
    shuffle: 'array_shuffle',
    for_each: 'array_for_each',
    for_each_with_break: 'array_for_each_with_break'
  };

  const titleByOperation: Record<ArrayOperationKind, string> = {
    add: 'Add',
    remove_at: 'Remove At',
    clear: 'Clear',
    length: 'Length',
    is_valid_index: 'Is Valid Index',
    contains: 'Contains',
    get: 'Get',
    set: 'Set',
    add_unique: 'Add Unique',
    random_index: 'Random Index',
    insert: 'Insert',
    swap: 'Swap',
    reverse: 'Reverse',
    find_index: 'Find Index',
    remove_value: 'Remove Item',
    shuffle: 'Shuffle',
    for_each: 'For Each Loop',
    for_each_with_break: 'For Each Loop With Break'
  };

  const kind = kindByOperation[operation];
  const title = titleByOperation[operation];
  const pure = [
    'length',
    'is_valid_index',
    'contains',
    'get',
    'random_index',
    'find_index'
  ].includes(operation);

  // Wildcard разрешается Rust Lowering по типу подключённого Array.
  // Это позволяет сначала создать операцию, а затем выбрать массив проводом.
  const elementInput = (name: string) => makeDataPin('input', 'wildcard', name);
  const elementOutput = (name: string) => makeDataPin('output', 'wildcard', name);
  const arrayInput = () => makeDataPin('input', 'wildcard', 'Array', 'array');
  const pins: Pin[] = [];

  if (pure) {
    // Pure-ноды не имеют Exec: сначала ссылка на Array, затем параметры и результат.
    pins.push(arrayInput());

    switch (operation) {
      case 'length':
        pins.push(makeDataPin('output', 'integer', 'Length'));
        break;
      case 'is_valid_index':
        pins.push(
          makeDataPin('input', 'integer', 'Index'),
          makeDataPin('output', 'boolean', 'Valid')
        );
        break;
      case 'contains':
        pins.push(elementInput('Value'), makeDataPin('output', 'boolean', 'Contains'));
        break;
      case 'get':
        pins.push(makeDataPin('input', 'integer', 'Index'), elementOutput('Value'));
        break;
      case 'find_index':
        pins.push(elementInput('Value'), makeDataPin('output', 'integer', 'Index'));
        break;
      case 'random_index':
        pins.push(makeDataPin('output', 'integer', 'Index'));
        break;
    }
  } else if (operation === 'for_each' || operation === 'for_each_with_break') {
    // Обычный For Each и его breakable-вариант имеют разные публичные ABI.
    // Вход Break — отдельный Exec Input, а не переиспользование общего LoopBreak.
    pins.push(
      makeExecPin('input', 'In'),
      arrayInput(),
      ...(operation === 'for_each_with_break' ? [makeExecPin('input', 'Break')] : []),
      makeExecPin('output', 'Loop Body'),
      elementOutput(operation === 'for_each_with_break' ? 'Array Element' : 'Element'),
      makeDataPin('output', 'integer', operation === 'for_each_with_break' ? 'Array Index' : 'Index'),
      makeExecPin('output', 'Completed')
    );
  } else {
    // Все изменяющие операции — impure: Exec In -> Array -> параметры -> Then.
    pins.push(makeExecPin('input', 'In'), arrayInput());

    switch (operation) {
      case 'add':
      case 'add_unique':
        pins.push(elementInput('Item'));
        break;
      case 'remove_at':
        pins.push(makeDataPin('input', 'integer', 'Index'));
        break;
      case 'set':
        pins.push(makeDataPin('input', 'integer', 'Index'), elementInput('Value'));
        break;
      case 'insert':
        pins.push(makeDataPin('input', 'integer', 'Index'), elementInput('Item'));
        break;
      case 'swap':
        pins.push(
          makeDataPin('input', 'integer', 'First Index'),
          makeDataPin('input', 'integer', 'Second Index')
        );
        break;
      case 'remove_value':
        pins.push(elementInput('Value'));
        break;
      case 'clear':
      case 'reverse':
      case 'shuffle':
        break;
    }

    pins.push(makeExecPin('output', 'Then'));
  }

  const graph = view === 'event'
    ? currentProject.eventGraph
    : currentProject.functions.find((fn) => fn.id === view);

  if (!graph) return null;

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
    subtitle: 'Array · тип элемента определяется подключением',
    x: placementX,
    y: placementY,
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
        fn.id === view ? { ...fn, nodes: [...fn.nodes, node] } : fn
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
