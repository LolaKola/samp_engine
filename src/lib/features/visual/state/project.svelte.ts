import { toStore } from 'svelte/store';

import type { VisualProject } from '../domain/contracts';

import {
  createEmptyProject
} from '../domain/types';

// ============================================================================
// VISUAL PROJECT STATE
// ============================================================================

/**
 * Единственный источник истины для Visual Project.
 *
 * $state.raw используется потому, что VisualProject обновляется
 * иммутабельно: каждая операция создаёт новый объект проекта.
 *
 * Это позволяет не создавать глубокие Proxy для огромных графов.
 */
let visualProjectState = $state.raw<VisualProject>(
  createEmptyProject('My Gamemode')
);

/**
 * Совместимый публичный интерфейс.
 *
 * Нужен существующим компонентам, которые пока используют:
 * - $project;
 * - project.subscribe();
 * - project.update();
 * - project.set().
 *
 * Внутреннее состояние принадлежит Runes.
 */
export const project = toStore(
  () => visualProjectState,
  (next: VisualProject) => {
    visualProjectState = next;
  }
);