import { get } from 'svelte/store';
import type { GraphFunction, GraphMacro } from '../domain/contracts';
import { createFunctionEntryNodes, uid } from '../domain/types';
import { project } from '../state/project';
import { currentView, nestedGraphPath, selectedNodeIds, selectedVarId, selectedFnId, detailsFocus } from '../state/editor';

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
  project.update((value) => ({ ...value, macros: (value.macros ?? []).map((macro) => macro.id === id ? { ...macro, name: nextName } : macro) }));
  return true;
}
