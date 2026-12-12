import { invoke } from '@tauri-apps/api/core';

import type { VisualProject } from './contracts';

/**
 * Открывает внешний Visual Graph.
 *
 * Валидация структуры и размера выполняется Rust backend.
 */
export async function readExternalVisualProject():
  Promise<VisualProject | null> {
  const content = await invoke<string | null>(
    'read_external_graph'
  );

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
    throw new Error(
      'Неподдерживаемая версия VisualProject'
    );
  }

  return value as VisualProject;
}

/**
 * Сохраняет внешний Visual Graph.
 *
 * Rust выполняет проверку схемы и безопасную запись файла.
 */
export async function writeExternalVisualProject(
  project: VisualProject,
  defaultName: string
): Promise<boolean> {
  return invoke<boolean>(
    'write_external_graph',
    {
      content: JSON.stringify(project, null, 2),
      defaultName
    }
  );
}