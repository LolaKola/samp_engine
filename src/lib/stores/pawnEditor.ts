import { get, writable } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import { projectInfo } from '$lib/stores/project';
import {
  normalizeProjectPath as normalizePath,
  projectPathKey as pathKey,
  relativeProjectPath as relativePathFromRoot
} from '$lib/utils/project-paths.js';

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

// ============================================================================
// PAWN DOCUMENT AUTOSAVE
// ============================================================================

// Задержка автосохранения после последнего изменения текста.
const PAWN_AUTOSAVE_DELAY_MS = 1200;

// Отдельный таймер и операция сохранения для каждого документа.
// Это позволяет редактировать несколько вкладок независимо.
const pawnAutosaveTimers = new Map<
  string,
  ReturnType<typeof setTimeout>
>();

const pawnSaveOperations = new Map<string, Promise<void>>();

// Версии сохраняются между закрытием и повторным открытием вкладки.
const documentVersions = new Map<string, number>();

let trackedProjectRoot: string | null = get(projectInfo)?.root ?? null;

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
 * Перед сбросом отменяем все ожидающие таймеры автосохранения.
 */
export function resetPawnEditor() {
  for (const timer of pawnAutosaveTimers.values()) {
    clearTimeout(timer);
  }

  pawnAutosaveTimers.clear();

  pawnEditorTabs.set([]);
  activePawnEditorPath.set(null);
  documentVersions.clear();
}

/**
 * Удаляет ожидающий таймер автосохранения документа.
 */
function clearPawnAutosaveTimer(path: string): void {
  const key = pathKey(path);
  const timer = pawnAutosaveTimers.get(key);

  if (timer) {
    clearTimeout(timer);
    pawnAutosaveTimers.delete(key);
  }
}

/**
 * Находит документ по нормализованному абсолютному пути.
 */
function findPawnDocument(path: string): PawnEditorDocument | undefined {
  const key = pathKey(path);

  return get(pawnEditorTabs).find(
    (document) => pathKey(document.path) === key
  );
}

/**
 * Планирует автоматическое сохранение Pawn-файла.
 *
 * Таймер сбрасывается при каждом новом изменении текста.
 * Если auto_save выключен в Project Settings, автосохранение
 * не запускается. Принудительное сохранение перед переключением
 * проекта от этой настройки не зависит.
 */
function schedulePawnDocumentAutosave(path: string): void {
  const document = findPawnDocument(path);
  const info = get(projectInfo);

  if (
    !document ||
    !document.isDirty ||
    !info?.manifest.settings.auto_save
  ) {
    clearPawnAutosaveTimer(path);
    return;
  }

  clearPawnAutosaveTimer(path);

  const key = pathKey(path);

  const timer = setTimeout(() => {
    pawnAutosaveTimers.delete(key);

    const currentInfo = get(projectInfo);
    const currentDocument = findPawnDocument(path);

    // Если автосохранение отключили или документ уже сохранён,
    // не запускаем устаревшую операцию.
    if (
      !currentInfo?.manifest.settings.auto_save ||
      !currentDocument?.isDirty
    ) {
      return;
    }

    savePawnDocument(path).catch((error) => {
      console.warn(
        `Не удалось автоматически сохранить Pawn-файл '${document.relativePath}':`,
        error
      );
    });
  }, PAWN_AUTOSAVE_DELAY_MS);

  pawnAutosaveTimers.set(key, timer);
}

/**
 * Отменяет ожидающий таймер автосохранения.
 *
 * Если сохранение уже выполняется, возвращает его Promise,
 * чтобы вызывающий код мог дождаться завершения записи.
 */
export function cancelPawnDocumentAutosave(
  path: string
): Promise<void> {
  clearPawnAutosaveTimer(path);

  const key = pathKey(path);

  const pending = pawnSaveOperations.get(key);

  return pending
    ? pending.catch(() => undefined)
    : Promise.resolve();
}

/**
 * Сохраняет текущую версию Pawn-документа.
 *
 * Важно:
 * - Сначала синхронизируем текст с Pawn Workspace.
 * - Затем записываем снимок текста на диск.
 * - После записи отмечаем сохранённым именно этот снимок.
 *
 * Если пользователь успел изменить документ во время записи,
 * новая версия останется dirty и получит новый таймер.
 */
