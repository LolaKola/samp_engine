import { updateActiveGraph } from './graph-context';

export function setPinValue(nodeId: string, pinId: string, value: string) {
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((n) => {
      if (n.id !== nodeId) return n;
      return {
        ...n,
        pinValues: { ...(n.pinValues ?? {}), [pinId]: value }
      };
    }),
    connections
  }));
}

/** Collect all pin defaults from all graphs for codegen */
