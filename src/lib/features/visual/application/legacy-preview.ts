import { get } from 'svelte/store';

import type { GraphNode } from '../domain/contracts';
import { project } from '../state/project';
import { generatePawnCode as generateLegacyPawnCode } from '$lib/visual/codegen';

/**
 * Сбор значений по умолчанию для legacy preview.
 * Не используется Rust Compiler и не участвует в production Codegen.
 */
export function collectPinDefaults(): Record<string, string> {
  const p = get(project);
  const out: Record<string, string> = {};
  const take = (nodes: GraphNode[]) => {
    for (const n of nodes) {
      if (!n.pinValues) continue;
      for (const [pid, val] of Object.entries(n.pinValues)) {
        out[pid] = val;
      }
    }
  };
  take(p.eventGraph.nodes);
  for (const f of p.functions) take(f.nodes);
  return out;
}

/**
 * Генерирует Pawn Source через основной Rust Visual Compiler.
 *
 * Возвращает полный Generated Source вместе с SourceMap.
 */

/**
 * Только preview/parity для миграционных проверок.
 * Production Pawn Source всегда генерирует Rust Visual Compiler.
 */
export function generatePawnPreviewCode(): string {
  return generateLegacyPawnCode(
    get(project),
    collectPinDefaults()
  );
}
