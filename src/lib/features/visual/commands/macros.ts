import { get } from 'svelte/store';
import type { GraphFunction, GraphMacro, Pin, PinType } from '../domain/contracts';
import { createFunctionEntryNodes, makeDataPin, makeExecPin, uid } from '../domain/types';
import { project } from '../state/project';
import { currentView, nestedGraphPath, selectedNodeIds, selectedVarId, selectedFnId, detailsFocus } from '../state/editor';
import { syncFunctionNodesInGraph } from './graph-integrity';

/** Открывает самостоятельный Macro Graph в отдельной вкладке редактора. */
export function focusMacro(id: string): boolean {
  if (!(get(project).macros ?? []).some((item) => item.id === id)) return false;
  currentView.set(`macro:${id}`);
  nestedGraphPath.set([]);
  selectedNodeIds.set(new Set());
  selectedVarId.set(null);
  selectedFnId.set(null);
  detailsFocus.set(null);
  return true;
}

/** Создаёт самостоятельный Macro Asset с отдельным графом Entry/Return. */
export function addMacro(name: string): string {
  const current = get(project);
  const existing = new Set((current.macros ?? []).map((item) => item.name.toLowerCase()));
  const baseName = name.trim() || 'NewMacro';
  let uniqueName = baseName;
  let suffix = 2;
  while (existing.has(uniqueName.toLowerCase())) uniqueName = `${baseName}_${suffix++}`;
  const id = uid('macro');
  const seed: GraphFunction = { id, name: uniqueName, pure: false, inputs: [], outputs: [], nodes: [], connections: [], localVariables: [] };
  const graph = createFunctionEntryNodes(seed);
  const macro: GraphMacro = { ...seed, ...graph, annotations: [] };
  project.update((value) => ({ ...value, macros: [...(value.macros ?? []), macro] }));
  focusMacro(id);
  return id;
}

/** Удаляет Macro Asset и возвращает редактор в Event Graph при необходимости. */
export function removeMacro(id: string): void {
  if (!(get(project).macros ?? []).some((macro) => macro.id === id)) return;
  project.update((value) => ({ ...value, macros: (value.macros ?? []).filter((macro) => macro.id !== id) }));
  if (get(currentView) === `macro:${id}`) {
    currentView.set('event');
    nestedGraphPath.set([]);
    selectedNodeIds.set(new Set());
  }
}

/** Переименовывает Macro Asset с проверкой уникальности без учёта регистра. */
export function renameMacro(id: string, name: string): boolean {
  const nextName = name.trim();
  if (!nextName || nextName.length > 64) return false;
  const macros = get(project).macros ?? [];
  if (!macros.some((macro) => macro.id === id)) return false;
  if (macros.some((macro) => macro.id !== id && macro.name.toLowerCase() === nextName.toLowerCase())) return false;
  updateMacroMeta(id, { name: nextName });
  return true;
}

/** Обновляет ABI Macro и синхронизирует Entry/Return с новой сигнатурой. */
export function updateMacroMeta(
  id: string,
  patch: Partial<Pick<GraphMacro, 'name' | 'inputs' | 'outputs' | 'pure'>>
): boolean {
  const current = get(project);
  const previous = (current.macros ?? []).find((macro) => macro.id === id);
  if (!previous) return false;

  const name = patch.name?.trim() ?? previous.name;
  const inputs = patch.inputs ?? previous.inputs;
  const outputs = patch.outputs ?? previous.outputs;
  const pure = patch.pure ?? previous.pure;

  if (!name || name.length > 64) return false;
  if ((current.macros ?? []).some((macro) => macro.id !== id && macro.name.toLowerCase() === name.toLowerCase())) return false;
  if (pure && outputs.length === 0) return false;
  if (!validateMacroInterface(inputs, outputs)) return false;

  const next: GraphMacro = { ...previous, name, inputs, outputs, pure, id: previous.id };

  // Переиспользуем проверенную синхронизацию Function Entry/Return:
  // стабильные Pin ID сохраняют связи, удалённые/изменённые пины очищаются.
  const synchronized = syncFunctionNodesInGraph(
    previous,
    previous as GraphFunction,
    next as GraphFunction,
    true
  );

  project.update((value) => {
    // Обновляем ABI во всех графах, чтобы каждый существующий вызов оставался синхронным.
    const syncCalls = (nodes: GraphMacro['nodes'], connections: GraphMacro['connections']) => {
      const nextNodes = nodes.map((node) => {
        if (node.kind !== 'macro_call' || node.macroId !== id) return node;
        const expected: Pin[] = [
          ...(pure ? [] : [makeExecPin('input', 'In')]),
          ...inputs.map((pin) => ({ ...makeDataPin('input', pin.type, pin.name), macroPinId: pin.id })),
          ...(pure ? [] : [makeExecPin('output', 'Then')]),
          ...outputs.map((pin) => ({ ...makeDataPin('output', pin.type, pin.name), macroPinId: pin.id }))
        ];
        const consumed = new Set<string>();
        const pins = expected.map((pin) => {
          const previousPin = node.pins.find((candidate) =>
            !consumed.has(candidate.id) &&
            ((pin.macroPinId && candidate.macroPinId === pin.macroPinId) ||
              (!pin.macroPinId && candidate.name === pin.name && candidate.direction === pin.direction)) &&
            candidate.direction === pin.direction &&
            candidate.type === pin.type
          );
          const synchronizedPin = previousPin ? { ...pin, id: previousPin.id } : pin;
          consumed.add(synchronizedPin.id);
          return synchronizedPin;
        });
        return { ...node, title: name, subtitle: pure ? 'Pure Macro' : 'Macro', pins };
      });
      const pinIds = new Map<string, Set<string>>();
      for (const node of nextNodes) {
        pinIds.set(node.id, new Set(node.pins.map((pin) => pin.id)));
      }
      const nextConnections = connections.filter((edge) =>
        pinIds.get(edge.fromNode)?.has(edge.fromPin) === true &&
        pinIds.get(edge.toNode)?.has(edge.toPin) === true
      );
      return { nodes: nextNodes, connections: nextConnections };
    };

    const synchronizedTarget = syncCalls(synchronized.nodes, synchronized.connections);
    const updatedMacro = { ...next, ...synchronizedTarget };
    const eventGraph = syncCalls(value.eventGraph.nodes, value.eventGraph.connections);
    return {
      ...value,
      eventGraph: { ...value.eventGraph, ...eventGraph },
      functions: value.functions.map((fn) => ({ ...fn, ...syncCalls(fn.nodes, fn.connections) })),
      macros: (value.macros ?? []).map((macro) => macro.id === id
        ? updatedMacro
        : { ...macro, ...syncCalls(macro.nodes, macro.connections) })
    };
  });
  return true;
}

