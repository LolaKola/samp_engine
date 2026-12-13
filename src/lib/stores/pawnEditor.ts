import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { projectInfo } from '$lib/stores/project';

export type PawnEditorDocument = {
  path: string;
  relativePath: string;
  uri: string;
  name: string;

  source: string;
  savedSource: string;

  version: number;
  isDirty: boolean;
};

export const pawnEditorTabs = writable<PawnEditorDocument[]>([]);

export const activePawnEditorPath = writable<string | null>(null);

// Версии сохраняются между закрытием и повторным открытием вкладки.
const documentVersions = new Map<string, number>();

let trackedProjectRoot: string | null = get(projectInfo)?.root ?? null;

/**
 * Нормализует абсолютный путь для сравнения и передачи между frontend
 * и Rust backend.
 *
 * Windows canonicalize() может возвращать:
 *   \\?\E:\Projects\Enex
 *
 * Native File Dialog обычно возвращает:
 *   E:\Projects\Enex
 *
 * Оба варианта должны обозначать один и тот же путь.
 */
function normalizePath(path: string): string {
  let normalized = path.replace(/\\/g, '/');

  // Windows extended UNC:
  // \\?\UNC\server\share -> //server/share
  const extendedUncPrefix = '//?/unc/';

  if (normalized.toLowerCase().startsWith(extendedUncPrefix)) {
    normalized = `//${normalized.slice(extendedUncPrefix.length)}`;
  }
  // Windows extended drive:
  // \\?\E:\Projects -> E:/Projects
  else if (/^\/\/\?\/[a-zA-Z]:\//.test(normalized)) {
    normalized = normalized.slice(4);
  }

  return normalized.replace(/\/+$/, '');
}

/**
 * Windows drive и UNC paths сравниваются без учёта регистра.
 */
function isWindowsPath(path: string): boolean {
  return (
    /^[a-zA-Z]:\//.test(path) ||
    path.startsWith('//')
  );
}

function pathKey(path: string): string {
  const normalized = normalizePath(path);

  return isWindowsPath(normalized)
    ? normalized.toLowerCase()
    : normalized;
}

function relativePathFromRoot(root: string, path: string): string {
  const normalizedRoot = normalizePath(root);
  const normalizedPath = normalizePath(path);

  const windowsPath =
    isWindowsPath(normalizedRoot) ||
    isWindowsPath(normalizedPath);

  const compareRoot = windowsPath
    ? normalizedRoot.toLowerCase()
    : normalizedRoot;

  const comparePath = windowsPath
    ? normalizedPath.toLowerCase()
    : normalizedPath;

  const rootPrefix = `${compareRoot}/`;

  if (!comparePath.startsWith(rootPrefix)) {
    throw new Error('Файл находится за пределами активного проекта');
  }

  return normalizedPath
    .slice(normalizedRoot.length + 1)
    .replace(/^\/+/, '');
}

function nextVersion(path: string, previous = 0): number {
  const key = pathKey(path);

  const version = Math.max(
    documentVersions.get(key) ?? 0,
    previous
  ) + 1;

  documentVersions.set(key, version);

  return version;
}

/**
 * Сбрасывает состояние Pawn Editor.
 *
 * Вызывается автоматически при переключении проекта.
 */
export function resetPawnEditor() {
  pawnEditorTabs.set([]);
  activePawnEditorPath.set(null);
  documentVersions.clear();
}

/**
 * При смене проекта старые вкладки не должны попадать
 * в новый Workspace.
 */
projectInfo.subscribe((info) => {
  const root = info?.root ?? null;

  if (root !== trackedProjectRoot) {
    trackedProjectRoot = root;
    resetPawnEditor();
  }
});

/**
 * Открывает .pwn или .inc внутри активного проекта.
 *
 * Если документ уже открыт, переключается на его вкладку.
 */
export async function openPawnDocument(
  requestedPath: string
): Promise<PawnEditorDocument> {
  const info = get(projectInfo);

  if (!info) {
    throw new Error('Сначала открой проект');
  }

  const path = normalizePath(requestedPath);
  const key = pathKey(path);

  const existing = get(pawnEditorTabs).find(
    (document) => pathKey(document.path) === key
  );

  if (existing) {
    activePawnEditorPath.set(existing.path);
    return existing;
  }

  const extension = path.split('.').pop()?.toLowerCase();

  if (extension !== 'pwn' && extension !== 'inc') {
    throw new Error('Pawn Editor поддерживает только .pwn и .inc');
  }

  const relativePath = relativePathFromRoot(info.root, path);

  // Считываем исходный текст средствами защищённой Tauri-команды.
  const source = await invoke<string>('read_project_file', {
    root: info.root,
    relativePath
  });

  // Пока выполнялось чтение, пользователь мог переключить проект.
  if (get(projectInfo)?.root !== info.root) {
    throw new Error('Активный проект изменился во время открытия файла');
  }

  const version = nextVersion(path);

  const uri = await invoke<string>('pawn_document_open', {
    path,
    source,
    version
  });

  if (get(projectInfo)?.root !== info.root) {
    throw new Error('Активный проект изменился во время регистрации документа');
  }

  const document: PawnEditorDocument = {
    path,
    relativePath,
    uri,
    name: path.split('/').pop() ?? path,

    source,
    savedSource: source,

    version,
    isDirty: false
  };

  pawnEditorTabs.update((tabs) => [
    ...tabs,
    document
  ]);

  activePawnEditorPath.set(path);

  return document;
}

/**
 * Обновляет текст открытого документа.
 *
 * Каждое изменение текста увеличивает версию.
 */
export function updatePawnDocument(
  path: string,
  source: string
): PawnEditorDocument | null {
  const key = pathKey(path);

  let updated: PawnEditorDocument | null = null;

  pawnEditorTabs.update((tabs) =>
    tabs.map((document) => {
      if (pathKey(document.path) !== key) {
        return document;
      }

      if (document.source === source) {
        updated = document;
        return document;
      }

      const version = nextVersion(
        document.path,
        document.version
      );

      updated = {
        ...document,
        source,
        version,
        isDirty: source !== document.savedSource
      };

      return updated;
    })
  );

  return updated;
}

/**
 * Обновляет состояние документа после успешного сохранения.
 */
export function markPawnDocumentSaved(path: string): void {
  const key = pathKey(path);

  pawnEditorTabs.update((tabs) =>
    tabs.map((document) => {
      if (pathKey(document.path) !== key) {
        return document;
      }

      return {
        ...document,
        savedSource: document.source,
        isDirty: false
      };
    })
  );
}

/**
 * Удаляет вкладку из frontend Store.
 *
 * Backend-документ предварительно закрывается отдельной Tauri-командой.
 */
export function removePawnDocumentTab(path: string): void {
  const key = pathKey(path);

  let nextActivePath: string | null = null;

  pawnEditorTabs.update((tabs) => {
    const nextTabs = tabs.filter(
      (document) => pathKey(document.path) !== key
    );

    nextActivePath = nextTabs.length > 0
    ? nextTabs[nextTabs.length - 1].path
    : null;

    return nextTabs;
  });

  if (
    get(activePawnEditorPath) &&
    pathKey(get(activePawnEditorPath)!) === key
  ) {
    activePawnEditorPath.set(nextActivePath);
  }

  // documentVersions намеренно не удаляем:
  // backend сохраняет последнюю версию документа даже после close.
}