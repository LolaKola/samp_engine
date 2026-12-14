import { get } from 'svelte/store';

import type { GraphVariable, PinType } from '../domain/contracts';
import {
  defaultValueFor,
  uid
} from '../domain/types';
import { project } from '../state/project';
import {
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