/** Добавляет типизированный входной параметр Macro. */
export function addMacroInput(id: string, name?: string, type: PinType = 'integer'): string | null {
  return addMacroPin(id, 'input', name, type);
}

/** Добавляет типизированный выходной параметр Macro. */
export function addMacroOutput(id: string, name?: string, type: PinType = 'integer'): string | null {
  return addMacroPin(id, 'output', name, type);
}

function addMacroPin(id: string, direction: 'input' | 'output', requestedName?: string, type: PinType = 'integer'): string | null {
  if (type === 'exec' || type === 'wildcard') return null;
  const macro = (get(project).macros ?? []).find((item) => item.id === id);
  if (!macro) return null;
  const currentPins = direction === 'input' ? macro.inputs : macro.outputs;
  const base = requestedName?.trim() || (direction === 'input' ? 'Input' : 'Output');
  const used = new Set(currentPins.map((pin) => pin.name.toLowerCase()));
  let name = base;
  let suffix = 2;
  while (used.has(name.toLowerCase())) name = `${base}_${suffix++}`;
  const pin = makeDataPin(direction, type, name);
  const nextPins = [...currentPins, pin];
  const success = updateMacroMeta(id, direction === 'input' ? { inputs: nextPins } : { outputs: nextPins });
  return success ? pin.id : null;
}

/** Изменяет имя/тип параметра, сохраняя его стабильный ID. */
export function updateMacroPin(id: string, pinId: string, patch: Partial<Pick<Pin, 'name' | 'type'>>): boolean {
  if (patch.type === 'exec' || patch.type === 'wildcard') return false;
  const macro = (get(project).macros ?? []).find((item) => item.id === id);
  if (!macro) return false;
  for (const direction of ['input', 'output'] as const) {
    const pins = direction === 'input' ? macro.inputs : macro.outputs;
    if (!pins.some((pin) => pin.id === pinId)) continue;
    const next = pins.map((pin) => pin.id === pinId ? { ...pin, ...patch, id: pin.id, direction } : pin);
    return updateMacroMeta(id, direction === 'input' ? { inputs: next } : { outputs: next });
  }
  return false;
}

/** Удаляет параметр интерфейса; связанные рёбра Entry/Return удаляются безопасно. */
export function removeMacroPin(id: string, pinId: string): boolean {
  const macro = (get(project).macros ?? []).find((item) => item.id === id);
  if (!macro) return false;
  if (macro.inputs.some((pin) => pin.id === pinId)) {
    return updateMacroMeta(id, { inputs: macro.inputs.filter((pin) => pin.id !== pinId) });
  }
  if (macro.outputs.some((pin) => pin.id === pinId)) {
    const outputs = macro.outputs.filter((pin) => pin.id !== pinId);
    // Pure Macro обязан иметь хотя бы один выход.
    if (macro.pure && outputs.length === 0) return false;
    return updateMacroMeta(id, { outputs });
  }
  return false;
}

function validateMacroInterface(inputs: Pin[], outputs: Pin[]): boolean {
  const ids = new Set<string>();
  const names = new Set<string>();

  for (const [pins, direction] of [[inputs, 'input'], [outputs, 'output']] as const) {
    for (const pin of pins) {
      const normalizedName = pin.name.trim().toLowerCase();
      if (
        !pin.id ||
        pin.id.length > 128 ||
        !normalizedName ||
        pin.name.length > 256 ||
        pin.direction !== direction ||
        pin.type === 'exec' ||
        pin.type === 'wildcard'
      ) return false;

      // Вся сигнатура Macro использует единое пространство ID и имён.
      if (ids.has(pin.id) || names.has(normalizedName)) return false;
      ids.add(pin.id);
      names.add(normalizedName);
    }
  }

  return true;
}
