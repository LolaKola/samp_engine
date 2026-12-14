import { invoke } from '@tauri-apps/api/core';

import type {
  PawnCompilerDiagnostic,
  PawnGeneratedSource,
  PawnOptimizationReport,
  PawnSourceMapping,
  VisualProject
} from '../domain/contracts';

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === 'string' && value.trim().length > 0;
}

/**
 * Проверяет ответ Rust Visual Compiler на границе Tauri IPC.
 *
 * invoke<T>() не валидирует фактический JSON во время выполнения,
 * поэтому Generated Source проверяется до передачи редактору.
 */
export function parsePawnGeneratedSource(value: unknown): PawnGeneratedSource {
  if (!isRecord(value)) {
    throw new Error('Rust Codegen вернул некорректный Generated Source.');
  }

  if (typeof value.code !== 'string') {
    throw new Error('Rust Codegen: отсутствует Pawn Source.');
  }

  if (!Array.isArray(value.sourceMap)) {
    throw new Error('Rust Codegen: отсутствует SourceMap.');
  }

  const sourceMap: PawnSourceMapping[] = value.sourceMap.map(
    (entry: unknown, index: number): PawnSourceMapping => {
      if (!isRecord(entry) || !isRecord(entry.operationId)) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] имеет неправильный формат.`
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

      if (!isNonEmptyString(sourceGraphId) || !isNonEmptyString(sourceNodeId)) {
        throw new Error(
          `Rust Codegen: SourceMap[${index}] не содержит Source Identity.`
        );
      }

      if (!isNonEmptyString(graphId) || !isNonEmptyString(nodeId)) {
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
        operationId: { graphId, nodeId, ordinal },
        sourceGraphId,
        sourceNodeId
      };
    }
  );

  if (!isRecord(value.optimizationReport)) {
    throw new Error('Rust Codegen: optimizationReport имеет неправильный формат.');
  }

  const optimizationKeys: (keyof PawnOptimizationReport)[] = [
    'foldedExpressions',
    'graphsProcessed',
    'iterations',
    'simplifiedBranches',
    'eliminatedBlocks',
    'removedExecutionEdges',
    'preservedDataEdges',
    'liveExpressions',
    'eliminatedExpressions',
    'preservedSideEffectExpressions',
    'eliminatedCommonSubexpressions'
  ];

  const optimizationReport = {} as PawnOptimizationReport;

  for (const key of optimizationKeys) {
    const count = value.optimizationReport[key];

    if (
      typeof count !== 'number' ||
      !Number.isSafeInteger(count) ||
      count < 0
    ) {
      throw new Error(`Rust Codegen: optimizationReport.${key} имеет неправильное значение.`);
    }

    optimizationReport[key] = count;
  }

  if (!Array.isArray(value.optimizationReport.passes)) {
    throw new Error('Rust Codegen: optimizationReport.passes имеет неправильный формат.');
  }

  const passes = value.optimizationReport.passes.map((entry: unknown, index: number) => {
    if (!isRecord(entry) || !isNonEmptyString(entry.name)) {
      throw new Error(`Rust Codegen: optimizationReport.passes[${index}] имеет неправильный формат.`);
    }

    const numericFields = [
      'graphsProcessed',
      'iterations',
      'optimizedItems',
      'removedItems',
      'preservedItems'
    ] as const;

    const parsed: {
      name: string;
      graphsProcessed: number;
      iterations: number;
      optimizedItems: number;
      removedItems: number;
      preservedItems: number;
    } = {
      name: entry.name,
      graphsProcessed: 0,
      iterations: 0,
      optimizedItems: 0,
      removedItems: 0,
      preservedItems: 0
    };

    for (const field of numericFields) {
      const count = entry[field];
      if (typeof count !== 'number' || !Number.isSafeInteger(count) || count < 0) {
        throw new Error(
          `Rust Codegen: optimizationReport.passes[${index}].${field} имеет неправильное значение.`
        );
      }
      parsed[field] = count;
    }

    return parsed;
  });

  optimizationReport.passes = passes;

  if (value.diagnostics !== undefined && !Array.isArray(value.diagnostics)) {
    throw new Error('Rust Codegen: diagnostics имеют неправильный формат.');
  }

  const diagnostics: PawnCompilerDiagnostic[] = Array.isArray(value.diagnostics)
    ? value.diagnostics.map((entry: unknown, index: number): PawnCompilerDiagnostic => {
        if (
          !isRecord(entry) ||
          entry.severity !== 'warning' ||
          entry.source !== 'visual' ||
          !isNonEmptyString(entry.code) ||
          !isNonEmptyString(entry.message) ||
          !isNonEmptyString(entry.graph_id) ||
          !isNonEmptyString(entry.node_id)
        ) {
          throw new Error(
            `Rust Codegen: diagnostics[${index}] имеет неправильный формат.`
          );
        }

        return {
          severity: 'warning',
          source: 'visual',
          code: entry.code,
          message: entry.message,
          graph_id: entry.graph_id,
          node_id: entry.node_id
        };
      })
    : [];

  return { code: value.code, sourceMap, diagnostics, optimizationReport };
}

/**
 * Production Pawn Codegen.
 *
 * TypeScript не генерирует Pawn: он передаёт VisualProject в Rust,
 * где выполняются Validator -> Typed IR -> Backend -> SourceMap.
 */
export async function generatePawnWithSourceMap(
  project: VisualProject
): Promise<PawnGeneratedSource> {
  const result = await invoke<unknown>(
    'generate_pawn_with_source_map_from_json',
    { json: JSON.stringify(project) }
  );

  return parsePawnGeneratedSource(result);
}
