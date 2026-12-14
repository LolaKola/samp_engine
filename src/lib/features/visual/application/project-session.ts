import { get } from 'svelte/store';

import type { VisualProject } from '../domain/contracts';
import { createEmptyProject } from '../domain/types';
import {
  project,
  replaceProjectWithoutHistory
} from '../state/project';
import { resetVisualEditorState } from '../state/editor';
import { clearVisualClipboard } from '../commands/clipboard';

export function resetVisualProject(name = 'My Gamemode') {
  replaceProjectWithoutHistory(createEmptyProject(name));
  resetVisualEditorState();
  clearVisualClipboard();
}

export function loadProject(data: VisualProject) {
  const next = {
    version: 1 as const,
    name: data?.name || 'main',
    globals: data?.globals || [],
    eventGraph: data?.eventGraph || { nodes: [], connections: [] },

    functions: (data?.functions ?? []).map((fn) => ({
      ...fn,

      // Старые VisualProject автоматически остаются Impure.
      pure: fn.pure === true
    }))
  };
  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }
  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
  clearVisualClipboard();
}

export function toJSON(): string {
  return JSON.stringify(get(project), null, 2);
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
    
    functions: (data?.functions ?? []).map((fn) => ({
      ...fn,

      // Старые VisualProject автоматически остаются Impure.
      pure: fn.pure === true
    }))
  };

  if (!next.eventGraph.nodes.length) {
    next.eventGraph = createEmptyProject(next.name).eventGraph;
  }

  replaceProjectWithoutHistory(next);
  resetVisualEditorState();
  clearVisualClipboard();
}


/**
 * Создаёт Blueprint-ноду для Pawn Native или Function из Include.
 *
 * Native:
 * - сначала идут ref/out выходы;
 * - последним идёт ReturnValue или Success.
 *
 * Function:
 * - первым идёт возвращаемое значение;
 * - затем идут ref/out выходы.
 *
 * Это соответствует существующему Rust Pawn Codegen ABI.
 */
