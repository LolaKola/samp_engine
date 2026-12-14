import { toStore } from 'svelte/store';

import type {
  PinType
} from '../domain/contracts';

// ============================================================================
// TYPES
// ============================================================================

export type GraphView = 'event' | string;

export type VisualNodeFocusRequest = {
  graphId: string;
  nodeId: string;
  requestId: number;
};

export type CameraState = {
  x: number;
  y: number;
  zoom: number;
};

export type LinkingState = {
  fromNode: string;
  fromPin: string;
  pinType: PinType;
  direction: 'input' | 'output';
  mouseX: number;
  mouseY: number;
};

// ============================================================================
// ACTIVE GRAPH
// ============================================================================

/**
 * Текущий открытый граф.
 *
 * Это исключительно состояние интерфейса.
 * В VisualProject оно не сохраняется.
 */
let currentViewState = $state<GraphView>('event');

export const currentView = toStore(
  () => currentViewState,
  (next: GraphView) => {
    currentViewState = next;
  }
);

// ============================================================================
// NODE SELECTION
// ============================================================================

/**
 * Выделенные Blueprint Nodes.
 *
 * Set хранится как raw state.
 * При изменении выделения создаётся новый Set.
 */
let selectedNodeIdsState = $state.raw<Set<string>>(
  new Set()
);

export const selectedNodeIds = toStore(
  () => selectedNodeIdsState,
  (next: Set<string>) => {
    selectedNodeIdsState = next;
  }
);

// ============================================================================
// VARIABLE SELECTION
// ============================================================================

let selectedVarIdState = $state<string | null>(null);

export const selectedVarId = toStore(
  () => selectedVarIdState,
  (next: string | null) => {
    selectedVarIdState = next;
  }
);

// ============================================================================
// FUNCTION SELECTION
// ============================================================================

let selectedFnIdState = $state<string | null>(null);

export const selectedFnId = toStore(
  () => selectedFnIdState,
  (next: string | null) => {
    selectedFnIdState = next;
  }
);

// ============================================================================
// DETAILS PANEL FOCUS
// ============================================================================

type DetailsFocus =
  | 'node'
  | 'var'
  | 'fn'
  | null;

let detailsFocusState = $state<DetailsFocus>(null);

export const detailsFocus = toStore(
  () => detailsFocusState,
  (next: DetailsFocus) => {
    detailsFocusState = next;
  }
);

// ============================================================================
// GRAPH CAMERA
// ============================================================================

/**
 * Камера Canvas.
 *
 * Камера не принадлежит VisualProject или Compiler IR.
 */
let cameraState = $state.raw<CameraState>({
  x: 0,
  y: 0,
  zoom: 1
});

export const camera = toStore(
  () => cameraState,
  (next: CameraState) => {
    cameraState = next;
  }
);

// ============================================================================
// CONNECTION DRAGGING
// ============================================================================

/**
 * Временное состояние создания Blueprint Connection.
 */
let linkingState = $state.raw<LinkingState | null>(null);

export const linking = toStore(
  () => linkingState,
  (next: LinkingState | null) => {
    linkingState = next;
  }
);

// ============================================================================
// VISUAL NODE FOCUS REQUEST
// ============================================================================

/**
 * Запрос навигации к определённому Node.
 *
 * Используется при переходе из Compiler Diagnostics.
 */
let pendingVisualNodeFocusState =
  $state.raw<VisualNodeFocusRequest | null>(null);

export const pendingVisualNodeFocus = toStore(
  () => pendingVisualNodeFocusState,
  (next: VisualNodeFocusRequest | null) => {
    pendingVisualNodeFocusState = next;
  }
);

let visualNodeFocusSequence = 0;

// ============================================================================
// FOCUS API
// ============================================================================

/**
 * Запрашивает переход к конкретной Blueprint Node.
 */
export function requestVisualNodeFocus(
  graphId: string,
  nodeId: string
): void {
  visualNodeFocusSequence++;

  pendingVisualNodeFocusState = {
    graphId,
    nodeId,
    requestId: visualNodeFocusSequence
  };
}

/**
 * Удаляет только обработанный запрос.
 *
 * Защищает от очистки более нового запроса навигации.
 */
export function clearPendingVisualNodeFocus(
  requestId?: number
): void {
  if (requestId === undefined) {
    pendingVisualNodeFocusState = null;
    return;
  }

  if (
    pendingVisualNodeFocusState?.requestId === requestId
  ) {
    pendingVisualNodeFocusState = null;
  }
}