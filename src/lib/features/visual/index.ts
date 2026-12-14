// ============================================================================
// SAMP ENGINE — VISUAL FEATURE PUBLIC API
// ============================================================================

// ----------------------------------------------------------------------------
// DOMAIN
// ----------------------------------------------------------------------------

// Типы визуального проекта, графов, узлов, соединений и переменных.
export * from './domain/types';

// Контракты Generated Pawn Source и SourceMap.
export type {
  PawnOperationId,
  PawnSourceMapping,
  PawnGeneratedSource
} from './domain/contracts';

// ----------------------------------------------------------------------------
// APPLICATION
// ----------------------------------------------------------------------------

// Tauri API и интеграция с Rust Visual Compiler.
export {
  generatePawnWithSourceMap,
  readExternalVisualProject,
  writeExternalVisualProject
} from './application/visual-api';