import { writable, get } from 'svelte/store';
import {
  type VisualProject,
  type GraphNode,
  type Connection,
  type GraphVariable,
  type GraphFunction,
  type Pin,
  type PinType,
  uid,
  createEmptyProject,
  createFunctionEntryNodes,
  makeExecPin,
  makeDataPin,
  canConnect,
  NODE_LIBRARY,
  defaultValueFor,
  PIN_COLORS
} from './types';
import { generatePawnCode as genPawn } from './codegen';

export type GraphView = 'event' | string;

export const project = writable<VisualProject>(createEmptyProject('My Gamemode'));
const MAX_VISUAL_HISTORY = 100;

const visualUndoStack: VisualProject[] = [];
const visualRedoStack: VisualProject[] = [];

export const canUndoVisual = writable(false);
export const canRedoVisual = writable(false);

let lastProjectSnapshot = get(project);
let applyingVisualHistory = false;

let visualTransactionDepth = 0;
let visualTransactionStart: VisualProject | null = null;

function publishVisualHistory() {
  canUndoVisual.set(visualUndoStack.length > 0);
  canRedoVisual.set(visualRedoStack.length > 0);
}

function pushVisualUndo(snapshot: VisualProject) {
  visualUndoStack.push(snapshot);

  if (visualUndoStack.length > MAX_VISUAL_HISTORY) {
    visualUndoStack.shift();
  }
}

project.subscribe((next) => {
  if (next === lastProjectSnapshot) return;

  const previous = lastProjectSnapshot;
  lastProjectSnapshot = next;

  if (applyingVisualHistory) {
    publishVisualHistory();
    return;
  }

  if (visualTransactionDepth > 0) {
    return;
  }

  pushVisualUndo(previous);
  visualRedoStack.length = 0;

  publishVisualHistory();
});

export function beginVisualHistoryTransaction() {
  if (visualTransactionDepth === 0) {
    visualTransactionStart = lastProjectSnapshot;
  }

  visualTransactionDepth++;
}

export function endVisualHistoryTransaction() {
  if (visualTransactionDepth === 0) return;

  visualTransactionDepth--;

  if (visualTransactionDepth !== 0) return;

  const before = visualTransactionStart;
  visualTransactionStart = null;

  if (before && before !== lastProjectSnapshot) {
    pushVisualUndo(before);
    visualRedoStack.length = 0;
  }

  publishVisualHistory();
}

function resetVisualHistory() {
  visualUndoStack.length = 0;
  visualRedoStack.length = 0;

  visualTransactionDepth = 0;
  visualTransactionStart = null;

  lastProjectSnapshot = get(project);

  publishVisualHistory();
}

function replaceProjectWithoutHistory(next: VisualProject) {
  applyingVisualHistory = true;
  project.set(next);
  applyingVisualHistory = false;

  resetVisualHistory();
}

export function undoVisual(): boolean {
  if (visualTransactionDepth > 0) return false;

  const snapshot = visualUndoStack.pop();

  if (!snapshot) return false;

  visualRedoStack.push(get(project));

  applyingVisualHistory = true;
  project.set(snapshot);
  applyingVisualHistory = false;

  lastProjectSnapshot = snapshot;
  publishVisualHistory();

  return true;
}

export function redoVisual(): boolean {
  if (visualTransactionDepth > 0) return false;

  const snapshot = visualRedoStack.pop();

  if (!snapshot) return false;

  pushVisualUndo(get(project));

  applyingVisualHistory = true;
  project.set(snapshot);
  applyingVisualHistory = false;

  lastProjectSnapshot = snapshot;
  publishVisualHistory();

  return true;
}
export const currentView = writable<GraphView>('event');
export const selectedNodeIds = writable<Set<string>>(new Set());
export const selectedVarId = writable<string | null>(null);
export const selectedFnId = writable<string | null>(null);
/** What details panel prioritizes: node | var | fn */
export const detailsFocus = writable<'node' | 'var' | 'fn' | null>(null);

export const camera = writable({ x: 0, y: 0, zoom: 1 });

export const linking = writable<{
  fromNode: string;
  fromPin: string;
  pinType: PinType;
  direction: 'input' | 'output';
  mouseX: number;
  mouseY: number;
} | null>(null);

function resetVisualEditorState() {
  currentView.set('event');
  selectedNodeIds.set(new Set());
  selectedVarId.set(null);
  selectedFnId.set(null);
  detailsFocus.set(null);
  camera.set({ x: 0, y: 0, zoom: 1 });
  linking.set(null);
}

export function resetVisualProject(name = 'My Gamemode') {
  replaceProjectWithoutHistory(createEmptyProject(name));
  resetVisualEditorState();
}

