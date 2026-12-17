import { get } from 'svelte/store';

import type { Connection, GraphNode, GraphStruct, GraphStructField, Pin, PinType, VisualProject } from '../domain/contracts';
import { defaultStructFieldValue, makeDataPin, makeExecPin, uid } from '../domain/types';
import { currentView } from '../state/editor';
import { beginVisualHistoryTransaction, endVisualHistoryTransaction, project } from '../state/project';
import { updateActiveGraph } from './graph-context';
import { selectNodes } from './selection';

/** Создаёт типизированный Structure Handle для передачи экземпляра между нодами. */
function makeStructureHandlePin(direction: 'input' | 'output', structureId: string): Pin {
  return { ...makeDataPin(direction, 'integer', 'Structure', 'structure'), structureId };
}

/** Создаёт Blueprint Struct с одним типизированным полем. */
export function addBlueprintStruct(name = 'NewStruct'): string {
  const id = uid('struct');
  const field: GraphStructField = { id: uid('field'), name: 'Value', type: 'integer' };
  project.update((current) => ({ ...current, structs: [...(current.structs ?? []), { id, name, fields: [field] }] }));
  return id;
}

/** Обновляет имя структуры, сохраняя стабильный ID. */
export function updateBlueprintStruct(id: string, patch: Partial<Pick<GraphStruct, 'name'>>): void {
  project.update((current) => {
    const structs = (current.structs ?? []).map((structure) => structure.id === id ? { ...structure, ...patch, id: structure.id } : structure);
    const structure = structs.find((item) => item.id === id);
    // Переименование синхронно обновляет заголовки Make/Break во всех графах.
    return structure ? synchronizeProjectStructNodes({ ...current, structs }, structure) : { ...current, structs };
  });
}

/** Синхронизирует пины Make/Break после добавления или изменения полей. */
export function addBlueprintStructField(structId: string): void {
  project.update((current) => {
    const structs = (current.structs ?? []).map((structure) => structure.id === structId ? { ...structure, fields: [...structure.fields, { id: uid('field'), name: `Field${structure.fields.length + 1}`, type: 'integer' as const }] } : structure);
    const structure = structs.find((item) => item.id === structId);
    return structure ? synchronizeProjectStructNodes({ ...current, structs }, structure) : { ...current, structs };
  });
}

/** Меняет имя или тип поля без изменения его стабильного ID. */
export function updateBlueprintStructField(structId: string, fieldId: string, patch: Partial<Pick<GraphStructField, 'name' | 'type' | 'defaultValue'>>): void {
  project.update((current) => {
    const structs = (current.structs ?? []).map((structure) => structure.id !== structId ? structure : { ...structure, fields: structure.fields.map((field) => field.id === fieldId ? { ...field, ...patch, id: field.id } : field) });
    const structure = structs.find((item) => item.id === structId);
    return structure ? synchronizeProjectStructNodes({ ...current, structs }, structure) : { ...current, structs };
  });
}

/** Удаляет поле, его пины и соединения, сохраняя остальные поля по стабильным ID. */
export function removeBlueprintStructField(structId: string, fieldId: string): void {
  project.update((current) => {
    const existing = (current.structs ?? []).find((item) => item.id === structId);
    if (!existing || existing.fields.length <= 1) return current;
    const structs = (current.structs ?? []).map((item) => item.id === structId ? { ...item, fields: item.fields.filter((field) => field.id !== fieldId) } : item);
    const structure = structs.find((item) => item.id === structId);
    return structure ? synchronizeProjectStructNodes({ ...current, structs }, structure) : { ...current, structs };
  });
}

function variableIdsForStructure(current: VisualProject, structureId: string): Set<string> {
  return new Set([...current.globals, ...current.functions.flatMap((fn) => fn.localVariables)].filter((variable) => variable.structureId === structureId).map((variable) => variable.id));
}

