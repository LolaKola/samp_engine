import { get } from 'svelte/store';

import type { PawnGeneratedSource } from '../domain/contracts';
import { project } from '../state/project';
import { generatePawnWithSourceMap } from './rust-compiler';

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

/**
 * Старый TypeScript Codegen.
 *
 * Оставлен исключительно для preview / parity / migration tests.
 * Не использовать как production-генератор.
 */
