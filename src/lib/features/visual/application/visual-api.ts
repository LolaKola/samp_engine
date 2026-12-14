import { invoke } from '@tauri-apps/api/core';

// Доменная модель Visual Feature.
import type {
  VisualProject,
  PawnGeneratedSource,
  PawnSourceMapping
} from '../domain/contracts';

// ============================================================================
// RUST PAWN CODE GENERATION
// ============================================================================

function isRecord(
  value: unknown
): value is Record<string, unknown> {
  return (
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
  );
}

function isNonEmptyString(
  value: unknown
): value is string {
  return (
    typeof value === 'string' &&
    value.trim().length > 0
  );
}

/**
 * Проверяет ответ Rust Visual Compiler.
 *
 * Tauri invoke<T>() не выполняет runtime-проверку JSON,
 * поэтому проверяем контракт на границе Rust -> TypeScript.
 */
function parsePawnGeneratedSource(
  value: unknown
): PawnGeneratedSource {
  if (!isRecord(value)) {
    throw new Error(
      'Rust Codegen вернул некорректный Generated Source.'
    );
  }

  if (typeof value.code !== 'string') {
    throw new Error(
      'Rust Codegen: отсутствует Pawn Source.'
    );
  }

  if (!Array.isArray(value.sourceMap)) {
    throw new Error(
      'Rust Codegen: отсутствует SourceMap.'
    );
  }

  const sourceMap: PawnSourceMapping[] = value.sourceMap.map(
    (entry: unknown, index: number): PawnSourceMapping => {
      if (!isRecord(entry)) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] имеет неправильный формат.`
        );
      }

      if (!isRecord(entry.operationId)) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] не содержит Operation ID.`
        );
      }

      const generatedLineStart = entry.generatedLineStart;
      const generatedLineEnd = entry.generatedLineEnd;

      const sourceGraphId = entry.sourceGraphId;
      const sourceNodeId = entry.sourceNodeId;

      const graphId = entry.operationId.graphId;
      const nodeId = entry.operationId.nodeId;
      const ordinal = entry.operationId.ordinal;

      if (
        typeof generatedLineStart !== 'number' ||
        !Number.isSafeInteger(generatedLineStart) ||
        generatedLineStart < 1
      ) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] имеет неправильный generatedLineStart.`
        );
      }

      if (
        typeof generatedLineEnd !== 'number' ||
        !Number.isSafeInteger(generatedLineEnd) ||
        generatedLineEnd < generatedLineStart
      ) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] имеет неправильный generatedLineEnd.`
        );
      }

      if (
        !isNonEmptyString(sourceGraphId) ||
        !isNonEmptyString(sourceNodeId)
      ) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] не содержит Source Identity.`
        );
      }

      if (
        !isNonEmptyString(graphId) ||
        !isNonEmptyString(nodeId)
      ) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] содержит неправильный Operation Identity.`
        );
      }

      if (
        typeof ordinal !== 'number' ||
        !Number.isSafeInteger(ordinal) ||
        ordinal < 0
      ) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] содержит неправильный Operation Ordinal.`
        );
      }

      return {
        generatedLineStart,
        generatedLineEnd,

        operationId: {
          graphId,
          nodeId,
          ordinal
        },

        sourceGraphId,
        sourceNodeId
      };
    }
  );

  return {
    code: value.code,
    sourceMap
  };
}

/**
 * Генерирует полный Pawn Source через Rust Visual Compiler.
 *
 * Это основной production Codegen.
 *
 * Pipeline:
 * VisualProject JSON
 *   -> Rust Validator
 *   -> Visual IR Lowering
 *   -> Typed IR Validation
 *   -> Pawn Source Generator
 *   -> PawnGeneratedSource
 *
 * TypeScript Codegen здесь не используется.
 */
export async function generatePawnWithSourceMap(
  project: VisualProject
): Promise<PawnGeneratedSource> {
  const result = await invoke<unknown>(
    'generate_pawn_with_source_map_from_json',
    {
      json: JSON.stringify(project)
    }
  );

  return parsePawnGeneratedSource(result);
}

/**
 * Открывает внешний Visual Graph.
 *
 * Валидация структуры и размера выполняется Rust backend.
 */
export async function readExternalVisualProject():
  Promise<VisualProject | null> {
  const content = await invoke<string | null>(
    'read_external_graph'
  );

  if (content === null) {
    return null;
  }

  const value: unknown = JSON.parse(content);

  if (
    !value ||
    typeof value !== 'object' ||
    !('version' in value) ||
    value.version !== 1
  ) {
    throw new Error(
      'Неподдерживаемая версия VisualProject'
    );
  }

  return value as VisualProject;
}

/**
 * Сохраняет внешний Visual Graph.
 *
 * Rust выполняет проверку схемы и безопасную запись файла.
 */
export async function writeExternalVisualProject(
  project: VisualProject,
  defaultName: string
): Promise<boolean> {
  return invoke<boolean>(
    'write_external_graph',
    {
      content: JSON.stringify(project, null, 2),
      defaultName
    }
  );
}