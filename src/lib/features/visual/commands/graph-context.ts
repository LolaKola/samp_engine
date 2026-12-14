import type { Connection, GraphNode, VisualProject } from '../domain/contracts';
import { get } from 'svelte/store';

import { project } from '../state/project';
import { currentView, type GraphView } from '../state/editor';

export function getActiveGraph(p: VisualProject, view: GraphView) {
  if (view === 'event') return p.eventGraph;
  const fn = p.functions.find((f) => f.id === view);
  return fn ? { nodes: fn.nodes, connections: fn.connections, annotations: fn.annotations ?? [] } : p.eventGraph;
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
      return { ...p, eventGraph: { ...p.eventGraph, ...next } };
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
