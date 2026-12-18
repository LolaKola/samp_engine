/** Состояния lifecycle нативного Vulkan Renderer. */
export type RendererStatus =
  | 'starting'
  | 'running'
  | 'stopping'
  | 'stopped'
  | 'failed';

/** Метрики ограниченной очереди команд render thread. */
export type RendererCommandQueueSnapshot = {
  accepting: boolean;
  pending: number;
  submitted: number;
  processed: number;
  failed: number;
  rejected: number;
  discarded: number;
  superseded: number;
};

/** Метрики deferred GPU resource retirement, собранные render thread. */
export type DeferredRetirementSnapshot = {
  pendingBatches: number;
  pendingResources: number;
  retiredBatches: number;
  releasedBatches: number;
  latestRetireAfterSerial: number;
  completedSubmissionSerial: number;
};

/** Диагностический snapshot активного Renderer. */
export type RendererRuntimeSnapshot = {
  status: RendererStatus;
  startedAtMs: number | null;
  stoppedAtMs: number | null;
  uptimeMs: number | null;
  lastError: string | null;
  commandQueue: RendererCommandQueueSnapshot;
  deferredRetirement: DeferredRetirementSnapshot;
};

/** DTO сцены в точности соответствует Rust SceneObjectSpec (snake_case). */
export type RendererSceneObjectSpec = {
  id: string;
  gtaRoot: string;
  model: string;
  txdName: string | null;
  position: [number, number, number];
  rotationDeg: [number, number, number];
  scale: number;
  parentId: string | null;
  visible: boolean;
};

/** Геометрия нативного child viewport в координатах окна. */
export type NativeViewportBounds = {
  x: number;
  y: number;
  w: number;
  h: number;
};

/** CPU-owned запрос на загрузку модели в изолированную AssetPreview Scene. */
export type AssetPreviewLoadRequest = {
  gtaRoot: string;
  model: string;
  txdName: string | null;
};
