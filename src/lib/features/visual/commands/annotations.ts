import { get } from 'svelte/store';

import type { GraphAnnotation } from '../domain/contracts';
import { uid } from '../domain/types';
import { currentView } from '../state/editor';
import { project } from '../state/project';

export type GraphAnnotationPatch = Partial<
  Pick<GraphAnnotation, 'x' | 'y' | 'width' | 'height' | 'title' | 'text' | 'color'>
>;

const DEFAULT_COLORS = { comment: '#c69b45', region: '#4f86b8' } as const;

function finite(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

/** Создаёт Comment или Region в текущем Blueprint Graph. */
export function createGraphAnnotation(kind: GraphAnnotation['kind'], x: number, y: number): string {
  const id = uid('annotation');
  const annotation: GraphAnnotation = {
    id, kind, x: finite(x, 0), y: finite(y, 0),
    width: kind === 'comment' ? 240 : 420,
    height: kind === 'comment' ? 150 : 280,
    title: kind === 'comment' ? 'Comment' : 'Region',
    text: kind === 'comment' ? 'Add notes about this graph section.' : '',
    color: DEFAULT_COLORS[kind]
  };
  const view = get(currentView);
  project.update((current) => {
    if (view === 'event') {
      return { ...current, eventGraph: {
        ...current.eventGraph,
        annotations: [...(current.eventGraph.annotations ?? []), annotation]
      } };
    }
    return { ...current, functions: current.functions.map((fn) =>
      fn.id === view ? { ...fn, annotations: [...(fn.annotations ?? []), annotation] } : fn
    ) };
  });
  return id;
}

/** Обновляет только визуальные поля выбранной аннотации. */
export function updateGraphAnnotation(annotationId: string, patch: GraphAnnotationPatch): boolean {
  const view = get(currentView);
  let updated = false;
  const safePatch: GraphAnnotationPatch = {};
  if (patch.x !== undefined) safePatch.x = finite(patch.x, 0);
  if (patch.y !== undefined) safePatch.y = finite(patch.y, 0);
  if (patch.width !== undefined) safePatch.width = Math.max(120, finite(patch.width, 120));
  if (patch.height !== undefined) safePatch.height = Math.max(80, finite(patch.height, 80));
  if (patch.title !== undefined) safePatch.title = patch.title.slice(0, 120);
  if (patch.text !== undefined) safePatch.text = patch.text.slice(0, 4000);
  if (patch.color !== undefined) safePatch.color = /^#[0-9a-f]{6}$/i.test(patch.color) ? patch.color : '#64748b';
  project.update((current) => {
    if (view === 'event') {
      const annotations = current.eventGraph.annotations ?? [];
      if (!annotations.some((item) => item.id === annotationId)) return current;
      updated = true;
      return { ...current, eventGraph: { ...current.eventGraph, annotations: annotations.map((item) =>
        item.id === annotationId ? { ...item, ...safePatch } : item
      ) } };
    }
    return { ...current, functions: current.functions.map((fn) => {
      if (fn.id !== view) return fn;
      const annotations = fn.annotations ?? [];
      if (!annotations.some((item) => item.id === annotationId)) return fn;
      updated = true;
      return { ...fn, annotations: annotations.map((item) =>
        item.id === annotationId ? { ...item, ...safePatch } : item
      ) };
    }) };
  });
  return updated;
}

/** Удаляет Comment или Region только из активного графа. */
export function deleteGraphAnnotation(annotationId: string): boolean {
  const view = get(currentView);
  let removed = false;
  project.update((current) => {
    if (view === 'event') {
      const annotations = current.eventGraph.annotations ?? [];
      removed = annotations.some((item) => item.id === annotationId);
      return removed ? { ...current, eventGraph: { ...current.eventGraph,
        annotations: annotations.filter((item) => item.id !== annotationId)
      } } : current;
    }
    return { ...current, functions: current.functions.map((fn) => {
      if (fn.id !== view) return fn;
      const annotations = fn.annotations ?? [];
      const exists = annotations.some((item) => item.id === annotationId);
      removed = removed || exists;
      return exists ? { ...fn, annotations: annotations.filter((item) => item.id !== annotationId) } : fn;
    }) };
  });
  return removed;
}
