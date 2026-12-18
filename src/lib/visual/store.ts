/**
 * Совместимый публичный API Visual Editor.
 *
 * Реализации находятся в Visual Feature:
 * - state/* — состояние проекта, Canvas и диагностики;
 * - commands/* — команды графа, узлов, связей, переменных и функций;
 * - application/* — Project Session и Pawn Codegen adapters.
 *
 * Существующие импорты из $lib/visual/store сохранены.
 * Production Pawn Codegen выполняется только Rust Visual Compiler.
 */

export {
  project,
  canUndoVisual,
  canRedoVisual,
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  undoVisual,
  redoVisual
} from '$lib/features/visual/state/project';

export {
  currentView,
  nestedGraphPath,
  openNestedGraph,
  navigateNestedGraph,
  resetNestedGraphPath,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking,
  visualBreakpoints,
  hasVisualBreakpoint,
  addVisualBreakpoint,
  toggleVisualBreakpoint,
  clearVisualBreakpoints
} from '$lib/features/visual/state/editor';
export type { GraphView } from '$lib/features/visual/state/editor';

export {
  visualNodeDiagnostics,
  clearVisualNodeDiagnostics,
  setVisualNodeDiagnostics
} from '$lib/features/visual/state/diagnostics';
export type { VisualNodeDiagnostic } from '$lib/features/visual/state/diagnostics';

export * from '$lib/features/visual/commands';
export {
  resetVisualProject,
  loadProject,
  toJSON,
  serializeVisualProject,
  loadVisualProject
} from '$lib/features/visual/application/project-session';

export {
  generatePawnSource,
  generatePawnCode
} from '$lib/features/visual/application/pawn-generation';

export {
  collectPinDefaults,
  generatePawnPreviewCode
} from '$lib/features/visual/application/legacy-preview';

export { PIN_COLORS } from '$lib/features/visual/domain/types';
