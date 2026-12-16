import { get } from 'svelte/store';

import type { GraphStruct, GraphStructField, PinType } from '../domain/contracts';
import { uid } from '../domain/types';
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

/** Узкий type guard для запрета Exec и Wildcard в Struct Field. */
export function isBlueprintStructFieldType(value: string): value is Exclude<PinType, 'exec' | 'wildcard'> {
  return ['boolean', 'integer', 'float', 'string', 'vector', 'vector2d', 'rotator', 'transform'].includes(value);
}
