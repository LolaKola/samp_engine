import { get, writable } from 'svelte/store';

import type { ProjectInfo, RecentProject } from '../domain/contracts';
import { sameProjectPath } from '$lib/utils/project-paths.js';

const RECENT_PROJECTS_KEY = 'samp_engine_recent_projects';
const MAX_RECENT_PROJECTS = 12;

/** Безопасный доступ к WebView storage, включая SSR и запрет Storage. */
function getStorage(): Storage | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isRecentProject(value: unknown): value is RecentProject {
  if (!isRecord(value)) return false;

  return (
    typeof value.name === 'string' &&
    value.name.trim().length > 0 &&
    typeof value.root === 'string' &&
    value.root.trim().length > 0 &&
    typeof value.openedAt === 'number' &&
    Number.isFinite(value.openedAt)
  );
}

/** Читает историю, отбрасывая повреждённые и повторяющиеся записи. */
function loadRecentProjects(): RecentProject[] {
  const storage = getStorage();
  if (!storage) return [];

  try {
    const raw = storage.getItem(RECENT_PROJECTS_KEY);
    if (!raw) return [];

    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];

    const unique: RecentProject[] = [];

    for (const entry of parsed) {
      if (!isRecentProject(entry)) continue;
      if (unique.some((item) => sameProjectPath(item.root, entry.root))) continue;

      unique.push({
        name: entry.name.trim(),
        root: entry.root.trim(),
        openedAt: entry.openedAt
      });

      if (unique.length >= MAX_RECENT_PROJECTS) break;
    }

    return unique;
  } catch (error) {
    console.warn('Не удалось загрузить историю проектов:', error);
    return [];
  }
}

/** История проекта не зависит от активной сессии и раскладки UI. */
export const recentProjects = writable<RecentProject[]>(loadRecentProjects());

function persistRecentProjects(items: RecentProject[]): void {
  const storage = getStorage();
  if (!storage) return;

  try {
    storage.setItem(RECENT_PROJECTS_KEY, JSON.stringify(items));
  } catch (error) {
    console.warn('Не удалось сохранить историю проектов:', error);
  }
}

/** Добавляет успешно открытый проект в начало истории без дублей путей. */
export function recordRecentProject(info: ProjectInfo): void {
  const item: RecentProject = {
    name: info.manifest.name,
    root: info.root,
    openedAt: Date.now()
  };

  let next = [...get(recentProjects)];
  next = next.filter((entry) => !sameProjectPath(entry.root, item.root));
  next.unshift(item);
  next = next.slice(0, MAX_RECENT_PROJECTS);

  recentProjects.set(next);
  persistRecentProjects(next);
}

/** Очищает только историю, не удаляя последний активный проект. */
export function clearRecentProjects(): void {
  recentProjects.set([]);
  const storage = getStorage();

  if (!storage) return;

  try {
    storage.removeItem(RECENT_PROJECTS_KEY);
  } catch (error) {
    console.warn('Не удалось очистить историю проектов:', error);
  }
}

/** Сортирует историю без изменения сохранённого порядка при отображении. */
export function sortRecentProjects(by: 'date' | 'name'): void {
  recentProjects.update((items) => {
    const next = [...items];

    if (by === 'name') {
      next.sort((left, right) => left.name.localeCompare(right.name));
    } else {
      next.sort((left, right) => right.openedAt - left.openedAt);
    }

    return next;
  });
}
