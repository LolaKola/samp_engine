/** Фаза backend-owned Project Session. */
export type ProjectSessionPhase = 'closed' | 'active';

/**
 * Fencing token активного открытия проекта.
 * generation меняется при каждом open/close, даже если root тот же.
 */
export type ProjectSessionSnapshot = {
  id: string | null;
  generation: number;
  phase: ProjectSessionPhase;
  root: string | null;
  openedAtMs: number | null;
};

export type ProjectSettings = {
  pawncc_path: string;
  include_paths: string[];
  compile_args: string[];
  auto_save: boolean;
  theme: string;
};

export type ProjectManifest = {
  version: number;
  name: string;
  created_at: string;

  /** Пользовательский Pawn Source. */
  main_script: string;

  /** Отдельный Pawn Source, созданный Visual Compiler. */
  generated_script: string;

  /** Отдельный JSON-файл с SourceMap сгенерированного Pawn Source. */
  generated_source_map: string;

  /** Подтверждённое состояние Generated Artifact Bundle. */
  generated_artifacts?: GeneratedArtifactsState | null;

  /** VisualProject JSON. */
  visual_graph: string;

  settings: ProjectSettings;
};

export type GeneratedArtifactsState = {
  revision: number;

  graphFingerprint: string;
  sourceFingerprint: string;
  sourceMapFingerprint: string;

  committedAt: string;
};

export type GeneratedArtifactsValidation = {
  status: 'current' | 'stale' | 'missing' | 'untracked';

  revision: number | null;

  mismatches: string[];

  state: GeneratedArtifactsState | null;
};

export type ProjectInfo = {
  root: string;
  manifest: ProjectManifest;
};

/** Результат атомарного открытия проекта и выдачи session fencing token. */
export type ProjectSessionOpenResult = {
  project: ProjectInfo;
  session: ProjectSessionSnapshot;
};

export type IncNative = {
  name: string;
  return_type: string;
  params: { name: string; type_hint: string; is_ref?: boolean; is_const?: boolean }[];
  source_file: string;
  line: number;
};

export type IncIndex = {
  files: {
    path: string;
    name: string;
    natives: IncNative[];
    forwards: IncNative[];
    defines: { name: string; value: string; source_file: string }[];
    includes: string[];
  }[];
  natives: IncNative[];
  defines: { name: string; value: string; source_file: string }[];
};

// =============================================================
// Backend Diagnostics
// =============================================================

export type DiagnosticSeverity =
  | 'error'
  | 'warning'
  | 'information'
  | 'hint';

export type DiagnosticSource =
  | 'pawn'
  | 'compiler'
  | 'visual'
  | 'project'
  | 'debugger';

export type DiagnosticPosition = {
  line: number;
  character: number;
};

export type DiagnosticRange = {
  start: DiagnosticPosition;
  end: DiagnosticPosition;
};

export type DiagnosticLocation = {
  uri: string;
  range: DiagnosticRange;
};

export type DiagnosticRelatedInformation = {
  location: DiagnosticLocation;
  message: string;
};

export type Diagnostic = {
  severity: DiagnosticSeverity;
  source: DiagnosticSource;
  code: string;
  message: string;

  location?: DiagnosticLocation;
  related_information?: DiagnosticRelatedInformation[];

  graph_id?: string;
  node_id?: string;
};

// =============================================================
// Compile Result
// =============================================================

export type CompileResult = {
  success: boolean;
  exit_code: number;
  stdout: string;
  stderr: string;
  output_amx: string | null;
  command: string;

  diagnostics: Diagnostic[];
};

// ============================================================================
// RUST PAWN SOURCE MAP CONTRACT
// ============================================================================

export type PawnSourceMapping = {
  generatedLineStart: number;
  generatedLineEnd: number;
  generatedColumnStart: number;
  generatedColumnEnd: number;

  operationId: {
    graphId: string;
    nodeId: string;
    ordinal: number;
  };

  sourceGraphId: string;
  sourceNodeId: string;
};

export type PawnOptimizationPassReport = {
  name: string;
  graphsProcessed: number;
  iterations: number;
  optimizedItems: number;
  removedItems: number;
  preservedItems: number;
};

export type PawnOptimizationDecision = {
  pass: string;
  action: 'folded' | 'branch-simplified' | 'cfg-removed' | 'expression-removed';
  graphId: string;
  nodeId: string;
  pinId?: string;
  reason: string;
};

export type PawnOptimizationReport = {
  foldedExpressions: number;
  resolvedExpressionDependencies: number;
  unresolvedExpressionDependencies: number;
  blockedExpressionDependencies: number;
  dependencyAnalysisWorkItems: number;
  dependencyAnalysisBudgetExhausted: boolean;
  graphsProcessed: number;
  iterations: number;
  simplifiedBranches: number;
  eliminatedBlocks: number;
  removedExecutionEdges: number;
  preservedDataEdges: number;
  liveExpressions: number;
  eliminatedExpressions: number;
  preservedSideEffectExpressions: number;
  eliminatedCommonSubexpressions: number;
  passes: PawnOptimizationPassReport[];
  decisions: PawnOptimizationDecision[];
};

export type PawnGeneratedSource = {
  sourceMapVersion: 2;
  code: string;
  sourceMap: PawnSourceMapping[];
  optimizationReport: PawnOptimizationReport;
  diagnostics: {
    severity: 'warning';
    source: 'visual';
    code: string;
    message: string;
    graph_id: string;
    node_id: string;
  }[];
};

export type TreeNode = {
  name: string;
  path: string;
  is_dir: boolean;
  children: TreeNode[];
};

/** Недавний проект в пользовательской истории Workspace. */
export type RecentProject = {
  name: string;
  root: string;
  openedAt: number;
};

/** Состояние восстановления последнего активного проекта. */
export type ProjectRecoveryState = {
  root: string | null;
  message: string;
};