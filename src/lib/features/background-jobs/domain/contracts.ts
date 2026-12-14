/** Типы фоновых заданий, передаваемые Rust Job System. */
export type BackgroundJobKind =
  | 'asset_catalog_scan'
  | 'pawn_workspace_index'
  | 'pawn_compile'
  | 'vulkan_operation'
  | 'project_operation';

export type BackgroundJobScope = 'application' | 'project' | 'renderer';

export type BackgroundJobStatus =
  | 'queued'
  | 'running'
  | 'cancelling'
  | 'succeeded'
  | 'failed'
  | 'cancelled';

export type BackgroundJobProgress = {
  phase: string;
  message: string | null;
  current: number | null;
  total: number | null;
  percent: number | null;
};

export type BackgroundJobSnapshot<TResult = unknown> = {
  id: string;
  kind: BackgroundJobKind;
  scope: BackgroundJobScope;
  project_session_id: string | null;
  status: BackgroundJobStatus;
  created_at_ms: number;
  started_at_ms: number | null;
  finished_at_ms: number | null;
  progress: BackgroundJobProgress;
  result: TResult | null;
  error: string | null;
  can_cancel: boolean;
};

export type PawnCompileJobRequest = {
  root: string;
  sourceRel: string;
  pawnccPath: string;
  includePaths: string[];
  extraArgs: string[];
};
