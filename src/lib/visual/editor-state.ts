import { writable } from 'svelte/store';

import type { PinType } from './contracts';

export type GraphView = 'event' | string;

/**
 * Текущая открытая вкладка графа.
 *
 * Это состояние редактора, а не часть сохранённого VisualProject.
 */
export const currentView = writable<GraphView>('event');

/**
 * UI selection.
 */
export const selectedNodeIds = writable<Set<string>>(new Set());

export const selectedVarId = writable<string | null>(null);

export const selectedFnId = writable<string | null>(null);

export const detailsFocus = writable<
  'node' | 'var' | 'fn' | null
>(null);

/**
 * Canvas camera.
 *
 * Camera state не должен попадать в Pawn Compiler IR.
 */
export const camera = writable({
  x: 0,
  y: 0,
  zoom: 1
});

/**
 * Текущее создаваемое соединение.
 */
export const linking = writable<{
  fromNode: string;
  fromPin: string;
  pinType: PinType;
  direction: 'input' | 'output';
  mouseX: number;
  mouseY: number;
} | null>(null);