function synchronizeNode(node: GraphNode, structure: GraphStruct): GraphNode | null {
  const pinValues = { ...(node.pinValues ?? {}) };
  if (node.kind === 'struct_get' || node.kind === 'struct_set') {
    const field = structure.fields.find((item) => item.id === pinValues.__structFieldId);
    if (!field) return null;
    const pins = node.pins.map((pin) => {
      if (node.kind === 'struct_get' && pin.direction === 'output' && pin.type !== 'exec') return { ...pin, name: field.name, type: field.type };
      if (node.kind === 'struct_set' && pin.direction === 'input' && pin.name === 'Value') return { ...pin, type: field.type };
      return pin;
    });
    return { ...node, title: node.kind === 'struct_get' ? `Get ${field.name}` : `Set ${field.name}`, pins };
  }
  if (node.kind !== 'struct_make' && node.kind !== 'struct_break') return node;

  const direction = node.kind === 'struct_make' ? 'input' : 'output';
  const executionPins = node.pins.filter((pin) => pin.type === 'exec');
  const previous = new Map<string, Pin>();
  const previousDefaults = new Map<string, string>();
  for (const pin of node.pins) {
    const fieldId = pinValues[`__structFieldId:${pin.id}`];
    if (fieldId) previous.set(fieldId, pin);
    const previousDefault = pinValues[`__structFieldDefault:${pin.id}`];
    if (previousDefault !== undefined) previousDefaults.set(pin.id, previousDefault);
    delete pinValues[`__structFieldId:${pin.id}`];
    delete pinValues[`__structFieldDefault:${pin.id}`];
  }
  const fieldPins = structure.fields.map((field) => {
    const oldPin = previous.get(field.id);
    const pin = oldPin ? { ...oldPin, name: field.name, type: field.type } : makeDataPin(direction, field.type, field.name);
    pinValues[`__structFieldId:${pin.id}`] = field.id;
    if (node.kind === 'struct_make') {
      const nextDefault = defaultStructFieldValue(field.type, field.defaultValue);
      const defaultKey = `__structFieldDefault:${pin.id}`;
      const previousDefault = oldPin ? previousDefaults.get(oldPin.id) : undefined;
      const previousLiteral = pinValues[pin.id];
      // Автоматическое значение обновляется, пользовательский literal сохраняется.
      if (previousLiteral === undefined || previousLiteral === previousDefault) pinValues[pin.id] = nextDefault;
      pinValues[defaultKey] = nextDefault;
    }
    return pin;
  });
  const indexPin = node.pins.find((pin) => pin.name === 'Index' && pin.direction === 'input' && pin.type === 'integer');
  const pins = node.kind === 'struct_make'
    ? [executionPins.find((pin) => pin.direction === 'input') ?? makeExecPin('input', 'In'), ...(indexPin ? [indexPin] : []), ...fieldPins, executionPins.find((pin) => pin.direction === 'output') ?? makeExecPin('output', 'Then')]
    : [...(indexPin ? [indexPin] : []), ...fieldPins];
  return { ...node, title: node.kind === 'struct_make' ? `Make ${structure.name}` : `Break ${structure.name}`, pins, pinValues };
}

function synchronizeGraph(nodes: GraphNode[], connections: Connection[], variableIds: Set<string>, structure: GraphStruct) {
  const nextNodes: GraphNode[] = [];
  const removed = new Set<string>();
  for (const node of nodes) {
    const hasTypedHandle = node.pins.some((pin) => pin.containerKind === 'structure' && pin.structureId === structure.id);
    const hasLegacyVariable = Boolean(node.varId && variableIds.has(node.varId));
    if (!['struct_get', 'struct_set', 'struct_make', 'struct_break'].includes(node.kind) || (!hasTypedHandle && !hasLegacyVariable)) { nextNodes.push(node); continue; }
    const next = synchronizeNode(node, structure);
    if (next) nextNodes.push(next); else removed.add(node.id);
  }
  const pinsByNode = new Map<string, Map<string, Pin>>();
  for (const node of nextNodes) pinsByNode.set(node.id, new Map(node.pins.map((pin) => [pin.id, pin] as const)));
  const nextConnections = connections.filter((connection) => {
    if (removed.has(connection.fromNode) || removed.has(connection.toNode)) return false;
    const output = pinsByNode.get(connection.fromNode)?.get(connection.fromPin);
    const input = pinsByNode.get(connection.toNode)?.get(connection.toPin);
    if (!output || !input || output.direction !== 'output' || input.direction !== 'input') return false;
    return output.type === input.type || output.type === 'wildcard' || input.type === 'wildcard';
  });
  return { nodes: nextNodes, connections: nextConnections };
}

function synchronizeProjectStructNodes(current: VisualProject, structure: GraphStruct): VisualProject {
  const variableIds = variableIdsForStructure(current, structure.id);
  const eventGraph = synchronizeGraph(current.eventGraph.nodes, current.eventGraph.connections, variableIds, structure);
  return { ...current, eventGraph: { ...current.eventGraph, ...eventGraph }, functions: current.functions.map((fn) => ({ ...fn, ...synchronizeGraph(fn.nodes, fn.connections, variableIds, structure) })) };
}