export function getActiveGraph(p: VisualProject, view: GraphView) {
  if (view === 'event') return p.eventGraph;
  const fn = p.functions.find((f) => f.id === view);
  return fn ? { nodes: fn.nodes, connections: fn.connections } : p.eventGraph;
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
      return { ...p, eventGraph: next };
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

export function selectNodes(ids: Set<string>, additive = false) {
  if (additive) {
    const next = new Set(get(selectedNodeIds));
    for (const id of ids) {
      if (next.has(id)) next.delete(id);
      else next.add(id);
    }
    selectedNodeIds.set(next);
  } else {
    selectedNodeIds.set(ids);
  }
  if (ids.size > 0 || get(selectedNodeIds).size > 0) {
    detailsFocus.set('node');
    selectedVarId.set(null);
  }
}

export function focusVariable(id: string) {
  selectedVarId.set(id);
  selectedFnId.set(null);
  selectedNodeIds.set(new Set());
  detailsFocus.set('var');
}

export function selectFunction(id: string) {
  selectedFnId.set(id);
  selectedVarId.set(null);
  selectedNodeIds.set(new Set());
  detailsFocus.set('fn');
}

export function focusFunction(id: string) {
  selectFunction(id);
  currentView.set(id);
}

export function addNodeFromTemplate(kind: string, x: number, y: number) {
  const tpl = NODE_LIBRARY.find((t) => t.kind === kind);
  if (!tpl) return;

  let pins = tpl.pins();
  let title = tpl.title;
  let subtitle = tpl.subtitle;

  // Return node picks up current function outputs
  if (kind === 'return') {
    const p = get(project);
    const view = get(currentView);
    const fn = view !== 'event' ? p.functions.find((f) => f.id === view) : undefined;
    pins = [
      makeExecPin('input', 'In'),
      ...(fn?.outputs.map((op) => makeDataPin('input', op.type, op.name)) ?? [])
    ];
    subtitle = fn?.name;
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: tpl.kind,
    title,
    subtitle,
    x,
    y,
    pins,
    pinValues: {}
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addVariableGet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  // UE5-style pure Get node: compact, title Get, subtitle var name
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_get',
    title: 'Get',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [makeDataPin('output', t, v.name)]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addVariableSet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_set',
    title: 'Set',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [
      makeExecPin('input', 'In'),
      makeDataPin('input', t, v.name),
      makeExecPin('output', 'Then')
    ]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addFunctionCall(fnId: string, x: number, y: number) {
  const p = get(project);
  const fn = p.functions.find((f) => f.id === fnId);
  if (!fn) return;
  const pins: Pin[] = [
    makeExecPin('input', 'In'),
    ...fn.inputs.map((ip) => makeDataPin('input', ip.type, ip.name)),
    makeExecPin('output', 'Then'),
    ...fn.outputs.map((op) => makeDataPin('output', op.type, op.name))
  ];
  const node: GraphNode = {
    id: uid('node'),
    kind: 'call',
    title: fn.name,
    subtitle: 'Function',
    x,
    y,
    functionId: fn.id,
    pins
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function moveNodes(ids: Set<string>, dx: number, dy: number) {
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((n) =>
      ids.has(n.id) ? { ...n, x: n.x + dx, y: n.y + dy } : n
    ),
    connections
  }));
}

export function deleteSelected() {
  const ids = get(selectedNodeIds);
  if (ids.size === 0) return;
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.filter((n) => !ids.has(n.id)),
    connections: connections.filter(
      (c) => !ids.has(c.fromNode) && !ids.has(c.toNode)
    )
  }));
  selectedNodeIds.set(new Set());
}

/** Remove connection attached to a pin (Alt+LMB on pin) */
export function disconnectPin(nodeId: string, pinId: string) {
  updateActiveGraph((nodes, connections) => ({
    nodes,
    connections: connections.filter(
      (c) =>
        !(
          (c.fromNode === nodeId && c.fromPin === pinId) ||
          (c.toNode === nodeId && c.toPin === pinId)
        )
    )
  }));
}

export function tryConnect(
  fromNode: string,
  fromPin: string,
  toNode: string,
  toPin: string
) {
  if (fromNode === toNode) return false;
  const view = get(currentView);
  const p = get(project);
  const graph = getActiveGraph(p, view);
  const a = graph.nodes.find((n) => n.id === fromNode);
  const b = graph.nodes.find((n) => n.id === toNode);
  if (!a || !b) return false;
  const pinA = a.pins.find((x) => x.id === fromPin);
  const pinB = b.pins.find((x) => x.id === toPin);
  if (!pinA || !pinB) return false;
  if (pinA.direction === pinB.direction) return false;
  if (!canConnect(pinA.type, pinB.type)) return false;

  let fn = fromNode,
    fp = fromPin,
    tn = toNode,
    tp = toPin;
  if (pinA.direction === 'input') {
    fn = toNode;
    fp = toPin;
    tn = fromNode;
    tp = fromPin;
  }

  updateActiveGraph((nodes, connections) => ({
    nodes,
    connections: [
      ...connections.filter((c) => !(c.toNode === tn && c.toPin === tp)),
      { id: uid('conn'), fromNode: fn, fromPin: fp, toNode: tn, toPin: tp }
    ]
  }));
  return true;
}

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
  project.update((p) => ({
    ...p,
    globals: p.globals.filter((g) => g.id !== id),
    functions: p.functions.map((f) => ({
      ...f,
      localVariables: f.localVariables.filter((l) => l.id !== id)
    }))
  }));
  if (get(selectedVarId) === id) {
    selectedVarId.set(null);
    detailsFocus.set(null);
  }
}

