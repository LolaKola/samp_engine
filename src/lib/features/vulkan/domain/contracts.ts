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
  sceneStreaming: {
    active: boolean;
    total: number;
    cpuPrepared: number;
    gpuUploaded: number;
    published: number;
    skipped: number;
  };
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
  worldGeometry?: boolean;
};

/** CPU snapshot загрузчика мира GTA SA. */
export type GtaWorldSnapshot = {
  root: string;
  config: {
    root: string;
    configFiles: string[];
    imgArchives: string[];
    ideFiles: string[];
    iplFiles: string[];
  };
  models: Array<{
    modelId: number;
    modelName: string;
    txdName: string;
    category: string;
    drawDistance: number;
    flags: number;
    sourceIde: string;
  }>;
  instances: Array<{
    instanceId: string;
    modelId: number;
    modelName: string;
    interior: number;
    position: [number, number, number];
    rotation: [number, number, number, number];
    lodIndex: number;
    lodTargetInstanceId: string | null;
    sourceIpl: string;
    sourceLine: number;
    sourceIndex: number;
  }>;
  stats: {
    configFiles: number;
    imgArchives: number;
    ideFiles: number;
    modelDefinitions: number;
    iplFiles: number;
    instances: number;
    unresolvedModelIds: number;
    skippedIplFiles: number;
    resolvedLodLinks: number;
    unresolvedLodLinks: number;
  };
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
