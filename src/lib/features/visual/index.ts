// ============================================================================
// SAMP ENGINE — VISUAL FEATURE PUBLIC API
// ============================================================================

// ----------------------------------------------------------------------------
// DOMAIN
// ----------------------------------------------------------------------------

// Типы визуального проекта, графов, узлов, соединений и переменных.
export * from './domain/types';

// Контракты Generated Pawn Source и SourceMap.
export type {
  PawnOperationId,
  PawnSourceMapping,
  PawnGeneratedSource
} from './domain/contracts';

// ----------------------------------------------------------------------------
// APPLICATION
// ----------------------------------------------------------------------------

// Tauri API и интеграция с Rust Visual Compiler.
export {
  generatePawnWithSourceMap,
  readExternalVisualProject,
  writeExternalVisualProject
} from './application/visual-api';

// ----------------------------------------------------------------------------
// STATE
// ----------------------------------------------------------------------------

export {
  project,
  canUndoVisual,
  canRedoVisual,
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  undoVisual,
  redoVisual
} from './state/project';

export {
  currentView,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking
} from './state/editor';
export type { GraphView } from './state/editor';

export {
  visualNodeDiagnostics,
  clearVisualNodeDiagnostics,
  setVisualNodeDiagnostics
} from './state/diagnostics';
export type { VisualNodeDiagnostic } from './state/diagnostics';

// ----------------------------------------------------------------------------
// COMMANDS / PROJECT SESSION
// ----------------------------------------------------------------------------

export * from './commands';
export {
  resetVisualProject,
  loadProject,
  toJSON,
  serializeVisualProject,
  loadVisualProject
} from './application/project-session';

export {
  generatePawnSource,
  generatePawnCode
} from './application/pawn-generation';

export {
  collectPinDefaults,
  generatePawnPreviewCode
} from './application/legacy-preview';

// ----------------------------------------------------------------------------
// GRAPH LAYER
// ----------------------------------------------------------------------------

// Геометрия Canvas, маршрутизация Wire и UI-семантика Node.
export * from './graph';
