// ============================================================================
// SAMP ENGINE — VISUAL FEATURE PUBLIC API
// ============================================================================

// ----------------------------------------------------------------------------
// DOMAIN
// ----------------------------------------------------------------------------

export * from './domain/types';

export type {
  PawnOperationId,
  PawnSourceMapping,
  PawnGeneratedSource
} from './domain/contracts';

// ----------------------------------------------------------------------------
// APPLICATION
// ----------------------------------------------------------------------------

export {
  generatePawnWithSourceMap,
  readExternalVisualProject,
  writeExternalVisualProject
} from './application/visual-api';

// ----------------------------------------------------------------------------
// PROJECT STATE
// ----------------------------------------------------------------------------

export {
  project
} from './state/project.svelte';

// ----------------------------------------------------------------------------
// EDITOR STATE
// ----------------------------------------------------------------------------

export {
  currentView,
  selectedNodeIds,
  selectedVarId,
  selectedFnId,
  detailsFocus,
  camera,
  linking,
  pendingVisualNodeFocus,
  requestVisualNodeFocus,
  clearPendingVisualNodeFocus
} from './state/editor-state.svelte';

export type {
  GraphView,
  VisualNodeFocusRequest,
  CameraState,
  LinkingState
} from './state/editor-state.svelte';

// ----------------------------------------------------------------------------
// HISTORY
// ----------------------------------------------------------------------------

export {
  canUndoVisual,
  canRedoVisual,
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  undoVisual,
  redoVisual
} from './state/history.svelte';

// ----------------------------------------------------------------------------
// DIAGNOSTICS
// ----------------------------------------------------------------------------

export {
  visualNodeDiagnostics,
  clearVisualNodeDiagnostics,
  setVisualNodeDiagnostics
} from './state/diagnostics.svelte';

export type {
  VisualNodeDiagnostic
} from './state/diagnostics.svelte';