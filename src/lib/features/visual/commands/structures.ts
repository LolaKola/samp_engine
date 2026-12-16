import { get } from 'svelte/store';

import type { GraphNode, GraphStruct, GraphStructField, PinType } from '../domain/contracts';
import { makeDataPin, makeExecPin, uid } from '../domain/types';
import { project } from '../state/project';

/** Создаёт Blueprint Struct с одним типизированным полем. */
export function addBlueprintStruct(name = 'NewStruct'): string {
  const id = uid('struct');
  const field: GraphStructField = { id: uid('field'), name: 'Value', type: 'integer' };
  project.update((current) => ({
    ...current,
    structs: [...(current.structs ?? []), { id, name, fields: [field] }]
  }));
  return id;
}

/** Обновляет имя структуры, сохраняя стабильный ID. */
export function updateBlueprintStruct(id: string, patch: Partial<Pick<GraphStruct, 'name'>>): void {
  project.update((current) => ({
    ...current,
    structs: (current.structs ?? []).map((structure) =>
      structure.id === id ? { ...structure, ...patch, id: structure.id } : structure
    )
  }));
}

/** Добавляет новое поле с безопасным типом по умолчанию. */
export function addBlueprintStructField(structId: string): void {
  project.update((current) => ({
    ...current,
    structs: (current.structs ?? []).map((structure) => {
      if (structure.id !== structId) return structure;
      const field: GraphStructField = {
        id: uid('field'),
        name: `Field${structure.fields.length + 1}`,
        type: 'integer'
      };
      return { ...structure, fields: [...structure.fields, field] };
    })
  }));
}

/** Меняет имя или тип поля без изменения его стабильного ID. */
export function updateBlueprintStructField(
  structId: string,
  fieldId: string,
  patch: Partial<Pick<GraphStructField, 'name' | 'type'>>
): void {
  project.update((current) => ({
    ...current,
    structs: (current.structs ?? []).map((structure) =>
      structure.id !== structId ? structure : {
        ...structure,
        fields: structure.fields.map((field) =>
          field.id === fieldId ? { ...field, ...patch, id: field.id } : field
        )
      }
    )
  }));
}

/** Не позволяет удалить последнее поле: пустые Struct ABI запрещены. */
export function removeBlueprintStructField(structId: string, fieldId: string): void {
  const structure = get(project).structs?.find((item) => item.id === structId);
  if (!structure || structure.fields.length <= 1) return;
  project.update((current) => ({
    ...current,
    structs: (current.structs ?? []).map((item) =>
      item.id === structId
        ? { ...item, fields: item.fields.filter((field) => field.id !== fieldId) }
        : item
    )
  }));
}

/** Создаёт Struct Get с типом поля и стабильной ссылкой на Field ID. */
export function createBlueprintStructGetNode(variableId: string, structureId: string, fieldId: string, x = 320, y = 180): GraphNode | null {
  const current = get(project);
  const variable = [...(current.globals ?? []), ...(current.functions ?? []).flatMap((fn) => fn.localVariables ?? [])].find((item) => item.id === variableId);
  const structure = (current.structs ?? []).find((item) => item.id === structureId);
  const field = structure?.fields.find((item) => item.id === fieldId);
  if (!variable || variable.structureId !== structureId || !field) return null;
  const node: GraphNode = { id: uid('node'), kind: 'struct_get', title: 'Get ' + field.name, x, y, pins: [makeDataPin('output', field.type, field.name)], varId: variableId, pinValues: { __structFieldId: fieldId } };
  project.update((state) => ({ ...state, eventGraph: { ...state.eventGraph, nodes: [...state.eventGraph.nodes, node] } }));
  return node;
}

/** Создаёт Struct Set с Exec-потоком и типизированным Value Input. */
export function createBlueprintStructSetNode(variableId: string, structureId: string, fieldId: string, x = 520, y = 180): GraphNode | null {
  const current = get(project);
  const variable = [...(current.globals ?? []), ...(current.functions ?? []).flatMap((fn) => fn.localVariables ?? [])].find((item) => item.id === variableId);
  const structure = (current.structs ?? []).find((item) => item.id === structureId);
  const field = structure?.fields.find((item) => item.id === fieldId);
  if (!variable || variable.structureId !== structureId || !field) return null;
  const node: GraphNode = { id: uid('node'), kind: 'struct_set', title: 'Set ' + field.name, x, y, pins: [makeExecPin('input', 'In'), makeDataPin('input', field.type, 'Value'), makeExecPin('output', 'Then')], varId: variableId, pinValues: { __structFieldId: fieldId } };
  project.update((state) => ({ ...state, eventGraph: { ...state.eventGraph, nodes: [...state.eventGraph.nodes, node] } }));
  return node;
}

/** Узкий type guard для запрета Exec и Wildcard в Struct Field. */
export function isBlueprintStructFieldType(value: string): value is Exclude<PinType, 'exec' | 'wildcard'> {
  return ['boolean', 'integer', 'float', 'string', 'vector', 'vector2d', 'rotator', 'transform'].includes(value);
}
