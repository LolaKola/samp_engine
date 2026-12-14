import { writable } from 'svelte/store';

import type { TreeNode } from '../domain/contracts';
import { projectClient } from '../application/project-client';

/** Единственный источник дерева файлов для Project Explorer. */
export const projectTree = writable<TreeNode[]>([]);

// Защищает store от ответов старых запросов после refresh / switch / close.
let treeRequestRevision = 0;

/** Инвалидирует текущие запросы и очищает дерево активного проекта. */
export function clearProjectTree(): void {
  treeRequestRevision += 1;
  projectTree.set([]);
}

/**
 * Загружает дерево средствами Rust project_tree.
 *
 * Frontend не сканирует файловую систему самостоятельно. Ответ применяется,
 * только если запрос всё ещё последний и исходный Project Session активен.
 */
export async function refreshProjectTree(
  root: string,
  sessionId: string,
  isSessionCurrent: () => boolean
): Promise<TreeNode[]> {
  if (!root.trim()) {
    throw new Error('Корень Workspace не может быть пустым');
  }

  const requestRevision = ++treeRequestRevision;
  const tree = await projectClient.getProjectTree(root, 6, sessionId);

  if (
    requestRevision === treeRequestRevision &&
    isSessionCurrent()
  ) {
    projectTree.set(tree);
  }

  return tree;
}