function activeStructureContext(variableId: string, structureId: string) {
  const current = get(project);
  const view = get(currentView);
  const activeFunction = view === 'event' ? undefined : current.functions.find((fn) => fn.id === view);
  const variable = [...current.globals, ...(activeFunction?.localVariables ?? [])].find((item) => item.id === variableId);
  const structure = current.structs?.find((item) => item.id === structureId);
  if (!variable || variable.structureId !== structureId || !structure || structure.fields.length === 0) return null;
  if (variable.scope === 'local' && variable.functionId !== view) return null;
  return { variable, structure };
}

function addStructNode(node: GraphNode): string {
  beginVisualHistoryTransaction();
  try {
    updateActiveGraph((nodes, connections) => ({ nodes: [...nodes, node], connections }));
    selectNodes(new Set([node.id]));
  } finally {
    endVisualHistoryTransaction();
  }
  return node.id;
}

/** Создаёт Struct Get: Data Output с типом выбранного поля. */
export function createBlueprintStructGetNode(variableId: string, structureId: string, fieldId: string, x = 320, y = 180): string | null {
  const context = activeStructureContext(variableId, structureId);
  const field = context?.structure.fields.find((item) => item.id === fieldId);
  if (!context || !field) return null;
  const pins = [makeStructureHandlePin('input', structureId), ...(context.variable.arrayCapacity ? [makeDataPin('input', 'integer', 'Index')] : []), makeDataPin('output', field.type, field.name)];
  return addStructNode({ id: uid('node'), kind: 'struct_get', title: `Get ${field.name}`, x, y, pins, pinValues: { __structFieldId: fieldId } });
}

/** Создаёт Struct Set: Exec In/Then и типизированный Value Input. */
export function createBlueprintStructSetNode(variableId: string, structureId: string, fieldId: string, x = 520, y = 180): string | null {
  const context = activeStructureContext(variableId, structureId);
  const field = context?.structure.fields.find((item) => item.id === fieldId);
  if (!context || !field) return null;
  const value = makeDataPin('input', field.type, 'Value');
  const index = context.variable.arrayCapacity ? makeDataPin('input', 'integer', 'Index') : undefined;
  return addStructNode({ id: uid('node'), kind: 'struct_set', title: `Set ${field.name}`, x, y, pins: [makeExecPin('input', 'In'), makeStructureHandlePin('input', structureId), ...(index ? [index] : []), value, makeExecPin('output', 'Then')], pinValues: { __structFieldId: fieldId } });
}

/** Make Struct материализует все входные поля в выбранном экземпляре через Exec. */
export function createBlueprintStructMakeNode(variableId: string, structureId: string, x = 720, y = 180): string | null {
  const context = activeStructureContext(variableId, structureId);
  if (!context) return null;
  const pins: Pin[] = [makeExecPin('input', 'In')];
  if (context.variable.arrayCapacity) pins.push(makeDataPin('input', 'integer', 'Index'));
  const pinValues: Record<string, string> = {};
  for (const field of context.structure.fields) {
    const pin = makeDataPin('input', field.type, field.name);
    pins.push(pin);
    pinValues[`__structFieldId:${pin.id}`] = field.id;
    const defaultValue = defaultStructFieldValue(field.type, field.defaultValue);
    pinValues[pin.id] = defaultValue;
    pinValues[`__structFieldDefault:${pin.id}`] = defaultValue;
  }
  pins.push(makeExecPin('output', 'Then'));
  return addStructNode({ id: uid('node'), kind: 'struct_make', title: `Make ${context.structure.name}`, x, y, pins, varId: variableId, pinValues });
}

/** Break Struct раскрывает экземпляр в независимые типизированные Data Outputs. */
export function createBlueprintStructBreakNode(variableId: string, structureId: string, x = 920, y = 180): string | null {
  const context = activeStructureContext(variableId, structureId);
  if (!context) return null;
  const pins: Pin[] = [makeStructureHandlePin('input', structureId), ...(context.variable.arrayCapacity ? [makeDataPin('input', 'integer', 'Index')] : [])];
  const pinValues: Record<string, string> = {};
  for (const field of context.structure.fields) {
    const pin = makeDataPin('output', field.type, field.name);
    pins.push(pin);
    pinValues[`__structFieldId:${pin.id}`] = field.id;
  }
  return addStructNode({ id: uid('node'), kind: 'struct_break', title: `Break ${context.structure.name}`, x, y, pins, pinValues });
}

/** Узкий type guard для запрета Exec и Wildcard в Struct Field. */
export function isBlueprintStructFieldType(value: string): value is Exclude<PinType, 'exec' | 'wildcard'> {
  return ['boolean', 'integer', 'float', 'string', 'vector', 'vector2d', 'rotator', 'transform'].includes(value);
}
