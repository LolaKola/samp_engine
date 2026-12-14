import { writable } from 'svelte/store';

export type VisualNodeDiagnostic = {
  severity: 'error' | 'warning' | 'information' | 'hint';
  code: string;
  message: string;

  graph_id?: string;
  node_id?: string;
};

/**
 * Диагностики Rust Pawn Compiler, связанные с Visual Nodes.
 *
 * Хранятся отдельно от сохранённого VisualProject:
 * compiler diagnostics — это runtime state редактора.
 */
export const visualNodeDiagnostics = writable<VisualNodeDiagnostic[]>([]);

/**
 * Удаляет устаревшие подсветки.
 */
export function clearVisualNodeDiagnostics(): void {
  visualNodeDiagnostics.set([]);
}

/**
 * Оставляет только диагностики с полноценной привязкой к Visual Node.
 */
export function setVisualNodeDiagnostics(
  diagnostics: readonly VisualNodeDiagnostic[]
): void {
  visualNodeDiagnostics.set(
    diagnostics.filter(
      (diagnostic) =>
        Boolean(diagnostic.graph_id && diagnostic.node_id)
    )
  );
}