export async function savePawnDocument(path: string): Promise<void> {
  const key = pathKey(path);

  clearPawnAutosaveTimer(path);

  // Не запускаем параллельную запись одного и того же файла.
  const pending = pawnSaveOperations.get(key);

  if (pending) {
    await pending;

    const latestDocument = findPawnDocument(path);

    // Пока выполнялась предыдущая запись, текст мог измениться.
    // В таком случае сохраняем уже последнюю версию.
    if (latestDocument?.isDirty) {
      await savePawnDocument(latestDocument.path);
    }

    return;
  }

  const info = get(projectInfo);

  if (!info) {
    throw new Error('Проект не открыт');
  }

  const document = findPawnDocument(path);

  if (!document || !document.isDirty) {
    return;
  }

  // Фиксируем снимок: именно эти данные отправляются на диск.
  const snapshot: PawnEditorDocument = {
    ...document
  };

  const operation = (async () => {
    // Обновляем документ в Pawn Workspace перед записью.
    await invoke<string>('pawn_document_open', {
      path: snapshot.path,
      source: snapshot.source,
      version: snapshot.version
    });

    if (get(projectInfo)?.root !== info.root) {
      throw new Error(
        'Активный проект изменился во время сохранения Pawn-файла'
      );
    }

    // Записываем только пользовательский Pawn Source.
    // Generated Pawn и Visual Graph не затрагиваются.
    await invoke<void>('write_project_file', {
      root: info.root,
      relativePath: snapshot.relativePath,
      content: snapshot.source
    });

    if (get(projectInfo)?.root !== info.root) {
      throw new Error(
        'Активный проект изменился после записи Pawn-файла'
      );
    }

    // Отмечаем сохранённым именно записанный снимок.
    markPawnDocumentSaved(
      snapshot.path,
      snapshot.source
    );
  })();

  pawnSaveOperations.set(key, operation);

  try {
    await operation;
  } finally {
    if (pawnSaveOperations.get(key) === operation) {
      pawnSaveOperations.delete(key);
    }
  }

  const latestDocument = findPawnDocument(path);

  // Новые изменения, появившиеся во время записи,
  // не считаются сохранёнными.
  if (latestDocument?.isDirty) {
    schedulePawnDocumentAutosave(latestDocument.path);
  }
}

/**
 * Принудительно сохраняет все изменённые Pawn-вкладки.
 *
 * Используется перед созданием, открытием и закрытием проекта.
 * Ошибка записи прерывает переход — изменённые данные
 * не должны исчезать при сбросе редактора.
 */
export async function flushPawnEditorAutosaves(): Promise<void> {
  const info = get(projectInfo);

  const dirtyDocuments = get(pawnEditorTabs).filter(
    (document) => document.isDirty
  );

  if (dirtyDocuments.length === 0) {
    return;
  }

  if (!info) {
    throw new Error(
      'Нельзя сохранить Pawn-документы: проект не открыт'
    );
  }

  for (const document of dirtyDocuments) {
    if (get(projectInfo)?.root !== info.root) {
      throw new Error(
        'Активный проект изменился во время сохранения документов'
      );
    }

    await savePawnDocument(document.path);
  }

  if (get(projectInfo)?.root !== info.root) {
    throw new Error(
      'Активный проект изменился после сохранения документов'
    );
  }

  const remaining = get(pawnEditorTabs).filter(
    (document) => document.isDirty
  );

  if (remaining.length > 0) {
    const names = remaining
      .map((document) => document.relativePath)
      .join(', ');

    throw new Error(
      `Не удалось сохранить все Pawn-документы: ${names}`
    );
  }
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

  // После изменения текста запускаем или сбрасываем debounce.
  // Если пользователь вернул исходное содержимое, таймер больше не нужен.
  if (updated) {
    if (updated.isDirty) {
      schedulePawnDocumentAutosave(updated.path);
    } else {
      clearPawnAutosaveTimer(updated.path);
    }
  }

  return updated;
}

/**
 * Обновляет состояние документа после успешной записи на диск.
 *
 * savedSource — конкретный снимок, который действительно записан.
 * Если редактор успел получить новый текст, документ останется dirty.
 */
export function markPawnDocumentSaved(
  path: string,
  savedSource?: string
): void {
  const key = pathKey(path);

  let remainsDirty = false;

  pawnEditorTabs.update((tabs) =>
    tabs.map((document) => {
      if (pathKey(document.path) !== key) {
        return document;
      }

      const persistedSource = savedSource ?? document.source;
      const isDirty = document.source !== persistedSource;

      remainsDirty = isDirty;

      return {
        ...document,
        savedSource: persistedSource,
        isDirty
      };
    })
  );

  if (remainsDirty) {
    schedulePawnDocumentAutosave(path);
  } else {
    clearPawnAutosaveTimer(path);
  }
}

/**
 * Удаляет вкладку из frontend Store.
 *
 * Backend-документ предварительно закрывается отдельной Tauri-командой.
 */
export function removePawnDocumentTab(path: string): void {
  // Закрываем вкладку — отменяем ещё не начавшееся автосохранение.
  clearPawnAutosaveTimer(path);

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