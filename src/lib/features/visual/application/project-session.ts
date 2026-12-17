import { get } from 'svelte/store';

import type {
  Connection,
  GraphFunction,
  GraphNode,
  GraphVariable,
  Pin,
  VisualProject
} from '../domain/contracts';
import {
  createEmptyProject,
  makeDataPin,
  makeExecPin,
  uid
} from '../domain/types';
import {
  project,
  replaceProjectWithoutHistory
} from '../state/project';
import { resetVisualEditorState } from '../state/editor';
import { clearVisualClipboard } from '../commands/clipboard';

type VisualGraphDocument = {
  nodes: GraphNode[];
  connections: Connection[];
};

function isArrayVariable(variable: GraphVariable): boolean {
  return variable.containerKind === 'array' ||
    (variable.containerKind === undefined &&
      Number.isInteger(variable.arrayCapacity) &&
      (variable.arrayCapacity ?? 0) > 0);
}

/**
 * Приводит старые Array For Each к каноническому шести-пиновому UE-style контракту.
 * Если старый узел хранил varId вместо Array wire, создаётся явный Variable Get.
 */
function normalizeArrayForEachGraph(
  graph: VisualGraphDocument,
  variables: GraphVariable[]
): VisualGraphDocument {
  const nodes = [...(graph.nodes ?? [])];
  let connections = [...(graph.connections ?? [])];

  for (const node of [...nodes]) {
    if (node.kind !== 'array_for_each') {
      continue;
    }

    const previousArrayPin = node.pins.find((pin) =>
      pin.direction === 'input' &&
      pin.name.toLowerCase() === 'array'
    );
    const arrayPin: Pin = previousArrayPin
      ? {
          ...previousArrayPin,
          name: 'Array',
          type: 'wildcard',
          direction: 'input',
          containerKind: 'array'
        }
      : makeDataPin('input', 'wildcard', 'Array', 'array');

    const alreadyConnected = connections.some((connection) =>
      connection.toNode === node.id &&
      connection.toPin === arrayPin.id
    );
    const legacyVariable = node.varId
      ? variables.find((variable) => variable.id === node.varId)
      : undefined;
    let hasExplicitArraySource = alreadyConnected;

    if (!alreadyConnected && legacyVariable && isArrayVariable(legacyVariable)) {
      const elementType = legacyVariable.type === 'exec'
        ? 'integer'
        : legacyVariable.type;
      const getNodeId = uid('node');
      const getPin = makeDataPin('output', elementType, legacyVariable.name, 'array');
      const getNode: GraphNode = {
        id: getNodeId,
        kind: 'var_get',
        title: 'Get',
        subtitle: legacyVariable.name,
        x: node.x - 280,
        y: node.y,
        varId: legacyVariable.id,
        pins: [getPin],
        pinValues: {}
      };

      nodes.push(getNode);
      connections.push({
        id: uid('conn'),
        fromNode: getNodeId,
        fromPin: getPin.id,
        toNode: node.id,
        toPin: arrayPin.id
      });
      hasExplicitArraySource = true;
    }

    const findPreviousPin = (
      name: string,
      direction: Pin['direction']
    ): Pin | undefined => node.pins.find((pin) =>
      pin.name.toLowerCase() === name.toLowerCase() &&
      pin.direction === direction
    );

    const retainPin = (
      name: string,
      type: Pin['type'],
      direction: Pin['direction'],
      previous?: Pin
    ): Pin => ({
      ...(previous ?? {}),
      id: previous?.id ?? uid('pin'),
      name,
      type,
      direction,
      ...(name === 'Array' ? { containerKind: 'array' as const } : { containerKind: undefined })
    });

    const pins: Pin[] = [
      retainPin('In', 'exec', 'input', findPreviousPin('In', 'input')),
      arrayPin,
      retainPin('Loop Body', 'exec', 'output', findPreviousPin('Loop Body', 'output')),
      retainPin('Element', 'wildcard', 'output', findPreviousPin('Element', 'output')),
      retainPin('Index', 'integer', 'output', findPreviousPin('Index', 'output')),
      retainPin('Completed', 'exec', 'output', findPreviousPin('Completed', 'output'))
    ];

    const validPinIds = new Set(pins.map((pin) => pin.id));
    const pinValues = Object.fromEntries(
      Object.entries(node.pinValues ?? {}).filter(([pinId]) =>
        validPinIds.has(pinId) &&
        pinId !== arrayPin.id
      )
    );
    const normalizedNode: GraphNode = {
      ...node,
      title: 'For Each Loop',
      subtitle: 'Array · тип элемента определяется подключением',
      pins,
      pinValues,
      varId: hasExplicitArraySource ? undefined : node.varId
    };

    const nodeIndex = nodes.findIndex((item) => item.id === node.id);
    if (nodeIndex >= 0) {
      nodes[nodeIndex] = normalizedNode;
    }
  }

  // Удаляем провода к старому Length output и другие ссылки на уже удалённые pins.
  const pinsByNode = new Map(
    nodes.map((node) => [node.id, new Set(node.pins.map((pin) => pin.id))])
  );
  connections = connections.filter((connection) =>
    pinsByNode.get(connection.fromNode)?.has(connection.fromPin) === true &&
    pinsByNode.get(connection.toNode)?.has(connection.toPin) === true
  );

  return { ...graph, nodes, connections };
}

function normalizeVisualProject(data: VisualProject, fallbackName: string): VisualProject {
  const name = data?.name || fallbackName;
  const globals = data?.globals ?? [];
  const emptyGraph = createEmptyProject(name).eventGraph;
  const originalEventGraph = data?.eventGraph ?? emptyGraph;
  const eventGraph = originalEventGraph.nodes.length > 0
    ? originalEventGraph
    : emptyGraph;

  const functions: GraphFunction[] = (data?.functions ?? []).map((fn) => {
    const scopedVariables = [...globals, ...(fn.localVariables ?? [])];
    return {
      ...fn,
      pure: fn.pure === true,
      ...normalizeArrayForEachGraph(fn, scopedVariables)
    };
  });

  return {
    version: 1,
    name,
    globals,
    structs: data?.structs ?? [],
    eventGraph: normalizeArrayForEachGraph(eventGraph, globals),
    functions
  };
}

export function resetVisualProject(name = 'My Gamemode') {
  replaceProjectWithoutHistory(createEmptyProject(name));
  resetVisualEditorState();
  clearVisualClipboard();
}

export function loadProject(data: VisualProject) {
  replaceProjectWithoutHistory(normalizeVisualProject(data, 'main'));
  resetVisualEditorState();
  clearVisualClipboard();
}

export function toJSON(): string {
  return JSON.stringify(get(project), null, 2);
}

export function serializeVisualProject() {
  return get(project);
}

export function loadVisualProject(data: VisualProject) {
  if (!data || data.version == null) return;

  replaceProjectWithoutHistory(normalizeVisualProject(data, 'main'));
  resetVisualEditorState();
  clearVisualClipboard();
}
