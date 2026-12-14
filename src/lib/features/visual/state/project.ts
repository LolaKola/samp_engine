import { get, writable } from 'svelte/store';

import type { VisualProject } from '../domain/contracts';
import { createEmptyProject } from '../domain/types';
import { visualNodeDiagnostics } from './diagnostics';

/**
 * Единственный изменяемый VisualProject для всего Blueprint Editor.
 *
 * UI state, selection, camera и compiler diagnostics не входят в этот объект.
 */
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

  // Compiler diagnostics относятся к предыдущей версии Graph.
  visualNodeDiagnostics.set([]);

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

export function replaceProjectWithoutHistory(next: VisualProject) {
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
