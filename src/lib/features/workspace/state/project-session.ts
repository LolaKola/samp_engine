import { writable } from 'svelte/store';

import type {
  GeneratedArtifactsValidation,
  IncIndex,
  ProjectInfo,
  ProjectRecoveryState,
  ProjectSessionSnapshot
} from '../domain/contracts';

/**
 * Состояние принадлежит только активному Project Session.
 * Виджеты Workspace получают read-only store, а переходы проекта
 * выполняет coordinator в src/lib/stores/project.ts.
 */
export const projectInfo = writable<ProjectInfo | null>(null);

/** Snapshot backend-owned Project Session и fencing token. */
export const projectSession = writable<ProjectSessionSnapshot | null>(null);
export const generatedArtifactsValidation =
  writable<GeneratedArtifactsValidation | null>(null);
export const includeIndex = writable<IncIndex | null>(null);
export const projectRecovery =
  writable<ProjectRecoveryState | null>(null);

/**
 * Очищает данные закрываемой сессии, не затрагивая recovery-сообщение:
 * его жизненный цикл управляется отдельно StartScreen / restoreActiveProject.
 */
export function clearProjectSessionState(): void {
  projectInfo.set(null);
  projectSession.set(null);
  generatedArtifactsValidation.set(null);
  includeIndex.set(null);
}
