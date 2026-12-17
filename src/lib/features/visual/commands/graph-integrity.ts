import { get } from 'svelte/store';

import type {
  Connection,
  GraphFunction,
  GraphNode,
  GraphVariable,
  Pin,
  PinType
} from '../domain/contracts';
import {
  canConnect,
  defaultValueFor,
  makeExecPin,
  uid
} from '../domain/types';
import {
  detailsFocus,
  selectedNodeIds
} from '../state/editor';

export type VisualGraphState = {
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
export function pruneGraphConnections(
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

    if (!canConnect(sourcePin.type, targetPin.type)) {
      return false;
    }

    // Контейнерные ссылки соединяются только с таким же ABI-контрактом.
    // Single, Array и Structure не смешиваются даже при одинаковом базовом PinType.
    if ((sourcePin.containerKind ?? 'single') !== (targetPin.containerKind ?? 'single')) {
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
export function removeGraphNodes(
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
export function syncFunctionNodesInGraph(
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
export function syncVariableNodesInGraph(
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
      ![
        'var_get',
        'var_set',
        'array_add',
        'array_remove_at',
        'array_clear',
        'array_length',
        'array_is_valid_index',
        'array_contains',
        'array_get',
        'array_set',
        'array_add_unique',
        'array_random_index',
        'array_insert',
        'array_swap',
        'array_reverse',
        'array_find_index',
        'array_remove_value',
        'array_shuffle',
        'array_for_each',
        'array_for_each_with_break'
      ].includes(node.kind)
    ) {
      return node;
    }

    const direction: Pin['direction'] =
      node.kind === 'var_get'
        ? 'output'
        : 'input';

    if (
      node.kind === 'array_remove_at' ||
      node.kind === 'array_clear' ||
      node.kind === 'array_length' ||
      node.kind === 'array_is_valid_index' ||
      node.kind === 'array_random_index' ||
      node.kind === 'array_swap' ||
      node.kind === 'array_reverse' ||
      node.kind === 'array_shuffle'
    ) {
      const isArray = variable.containerKind === 'array' ||
        (variable.containerKind === undefined &&
          Number.isInteger(variable.arrayCapacity) &&
          (variable.arrayCapacity ?? 0) > 0);
      const pins = node.pins.map((pin) =>
        pin.direction === 'input' && pin.name.toLowerCase() === 'array'
          ? { ...pin, ...(isArray ? { containerKind: 'array' as const } : { containerKind: undefined }) }
          : pin
      );
      return { ...node, subtitle: variable.name, pins };
    }

    if (node.kind === 'array_for_each' || node.kind === 'array_for_each_with_break') {
      const isArray = variable.containerKind === 'array' ||
        (variable.containerKind === undefined &&
          Number.isInteger(variable.arrayCapacity) &&
          (variable.arrayCapacity ?? 0) > 0);
      const pins = node.pins.map((pin) => {
        if (
          pin.direction === 'output' &&
          (pin.name === 'Element' || pin.name === 'Array Element')
        ) {
          return { ...pin, type: dataType };
        }
        if (pin.direction === 'input' && pin.name.toLowerCase() === 'array') {
          return { ...pin, ...(isArray ? { containerKind: 'array' as const } : { containerKind: undefined }) };
        }
        return pin;
      });
      return { ...node, subtitle: variable.name, pins };
    }

    if (
      node.kind === 'array_contains' ||
      node.kind === 'array_get' ||
      node.kind === 'array_set' ||
      node.kind === 'array_add_unique' ||
      node.kind === 'array_insert' ||
      node.kind === 'array_remove_value' ||
      node.kind === 'array_find_index'
    ) {
      const isArray = variable.containerKind === 'array' ||
        (variable.containerKind === undefined &&
          Number.isInteger(variable.arrayCapacity) &&
          (variable.arrayCapacity ?? 0) > 0);
      const pins = node.pins.map((pin) => {
        if (pin.direction === 'input' && pin.name.toLowerCase() === 'array') {
          return { ...pin, ...(isArray ? { containerKind: 'array' as const } : { containerKind: undefined }) };
        }
        if (
          pin.direction === 'input' &&
          (pin.name === 'Value' || pin.name === 'Item')
        ) {
          return { ...pin, type: dataType };
        }

        if (
          node.kind === 'array_get' &&
          pin.direction === 'output' &&
          pin.name === 'Value'
        ) {
          return { ...pin, type: dataType };
        }

        return pin;
      });

      return { ...node, subtitle: variable.name, pins };
    }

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

    const isArray = variable.containerKind === 'array' ||
      (variable.containerKind === undefined &&
        Number.isInteger(variable.arrayCapacity) &&
        (variable.arrayCapacity ?? 0) > 0);
    const isStructure = variable.containerKind === 'structure' ||
      (variable.containerKind === undefined && Boolean(variable.structureId));
    const nextContainerKind = isArray ? 'array' : isStructure ? 'structure' : undefined;
    const nextPin: Pin = {
      ...previousPin,
      name: variable.name,
      type: dataType,
      ...(nextContainerKind ? { containerKind: nextContainerKind } : { containerKind: undefined })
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

    // Array Set передаёт контейнер целиком, поэтому scalar literal
    // предыдущего режима нужно удалить из pinValues.
    if (isArray && node.kind === 'var_set' && pinValues?.[nextPin.id] !== undefined) {
      const nextPinValues = { ...pinValues };
      delete nextPinValues[nextPin.id];
      pinValues = Object.keys(nextPinValues).length > 0 ? nextPinValues : undefined;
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
export function removeDeletedNodesFromSelection(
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
