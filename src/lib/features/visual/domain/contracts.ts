import type {
  PawnOptimizationDecision,
  PawnOptimizationReport
} from '../../workspace/domain/contracts';

export type PinType =
  | 'exec'
  | 'boolean'
  | 'integer'
  | 'float'
  | 'string'
  | 'vector'
  | 'vector2d'
  | 'rotator'
  | 'transform'
  | 'wildcard';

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

  /** Пин передаёт ссылку на контейнер, а не отдельное scalar-значение. */
  containerKind?: 'array' | 'structure';
  /** ID объявления Blueprint Struct для типизированного Structure Handle. */
  structureId?: string;
  /** Стабильный ID параметра Macro Asset для синхронизации Macro Call. */
  macroPinId?: string;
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
  /** ID устойчивого Macro Asset, вызываемого этой нодой. */
  macroId?: string;

  /** Значения пинов и стабильные Struct Field ID (__structFieldId:<pinId>). */
  pinValues?: Record<string, string>;

  /** Вложенный граф узла Collapse to Nodes. */
  nestedGraph?: { nodes: GraphNode[]; connections: Connection[] };
  /** Внешний Pin ID -> исходный внутренний Node/Pin. */
  nestedPinMappings?: Record<string, { nodeId: string; pinId: string }>;
}

export interface Connection {
  id: string;
  fromNode: string;
  fromPin: string;
  toNode: string;
  toPin: string;
}

export type VariableContainerKind = 'single' | 'array' | 'map' | 'structure';

export interface GraphVariable {
  id: string;
  name: string;
  type: PinType;
  scope: 'global' | 'local';
  functionId?: string;
  defaultValue?: string;
  /** Новый явный вид контейнера; отсутствие поля означает legacy Single/Array. */
  containerKind?: VariableContainerKind;
  /** Legacy bounded-array capacity; сохраняется для миграции старых проектов. */
  arrayCapacity?: number;
  /** Начальные элементы Array в порядке индексов. */
  arrayDefaultValues?: string[];
  /** Тип ключа Map; ABI поддерживает Boolean, Integer, Float и String keys. */
  mapKeyType?: 'boolean' | 'integer' | 'float' | 'string';
  /** Максимальное число пар Map в bounded Pawn storage (1–4096). */
  mapCapacity?: number;
  /** ID объявления Blueprint Struct для enum-indexed Pawn storage. */
  structureId?: string;
}

/** Поле пользовательской Blueprint Struct. */
export interface GraphStructField {
  id: string;
  name: string;
  type: Exclude<PinType, 'exec' | 'wildcard'>;
  /** Типизированное значение по умолчанию для входа Make Struct. */
  defaultValue?: string;
}

/** Типизированная структура проекта; хранится в VisualProject JSON. */
export interface GraphStruct {
  id: string;
  name: string;
  fields: GraphStructField[];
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

/** Самостоятельный переиспользуемый Macro Asset с собственным графом и ABI. */
export interface GraphMacro {
  id: string;
  name: string;
  pure: boolean;
  inputs: Pin[];
  outputs: Pin[];
  nodes: GraphNode[];
  connections: Connection[];
  localVariables: GraphVariable[];
  annotations?: GraphAnnotation[];
}

export interface VisualProject {
  version: 1;
  name: string;
  globals: GraphVariable[];

  /** Отсутствующее поле поддерживается для старых проектов. */
  structs?: GraphStruct[];
  /** Отсутствующее поле трактуется как пустой список для старых проектов. */
  macros?: GraphMacro[];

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
  generatedColumnStart: number;
  generatedColumnEnd: number;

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

/** Полный результат Rust Pawn Source Generator и его IR Analysis. */
export type { PawnOptimizationDecision, PawnOptimizationReport };

export interface PawnGeneratedSource {
  sourceMapVersion: 2;
  code: string;
  sourceMap: PawnSourceMapping[];
  diagnostics: PawnCompilerDiagnostic[];
  optimizationReport: PawnOptimizationReport;
}