import type { Connection, GraphNode, VisualProject } from '../domain/contracts';
import { get } from 'svelte/store';

import { project } from '../state/project';
import { currentView, nestedGraphPath, type GraphView } from '../state/editor';

type ActiveGraph = {
  nodes: GraphNode[];
  connections: Connection[];
  annotations?: VisualProject['eventGraph']['annotations'];
};

function getRootGraph(p: VisualProject, view: GraphView): ActiveGraph {
  if (view === 'event') return p.eventGraph;
  if (view.startsWith('macro:')) {
    const macroId = view.slice('macro:'.length);
    const macro = p.macros?.find((item) => item.id === macroId);
    return macro ? { nodes: macro.nodes, connections: macro.connections, annotations: macro.annotations ?? [] } : { nodes: [], connections: [], annotations: [] };
  }
  const fn = p.functions.find((item) => item.id === view);
  return fn ? { nodes: fn.nodes, connections: fn.connections, annotations: fn.annotations ?? [] } : p.eventGraph;
}

/** Получает текущий вложенный граф по цепочке Collapse Node ID. */
export function getActiveGraph(p: VisualProject, view: GraphView): ActiveGraph {
  let graph = getRootGraph(p, view);
  for (const nodeId of get(nestedGraphPath)) {
    const container = graph.nodes.find((node) => node.id === nodeId);
    if (!container?.nestedGraph) {
      return { nodes: [], connections: [], annotations: [] };
    }
    graph = {
      nodes: container.nestedGraph.nodes,
      connections: container.nestedGraph.connections,
      annotations: []
    };
  }
  return graph;
}

/** Обновляет только активный граф, включая его вложенный путь. */
export function updateActiveGraph(
  updater: (nodes: GraphNode[], connections: Connection[]) => {
    nodes: GraphNode[];
    connections: Connection[];
  }
): void {
  const view = get(currentView);
  const path = get(nestedGraphPath);
  project.update((p) => {
    const updateRoot = (root: ActiveGraph): ActiveGraph => {
      if (path.length === 0) return updater(root.nodes, root.connections);
      const [containerId, ...remainingPath] = path;
      let changed = false;
      const nodes = root.nodes.map((node) => {
        if (node.id !== containerId || !node.nestedGraph) return node;
        const nested = updateAtPath(node.nestedGraph, remainingPath, updater);
        if (!nested.updated) return node;
        changed = true;
        return { ...node, nestedGraph: nested.graph };
      });
      return changed ? { ...root, nodes } : root;
    };

    if (view === 'event') {
      const updated = updateRoot(p.eventGraph);
      return { ...p, eventGraph: { ...p.eventGraph, ...updated } };
    }
    if (view.startsWith('macro:')) {
      const macroId = view.slice('macro:'.length);
      return { ...p, macros: (p.macros ?? []).map((macro) => macro.id === macroId ? { ...macro, ...updateRoot(macro) } : macro) };
    }
    return {
      ...p,
      functions: p.functions.map((fn) => {
        if (fn.id !== view) return fn;
        return { ...fn, ...updateRoot(fn) };
      })
    };
  });
}

function updateAtPath(
  graph: { nodes: GraphNode[]; connections: Connection[] },
  path: string[],
  updater: (nodes: GraphNode[], connections: Connection[]) => {
    nodes: GraphNode[];
    connections: Connection[];
  }
): { graph: { nodes: GraphNode[]; connections: Connection[] }; updated: boolean } {
  if (path.length === 0) {
    return { graph: updater(graph.nodes, graph.connections), updated: true };
  }
  const [containerId, ...remainingPath] = path;
  let updated = false;
  const nodes = graph.nodes.map((node) => {
    if (node.id !== containerId || !node.nestedGraph) return node;
    const nested = updateAtPath(node.nestedGraph, remainingPath, updater);
    if (!nested.updated) return node;
    updated = true;
    return { ...node, nestedGraph: nested.graph };
  });
  return { graph: updated ? { ...graph, nodes } : graph, updated };
}
