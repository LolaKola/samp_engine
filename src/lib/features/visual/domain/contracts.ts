export type PinType =
  | 'exec'
  | 'boolean'
  | 'integer'
  | 'float'
  | 'string'
  | 'vector'
  | 'vector2d';

export type PinDirection = 'input' | 'output';

export interface Pin {
  id: string;
  name: string;
  type: PinType;
  direction: PinDirection;

  /**
   * Дополнительный динамический вход Blueprint Node.
   *
   * Такие пины создаются через кнопку "+".
   * В отличие от базовых A/B, их можно удалить через ПКМ.
   *
   * Поле сохраняется в VisualProject JSON.
   * Rust Validator использует его для проверки
   * динамической структуры математических узлов.
   */
  dynamic?: boolean;
}

export interface GraphNode {
  id: string;
  kind: string;
  title: string;
  subtitle?: string;

  x: number;
  y: number;

  pins: Pin[];

  varId?: string;
  functionId?: string;

  pinValues?: Record<string, string>;
}

export interface Connection {
  id: string;
  fromNode: string;
  fromPin: string;
  toNode: string;
  toPin: string;
}

export interface GraphVariable {
  id: string;
  name: string;
  type: PinType;
  scope: 'global' | 'local';
  functionId?: string;
  defaultValue?: string;
}

export interface GraphAnnotation {
  id: string;
  kind: 'comment' | 'region';
  x: number;
  y: number;
  width: number;
  height: number;
  title: string;
  text: string;
  color: string;
}

export interface GraphFunction {
  id: string;
  name: string;

  /**
   * Pure Function, как в Unreal Engine Blueprints.
   *
   * true:
   * - Call Node не содержит Exec In / Then;
   * - вызов выполняется через Data Flow;
   * - функция не должна содержать исполнительные операции.
   *
   * false:
   * - обычная функция с Exec In / Then.
   */
  pure: boolean;

  inputs: Pin[];
  outputs: Pin[];

  nodes: GraphNode[];
  connections: Connection[];

  localVariables: GraphVariable[];
  /** Blueprint comments and visual regions; ignored by Pawn code generation. */
  annotations?: GraphAnnotation[];
}

export interface VisualProject {
  version: 1;
  name: string;
  globals: GraphVariable[];

  eventGraph: {
    nodes: GraphNode[];
    connections: Connection[];
    /** Notes and visual grouping metadata for the Event Graph. */
    annotations?: GraphAnnotation[];
  };

  functions: GraphFunction[];
}

// ============================================================================
// RUST VISUAL COMPILER OUTPUT
// ============================================================================

/**
 * Идентификатор IR Operation.
 *
 * Rust:
 * OperationId
 */
export interface PawnOperationId {
  graphId: string;
  nodeId: string;
  ordinal: number;
}

/**
 * Привязка диапазона Pawn Source к исходному Visual Node.
 *
 * Нумерация generatedLineStart / generatedLineEnd начинается с 1.
 */
export interface PawnSourceMapping {
  generatedLineStart: number;
  generatedLineEnd: number;

  operationId: PawnOperationId;

  sourceGraphId: string;
  sourceNodeId: string;
}

/**
 * Полный результат Rust Pawn Source Generator.
 *
 * Соответствует Rust:
 * PawnGeneratedSource
 */
export interface PawnCompilerDiagnostic {
  severity: 'warning';
  source: 'visual';
  code: string;
  message: string;
  graph_id: string;
  node_id: string;
}

export interface PawnOptimizationReport {
  foldedExpressions: number;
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
}

/** Полный результат Rust Pawn Source Generator и его IR Analysis. */
export interface PawnGeneratedSource {
  code: string;
  sourceMap: PawnSourceMapping[];
  diagnostics: PawnCompilerDiagnostic[];
  optimizationReport: PawnOptimizationReport;
}