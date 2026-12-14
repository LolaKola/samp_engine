/**
 * Совместимый публичный API Visual Feature.
 *
 * Реализации разделены по назначению:
 * - rust-compiler.ts — единственная production-точка вызова Pawn Codegen;
 * - persistence.ts — открытие и сохранение внешних Visual Graph.
 *
 * Этот фасад сохраняет старые импорты из visual-api.ts.
 */
export {
  generatePawnWithSourceMap,
  parsePawnGeneratedSource
} from './rust-compiler';

export {
  readExternalVisualProject,
  writeExternalVisualProject
} from './persistence';
