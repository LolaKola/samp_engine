/**
 * Ключ последнего активного проекта Samp Engine.
 *
 * Отдельный от списка недавних проектов:
 * история может очищаться независимо от автоматического восстановления.
 */
export const LAST_ACTIVE_PROJECT_KEY = 'samp_engine_last_active_project';

/**
 * Читает последний активный путь проекта.
 *
 * @param {{ getItem: (key: string) => string | null }} storage
 * @returns {string | null}
 */
export function readLastActiveProject(storage) {
  try {
    const value = storage.getItem(LAST_ACTIVE_PROJECT_KEY);

    if (typeof value !== 'string' || !value.trim()) {
      return null;
    }

    return value.trim();
  } catch {
    // Недоступное хранилище не должно блокировать запуск приложения.
    return null;
  }
}

/**
 * Записывает последний активный путь проекта.
 *
 * @param {{ setItem: (key: string, value: string) => void }} storage
 * @param {string} root
 * @returns {boolean}
 */
export function writeLastActiveProject(storage, root) {
  if (typeof root !== 'string' || !root.trim()) {
    return false;
  }

  try {
    storage.setItem(
      LAST_ACTIVE_PROJECT_KEY,
      root.trim()
    );

    return true;
  } catch {
    return false;
  }
}

/**
 * Удаляет только указатель последнего активного проекта.
 *
 * Список недавних проектов не затрагивается.
 *
 * @param {{ removeItem: (key: string) => void }} storage
 * @returns {boolean}
 */
export function removeLastActiveProject(storage) {
  try {
    storage.removeItem(LAST_ACTIVE_PROJECT_KEY);
    return true;
  } catch {
    return false;
  }
}