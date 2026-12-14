/**
 * Compatibility facade для прежнего пути $lib/stores/pawnEditor.
 * Состояние остаётся единым и реализовано в Pawn Editor Feature.
 */
export * from '$lib/features/pawn-editor/state/documents';
export type { PawnEditorDocument } from '$lib/features/pawn-editor/domain/contracts';
