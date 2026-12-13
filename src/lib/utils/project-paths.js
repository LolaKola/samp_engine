/**
 * Нормализует путь Windows / Unix для безопасного сравнения.
 *
 * Windows canonicalize():
 *   \\?\C:\Projects\Enex
 *
 * File Dialog:
 *   C:\Projects\Enex
 *
 * Результат:
 *   C:/Projects/Enex
 *
 * Поддерживает:
 * - Windows drive paths;
 * - Windows extended-length paths;
 * - Windows UNC paths;
 * - Windows extended UNC paths;
 * - Unix absolute paths.
 */

/**
 * @param {string} path
 * @returns {string}
 */
export function normalizeProjectPath(path) {
  let normalized = path.replace(/\\/g, '/');

  // Extended UNC:
  // \\?\UNC\server\share -> //server/share
  if (normalized.toLowerCase().startsWith('//?/unc/')) {
    normalized = `//${normalized.slice(8)}`;
  }

  // Extended drive:
  // \\?\C:\Projects -> C:/Projects
  else if (
    normalized.toLowerCase().startsWith('//?/') &&
    /^[a-zA-Z]:\//.test(normalized.slice(4))
  ) {
    normalized = normalized.slice(4);
  }

  const withoutTrailingSeparators = normalized.replace(/\/+$/, '');

  // Сохраняем корень диска C:/, а не превращаем его в C:.
  if (/^[a-zA-Z]:$/.test(withoutTrailingSeparators)) {
    return `${withoutTrailingSeparators}/`;
  }

  // Сохраняем Unix root.
  if (!withoutTrailingSeparators && normalized.startsWith('/')) {
    return '/';
  }

  return withoutTrailingSeparators;
}

/**
 * Определяет абсолютный Windows-путь.
 *
 * @param {string} path
 * @returns {boolean}
 */
export function isWindowsAbsoluteProjectPath(path) {
  const normalized = normalizeProjectPath(path);

  return (
    /^[a-zA-Z]:\//.test(normalized) ||
    normalized.startsWith('//')
  );
}

/**
 * Формирует ключ для сравнения путей.
 *
 * Windows paths регистронезависимы.
 * Unix paths остаются регистрозависимыми.
 *
 * @param {string} path
 * @returns {string}
 */
export function projectPathKey(path) {
  const normalized = normalizeProjectPath(path);

  return isWindowsAbsoluteProjectPath(normalized)
    ? normalized.toLowerCase()
    : normalized;
}

/**
 * Проверяет, обозначают ли два пути один и тот же файл.
 *
 * @param {string} left
 * @param {string} right
 * @returns {boolean}
 */
export function sameProjectPath(left, right) {
  const normalizedLeft = normalizeProjectPath(left);
  const normalizedRight = normalizeProjectPath(right);

  const leftIsWindows = isWindowsAbsoluteProjectPath(normalizedLeft);
  const rightIsWindows = isWindowsAbsoluteProjectPath(normalizedRight);

  if (leftIsWindows !== rightIsWindows) {
    return false;
  }

  return projectPathKey(normalizedLeft) === projectPathKey(normalizedRight);
}

/**
 * Получает относительный путь к файлу внутри Project Root.
 *
 * Не допускает:
 * - файлы за пределами проекта;
 * - совпадение с самим каталогом root;
 * - traversal через . и ..;
 * - несовпадение типов абсолютных путей.
 *
 * @param {string} root
 * @param {string} path
 * @returns {string}
 */
export function relativeProjectPath(root, path) {
  const normalizedRoot = normalizeProjectPath(root);
  const normalizedPath = normalizeProjectPath(path);

  const rootIsWindows = isWindowsAbsoluteProjectPath(normalizedRoot);
  const pathIsWindows = isWindowsAbsoluteProjectPath(normalizedPath);

  if (rootIsWindows !== pathIsWindows) {
    throw new Error(
      'Файл находится за пределами активного проекта'
    );
  }

  const compareRoot = rootIsWindows
    ? normalizedRoot.toLowerCase()
    : normalizedRoot;

  const comparePath = pathIsWindows
    ? normalizedPath.toLowerCase()
    : normalizedPath;

  const rootPrefix = compareRoot.endsWith('/')
    ? compareRoot
    : `${compareRoot}/`;

  if (!comparePath.startsWith(rootPrefix)) {
    throw new Error(
      'Файл находится за пределами активного проекта'
    );
  }

  const relativePath = normalizedPath
    .slice(rootPrefix.length)
    .replace(/^\/+/, '');

  const components = relativePath.split('/');

  if (
    !relativePath ||
    components.some(
      (component) =>
        !component ||
        component === '.' ||
        component === '..'
    )
  ) {
    throw new Error(
      'Путь Pawn-файла содержит недопустимые компоненты'
    );
  }

  return relativePath;
}