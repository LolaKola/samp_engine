import { toStore } from 'svelte/store';

// ============================================================================
// DIAGNOSTIC MODEL
// ============================================================================

export type VisualNodeDiagnostic = {
  severity: 'error' | 'warning' | 'information' | 'hint';

  code: string;

  message: string;

  graph_id?: string;

  node_id?: string;
};

// ============================================================================
// DIAGNOSTIC STATE
// ============================================================================

/**
 * Runtime diagnostics Visual Editor.
 *
 * Диагностики не являются частью сохранённого VisualProject.
 *
 * Они относятся к определённой ревизии графа и очищаются
 * при изменении проекта.
 */
let diagnosticsState = $state.raw<VisualNodeDiagnostic[]>([]);

/**
 * Совместимый интерфейс для существующих компонентов.
 */
export const visualNodeDiagnostics = toStore(
  () => diagnosticsState,
  (next: VisualNodeDiagnostic[]) => {
    diagnosticsState = [...next];
  }
);

// ============================================================================
// DIAGNOSTIC COMMANDS
// ============================================================================

/**
 * Очищает все Visual Diagnostics.
 */
export function clearVisualNodeDiagnostics(): void {
  diagnosticsState = [];
}

/**
 * Сохраняет только диагностики с привязкой к Blueprint Node.
 */
export function setVisualNodeDiagnostics(
  diagnostics: readonly VisualNodeDiagnostic[]
): void {
  diagnosticsState = diagnostics.filter(
    (diagnostic) =>
      Boolean(
        diagnostic.graph_id &&
        diagnostic.node_id
      )
  );
}