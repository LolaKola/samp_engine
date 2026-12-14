import { invoke } from '@tauri-apps/api/core';

import type { VisualProject } from '../domain/contracts';

/**
 * Открывает внешний Visual Graph.
 *
 * Rust проверяет путь, размер файла, UTF-8, JSON и схему проекта
 * до передачи содержимого Frontend.
 */
export async function readExternalVisualProject(): Promise<VisualProject | null> {
  const content = await invoke<string | null>('read_external_graph');

  if (content === null) {
    return null;
  }

  const value: unknown = JSON.parse(content);

  if (
    !value ||
    typeof value !== 'object' ||
    !('version' in value) ||
    value.version !== 1
  ) {
    throw new Error('Неподдерживаемая версия VisualProject');
  }

  return value as VisualProject;
}

/**
 * Сохраняет внешний Visual Graph.
 *
 * Проверка схемы, выбор пути и безопасная запись выполняются Rust backend.
 */
export async function writeExternalVisualProject(
  project: VisualProject,
  defaultName: string
): Promise<boolean> {
  return invoke<boolean>('write_external_graph', {
    content: JSON.stringify(project, null, 2),
    defaultName
  });
}
