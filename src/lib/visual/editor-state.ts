/**
 * Compatibility boundary для старых импортов $lib/visual/editor-state.
 * Новая реализация находится в features/visual/state/editor.ts.
 */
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
} from '$lib/features/visual/state/editor';

export type {
  GraphView,
  VisualNodeFocusRequest
} from '$lib/features/visual/state/editor';
