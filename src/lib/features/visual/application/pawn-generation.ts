import { get } from 'svelte/store';

import type { PawnGeneratedSource } from '../domain/contracts';
import { project } from '../state/project';
import { generatePawnWithSourceMap as generateRustPawnSource } from './rust-compiler';

export async function generatePawnSource(): Promise<PawnGeneratedSource> {
  return generateRustPawnSource(get(project));
}

/**
 * Возвращает только Pawn-код из основного Rust Codegen.
 */
export async function generatePawnCode(): Promise<string> {
  const generated = await generatePawnSource();

  return generated.code;
}