export function updateVariable(id: string, patch: Partial<GraphVariable>) {
  project.update((p) => ({
    ...p,
    globals: p.globals.map((g) => (g.id === id ? { ...g, ...patch } : g)),
    functions: p.functions.map((f) => ({
      ...f,
      localVariables: f.localVariables.map((l) =>
        l.id === id ? { ...l, ...patch } : l
      )
    }))
  }));
}

export function addFunction(name: string) {
  const id = uid('fn');
  const fn: GraphFunction = {
    id,
    name,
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
  project.update((p) => ({
    ...p,
    functions: p.functions.filter((f) => f.id !== id)
  }));
  if (get(currentView) === id) currentView.set('event');
  if (get(selectedFnId) === id) {
    selectedFnId.set(null);
    detailsFocus.set(null);
  }
}

export function updateFunctionMeta(
  id: string,
  patch: Partial<Pick<GraphFunction, 'name' | 'inputs' | 'outputs'>>
) {
  project.update((p) => ({
    ...p,
    functions: p.functions.map((f) => {
      if (f.id !== id) return f;
      const next = { ...f, ...patch };
      if (patch.inputs || patch.outputs || patch.name) {
        next.nodes = next.nodes.map((n) => {
          if (n.kind === 'entry') {
            return {
              ...n,
              title: next.name,
              subtitle: 'Entry',
              pins: [
                makeExecPin('output', 'Then'),
                ...(next.inputs || f.inputs).map((ip) =>
                  makeDataPin('output', ip.type, ip.name)
                )
              ]
            };
          }
          if (n.kind === 'return') {
            return {
              ...n,
              title: 'Return',
              subtitle: next.name,
              pins: [
                makeExecPin('input', 'In'),
                ...(next.outputs || f.outputs).map((op) =>
                  makeDataPin('input', op.type, op.name)
                )
              ]
            };
          }
          return n;
        });
      }
      return next;
    })
  }));
}

export function loadProject(data: VisualProject) {
  const next = {
    version: 1 as const,
    name: data?.name || 'main',
    globals: data?.globals || [],
    eventGraph: data?.eventGraph || { nodes: [], connections: [] },
    functions: data?.functions || []
  };
  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }
  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
}

export function toJSON(): string {
  return JSON.stringify(get(project), null, 2);
}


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
export function collectPinDefaults(): Record<string, string> {
  const p = get(project);
  const out: Record<string, string> = {};
  const take = (nodes: GraphNode[]) => {
    for (const n of nodes) {
      if (!n.pinValues) continue;
      for (const [pid, val] of Object.entries(n.pinValues)) {
        out[pid] = val;
      }
    }
  };
  take(p.eventGraph.nodes);
  for (const f of p.functions) take(f.nodes);
  return out;
}

export function generatePawnCode(): string {
  return genPawn(get(project), collectPinDefaults());
}



export function serializeVisualProject() {
  return get(project);
}

export function loadVisualProject(data: VisualProject) {
  if (!data || data.version == null) return;

  const next: VisualProject = {
    version: 1,
    name: data.name || 'main',
    globals: data.globals || [],
    eventGraph: data.eventGraph || { nodes: [], connections: [] },
    functions: data.functions || []
  };

  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }

  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
}

// Seed default events if graph empty

export function addNativeCall(
  name: string,
  returnType: string,
  params: { name: string; type_hint: string; is_ref?: boolean; is_const?: boolean }[],
  x: number,
  y: number
) {
  const mapType = (h: string): PinType => {
    if (h === 'float') return 'float';
    if (h === 'boolean') return 'boolean';
    if (h === 'string') return 'string';
    if (h === 'vector') return 'vector';
    return 'integer';
  };

  const inputs = params.filter((p) => p.type_hint !== 'varargs' && !p.is_ref);
  const refOuts = params.filter((p) => p.is_ref && p.type_hint !== 'varargs');

  const pins: Pin[] = [
    makeExecPin('input', 'In'),
    ...inputs.map((p) => makeDataPin('input', mapType(p.type_hint), p.name)),
    makeExecPin('output', 'Then'),
    ...refOuts.map((p) => makeDataPin('output', mapType(p.type_hint), p.name))
  ];

  // integer/bool return as success pin when useful
  const rt = mapType(returnType || 'integer');
  if (rt === 'boolean' || rt === 'float' || rt === 'string') {
    pins.push(makeDataPin('output', rt, 'ReturnValue'));
  } else if (refOuts.length === 0) {
    pins.push(makeDataPin('output', 'integer', 'ReturnValue'));
  } else {
    // e.g. GetPlayerPos — still expose success
    pins.push(makeDataPin('output', 'integer', 'Success'));
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: 'call',
    title: name,
    subtitle: 'native',
    x,
    y,
    pins,
    pinValues: {}
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}


export { PIN_COLORS };
