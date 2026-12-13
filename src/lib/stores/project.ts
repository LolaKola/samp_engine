import { visualNodeDiagnostics } from '$lib/visual/diagnostics';
import { writable, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import {
  project as visualProject,
  loadProject,
  resetVisualProject,
  toJSON
} from '$lib/visual/store';
import {
  generatePawnWithSourceMap
} from '$lib/visual/api';

import type {
  VisualProject
} from '$lib/visual/contracts';
import { resetWorkspaceState } from '$lib/stores/app';
import {
  readLastActiveProject,
  writeLastActiveProject,
  removeLastActiveProject
} from '$lib/utils/project-session.js';

export type ProjectSettings = {
  pawncc_path: string;
  include_paths: string[];
  compile_args: string[];
  auto_save: boolean;
  theme: string;
};

export type ProjectManifest = {
  version: number;
  name: string;
  created_at: string;

  /** Пользовательский Pawn Source. */
  main_script: string;

  /** Отдельный Pawn Source, созданный Visual Compiler. */
  generated_script: string;

  /** Отдельный JSON-файл с SourceMap сгенерированного Pawn Source. */
  generated_source_map: string;

  /** Подтверждённое состояние Generated Artifact Bundle. */
  generated_artifacts?: GeneratedArtifactsState | null;

  /** VisualProject JSON. */
  visual_graph: string;

  settings: ProjectSettings;
};

export type GeneratedArtifactsState = {
  revision: number;

  graphFingerprint: string;
  sourceFingerprint: string;
  sourceMapFingerprint: string;

  committedAt: string;
};

export type GeneratedArtifactsValidation = {
  status: 'current' | 'stale' | 'missing' | 'untracked';

  revision: number | null;

  mismatches: string[];

  state: GeneratedArtifactsState | null;
};

export type ProjectInfo = {
  root: string;
  manifest: ProjectManifest;
};

export type IncNative = {
  name: string;
  return_type: string;
  params: { name: string; type_hint: string; is_ref?: boolean; is_const?: boolean }[];
  source_file: string;
  line: number;
};

export type IncIndex = {
  files: {
    path: string;
    name: string;
    natives: IncNative[];
    forwards: IncNative[];
    defines: { name: string; value: string; source_file: string }[];
    includes: string[];
  }[];
  natives: IncNative[];
  defines: { name: string; value: string; source_file: string }[];
};

// =============================================================
// Backend Diagnostics
// =============================================================

export type DiagnosticSeverity =
  | 'error'
  | 'warning'
  | 'information'
  | 'hint';

export type DiagnosticSource =
  | 'pawn'
  | 'compiler'
  | 'visual'
  | 'project'
  | 'debugger';

export type DiagnosticPosition = {
  line: number;
  character: number;
};

export type DiagnosticRange = {
  start: DiagnosticPosition;
  end: DiagnosticPosition;
};

export type DiagnosticLocation = {
  uri: string;
  range: DiagnosticRange;
};

export type DiagnosticRelatedInformation = {
  location: DiagnosticLocation;
  message: string;
};

export type Diagnostic = {
  severity: DiagnosticSeverity;
  source: DiagnosticSource;
  code: string;
  message: string;

  location?: DiagnosticLocation;
  related_information?: DiagnosticRelatedInformation[];

  graph_id?: string;
  node_id?: string;
};

// =============================================================
// Compile Result
// =============================================================

export type CompileResult = {
  success: boolean;
  exit_code: number;
  stdout: string;
  stderr: string;
  output_amx: string | null;
  command: string;

  diagnostics: Diagnostic[];
};

// ============================================================================
// RUST PAWN SOURCE MAP CONTRACT
// ============================================================================

export type PawnSourceMapping = {
  generatedLineStart: number;
  generatedLineEnd: number;

  operationId: {
    graphId: string;
    nodeId: string;
    ordinal: number;
  };

  sourceGraphId: string;
  sourceNodeId: string;
};

export type PawnGeneratedSource = {
  code: string;
  sourceMap: PawnSourceMapping[];
};

export type TreeNode = {
  name: string;
  path: string;
  is_dir: boolean;
  children: TreeNode[];
};

export const projectInfo = writable<ProjectInfo | null>(null);
export const generatedArtifactsValidation = writable<GeneratedArtifactsValidation | null>(null);
export const includeIndex = writable<IncIndex | null>(null);
export const lastCompile = writable<CompileResult | null>(null);
export const compileLog = writable<string>('');
export const saveStatus = writable<string>('');
export const projectTree = writable<TreeNode[]>([]);

let autoTimer: ReturnType<typeof setTimeout> | null = null;
let autosaveSuspended = false;

// ============================================================================
// PROJECT LIFECYCLE SERIALIZATION
// ============================================================================

// Все операции создания, открытия и закрытия проекта выполняются
// последовательно. Это предотвращает рассинхронизацию Rust и Frontend.
let projectTransitionQueue: Promise<void> = Promise.resolve();

/**
 * Добавляет операцию жизненного цикла проекта в общую очередь.
 *
 * Ошибка одной операции передаётся её вызывающему коду,
 * но не блокирует выполнение следующих операций.
 */
function enqueueProjectTransition<T>(
  operation: () => Promise<T>
): Promise<T> {
  const result = projectTransitionQueue.then(
    operation,
    operation
  );

  // Очередь продолжает работу независимо от результата операции.
  projectTransitionQueue = result.then(
    () => undefined,
    () => undefined
  );

  return result;
}

// Текущая операция автоматического сохранения Visual Graph.
let visualAutosaveInFlight: Promise<void> | null = null;

// Последняя ошибка автосохранения.
// Не разрешаем переключить проект, если Graph не удалось сохранить.
let visualAutosaveError: unknown = null;

export type RecentProject = { name: string; root: string; openedAt: number };
const RECENT_KEY = 'samp_engine_recent_projects';

export const recentProjects = writable<RecentProject[]>(loadRecent());

// ============================================================================
// PERSISTENT PROJECT RECOVERY
// ============================================================================

export type ProjectRecoveryState = {
  root: string | null;
  message: string;
};

// Ошибка восстановления последнего проекта.
// Сохраняется в Store, чтобы StartScreen мог показать её пользователю.
export const projectRecovery =
  writable<ProjectRecoveryState | null>(null);

/**
 * Безопасно получает browser localStorage.
 *
 * При SSR или недоступном WebView Storage возвращает null.
 */
function getProjectStorage(): Storage | null {
  try {
    return typeof localStorage === 'undefined'
      ? null
      : localStorage;
  } catch {
    return null;
  }
}

/**
 * Читает путь последнего активного проекта.
 */
function loadLastActiveProject(): string | null {
  const storage = getProjectStorage();

  return storage
    ? readLastActiveProject(storage)
    : null;
}

/**
 * Запоминает успешно активированный проект.
 */
function persistLastActiveProject(root: string): void {
  const storage = getProjectStorage();

  if (!storage) {
    return;
  }

  if (!writeLastActiveProject(storage, root)) {
    console.warn(
      'Не удалось сохранить путь последнего активного проекта'
    );
  }
}

/**
 * Удаляет указатель последнего проекта.
 *
 * Недавние проекты остаются в истории.
 */
export function forgetLastActiveProject(): void {
  const storage = getProjectStorage();

  if (storage) {
    removeLastActiveProject(storage);
  }

  projectRecovery.set(null);
}

function loadRecent(): RecentProject[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    if (raw) return JSON.parse(raw);
  } catch { /* */ }
  return [];
}

function pushRecent(info: ProjectInfo) {
  const item: RecentProject = {
    name: info.manifest.name,
    root: info.root,
    openedAt: Date.now()
  };
  let list = loadRecent().filter((r) => r.root !== item.root);
  list.unshift(item);
  list = list.slice(0, 12);
  localStorage.setItem(RECENT_KEY, JSON.stringify(list));
  recentProjects.set(list);
}

export function clearRecent() {
  localStorage.removeItem(RECENT_KEY);
  recentProjects.set([]);
}

export function sortRecent(by: 'date' | 'name') {
  recentProjects.update((list) => {
    const next = [...list];
    if (by === 'name') next.sort((a, b) => a.name.localeCompare(b.name));
    else next.sort((a, b) => b.openedAt - a.openedAt);
    return next;
  });
}


export function joinProjectPath(root: string, rel: string) {
  return joinPath(root, rel);
}

function joinPath(root: string, rel: string) {
  if (!rel) return root;
  if (rel.includes(':') || rel.startsWith('/')) return rel;
  return root.replace(/[/\\]+$/, '') + '/' + rel.replace(/^[/\\]+/, '');
}

function cancelAutosave() {
  if (autoTimer) {
    clearTimeout(autoTimer);
    autoTimer = null;
  }
}

/**
 * Полностью сбрасывает состояние предыдущего проекта.
 */
function clearProjectState(graphName = 'My Gamemode') {
  cancelAutosave();

  projectInfo.set(null);
  generatedArtifactsValidation.set(null);
  includeIndex.set(null);
  lastCompile.set(null);
  compileLog.set('');
  saveStatus.set('');
  projectTree.set([]);

  resetVisualProject(graphName);
  resetWorkspaceState();
}

function isActiveProject(info: ProjectInfo) {
  return get(projectInfo)?.root === info.root;
}

/**
 * Переключает Frontend на новый активный проект.
 *
 * При успешной активации сохраняет:
 * - последний активный путь;
 * - запись в истории проектов.
 */
async function activateProject(info: ProjectInfo) {
  autosaveSuspended = true;

  clearProjectState(info.manifest.name);

  projectInfo.set(info);

  try {
    // Запоминаем последнюю успешно открытую папку.
    persistLastActiveProject(info.root);

    // Убираем сообщение предыдущей неудачной попытки восстановления.
    projectRecovery.set(null);

    // Обновляем историю.
    pushRecent(info);

    await afterOpen(info);
  } finally {
    autosaveSuspended = false;
  }
}

/**
 * Подготавливает текущий проект к переключению или закрытию.
 *
 * Порядок:
 * 1. Дожидаемся текущего сохранения Visual Graph.
 * 2. При необходимости повторяем неудачную запись Graph.
 * 3. Сохраняем ожидающие изменения Visual Graph.
 * 4. Сохраняем все изменённые Pawn-документы.
 *
 * При ошибке операция перехода отменяется.
 */
async function flushProjectBeforeTransition(): Promise<void> {
  try {
    // Ждём уже выполняющуюся запись Visual Graph.
    if (visualAutosaveInFlight) {
      try {
        await visualAutosaveInFlight;
      } catch {
        // Ниже повторим сохранение и проверим результат.
      }
    }

    // Если debounce ещё не сработал, сохраняем Graph вручную.
    if (autoTimer) {
      cancelAutosave();
      await saveProjectFiles();
    }

    // Если предыдущая автоматическая запись завершилась ошибкой,
    // выполняем повторную попытку до переключения проекта.
    if (visualAutosaveError) {
      await saveProjectFiles();
    }

    // Сохранять проект дальше нельзя, если Graph всё ещё не сохранён.
    if (visualAutosaveError) {
      const detail = visualAutosaveError instanceof Error
        ? visualAutosaveError.message
        : String(visualAutosaveError);

      throw new Error(
        `Не удалось сохранить Visual Graph: ${detail}`
      );
    }

    // После Visual Graph сохраняем изменённые Pawn-документы.
    const { flushPawnEditorAutosaves } = await import('./pawnEditor');

    await flushPawnEditorAutosaves();
  } catch (error) {
    // После неудачного перехода проект остаётся активным.
    // Возвращаем автоматическое сохранение Graph.
    if (get(projectInfo)) {
      scheduleAutosave();
    }

    throw error;
  }
}

/**
 * Сохраняет все данные приложения перед окончательным завершением.
 *
 * В отличие от обычного переключения проекта:
 * Visual Graph принудительно сохраняется даже при выключенном
 * auto_save — закрытие приложения не должно терять изменения.
 *
 * Операция ставится в общую очередь Project Lifecycle.
 */
export function flushProjectForApplicationExit(): Promise<void> {
  return enqueueProjectTransition(async () => {
    // Дожидаемся уже выполняющейся записи Visual Graph.
    if (visualAutosaveInFlight) {
      try {
        await visualAutosaveInFlight;
      } catch {
        // Ниже выполняем принудительную повторную запись.
      }
    }

    // Отменяем ожидающий debounce: ниже будет полное сохранение.
    cancelAutosave();

    const info = get(projectInfo);

    if (info) {
      // Принудительно сохраняем актуальный Graph + Generated Pawn
      // + SourceMap + Manifest одной Backend-транзакцией.
      await saveProjectFiles();

      if (!isActiveProject(info)) {
        throw new Error(
          'Активный проект изменился во время подготовки к выходу'
        );
      }
    }

    // После Visual Graph сохраняем все изменённые Pawn-документы.
    const { flushPawnEditorAutosaves } = await import('./pawnEditor');

    await flushPawnEditorAutosaves();
  });
}

/**
 * Создаёт новый проект.
 *
 * Операция выполняется последовательно с остальными
 * действиями жизненного цикла проекта.
 */
export function createProject(
  parentDir: string,
  name: string
): Promise<ProjectInfo> {
  return enqueueProjectTransition(async () => {
    await flushProjectBeforeTransition();

    const info = await invoke<ProjectInfo>('create_new_project', {
      parentDir,
      name
    });

    await activateProject(info);

    return info;
  });
}

/**
 * Открывает существующий проект.
 *
 * Backend и Frontend не могут одновременно активировать
 * разные проекты из-за общей очереди переходов.
 */
export function openProject(root: string): Promise<ProjectInfo> {
  return enqueueProjectTransition(async () => {
    await flushProjectBeforeTransition();

    const info = await invoke<ProjectInfo>('open_existing_project', {
      root
    });

    await activateProject(info);

    return info;
  });
}

/**
 * Восстанавливает последний активный проект после перезапуска Samp Engine.
 *
 * Приоритет:
 * 1. Путь из persistent localStorage.
 * 2. Активный путь Backend — для совместимости с текущей сессией.
 *
 * Если проект недоступен, приложение не блокируется:
 * ошибка передаётся на StartScreen, а сохранённый путь остаётся
 * доступным для повторной попытки.
 */
export async function restoreActiveProject(): Promise<ProjectInfo | null> {
  let root = loadLastActiveProject();

  try {
    // Совместимость с Backend-сессией, если persistent path отсутствует.
    if (!root) {
      root = await invoke<string | null>('get_active_project');
    }

    if (!root) {
      projectRecovery.set(null);
      return null;
    }

    const info = await openProject(root);

    projectRecovery.set(null);

    return info;
  } catch (error) {
    const activeInfo = get(projectInfo);

    // Если Backend успел открыть проект, но одна из операций
    // после активации завершилась ошибкой, не считаем путь потерянным.
    if (root && activeInfo?.root === root) {
      projectRecovery.set(null);
      return activeInfo;
    }

    const message = error instanceof Error
      ? error.message
      : String(error);

    projectRecovery.set({
      root,
      message
    });

    console.warn(
      'Не удалось восстановить последний проект:',
      error
    );

    return null;
  }
}

/**
 * Безопасно закрывает активный проект.
 *
 * Закрытие проходит через ту же очередь, что создание и открытие.
 * Frontend очищается только после успешного ответа Backend.
 */
export function closeProject(): Promise<void> {
  return enqueueProjectTransition(async () => {
    // Повторное закрытие уже закрытого проекта не требуется.
    if (!get(projectInfo)) {
      return;
    }

    try {
      // Сначала гарантируем сохранность всех изменённых файлов.
      await flushProjectBeforeTransition();

      autosaveSuspended = true;
      cancelAutosave();

      await invoke<void>('close_active_project');

      // Backend подтвердил закрытие.
      clearProjectState();

      // Явное закрытие проекта отменяет автоматическое восстановление.
      // Список недавних проектов не очищаем.
      forgetLastActiveProject();
    } finally {
      autosaveSuspended = false;

      // При отказе Backend или ошибке сохранения
      // оставляем активный проект и возвращаем autosave.
      if (get(projectInfo)) {
        scheduleAutosave();
      }
    }
  });
}

async function afterOpen(info: ProjectInfo) {
  await refreshIncludes();

  if (!isActiveProject(info)) return;

  await refreshTree();

  if (!isActiveProject(info)) return;

  // Загружаем Visual Scripting.
  try {
    const json = await invoke<string>('read_project_file', {
      root: info.root,
      relativePath: info.manifest.visual_graph
    });

    if (!isActiveProject(info)) return;

    loadProject(JSON.parse(json));
  } catch (e) {
    if (isActiveProject(info)) {
      console.warn('graph load', e);
    }
  }

  if (!isActiveProject(info)) return;

  // Автоматическое обнаружение Pawn Compiler.
  try {
    const found = await invoke<string[]>('detect_pawncc', {
      root: info.root
    });

    if (!isActiveProject(info)) return;

    if (found.length && !info.manifest.settings.pawncc_path) {
      info.manifest.settings.pawncc_path = found[0];
      projectInfo.set({ ...info });
      await saveManifest();
    }
  } catch {
    /* */
  }

  // --------------------------------------------------------------------------
  // GENERATED ARTIFACT VALIDATION
  // --------------------------------------------------------------------------

  try {
    const validation = await invoke<GeneratedArtifactsValidation>(
      'validate_visual_artifact_bundle',
      {
        root: info.root
      }
    );

    if (!isActiveProject(info)) {
      return;
    }

    generatedArtifactsValidation.set(validation);

    info.manifest.generated_artifacts = validation.state;

    projectInfo.set({
      ...info
    });
  } catch (error) {
    if (isActiveProject(info)) {
      generatedArtifactsValidation.set(null);

      console.warn(
        'Generated Artifact Bundle validation failed:',
        error
      );
    }
  }
}

export async function saveManifest() {
  const info = get(projectInfo);
  if (!info) return;
  await invoke('save_project_manifest', { root: info.root, manifest: info.manifest });
}

export async function refreshIncludes() {
  const info = get(projectInfo);
  const expectedRoot = info?.root ?? null;
  const dirs: string[] = [];

  if (info) {
    dirs.push(joinPath(info.root, 'pawno/include'));
    dirs.push(joinPath(info.root, 'includes'));

    for (const p of info.manifest.settings.include_paths) {
      dirs.push(joinPath(info.root, p));
    }
  }

  const idx = await invoke<IncIndex>('index_includes', { dirs });

  if ((get(projectInfo)?.root ?? null) === expectedRoot) {
    includeIndex.set(idx);
  }

  return idx;
}

export async function refreshTree() {
  const info = get(projectInfo);

  if (!info) {
    projectTree.set([]);
    return [];
  }

  const tree = await invoke<TreeNode[]>('project_tree', {
    root: info.root,
    maxDepth: 6
  });

  if (isActiveProject(info)) {
    projectTree.set(tree);
  }

  return tree;
}

export async function saveProjectFiles() {
  const info = get(projectInfo);

  if (!info) {
    throw new Error('Проект не открыт');
  }

  // --------------------------------------------------------------------------
  // VISUAL GRAPH SNAPSHOT
  // --------------------------------------------------------------------------

  const graphJson = toJSON();

  const generatedScript =
    info.manifest.generated_script;

  const generatedSourceMap =
    info.manifest.generated_source_map;

  if (!generatedScript?.trim()) {
    throw new Error(
      'В Project Manifest отсутствует generated_script'
    );
  }

  if (!generatedSourceMap?.trim()) {
    throw new Error(
      'В Project Manifest отсутствует generated_source_map'
    );
  }

  const graphSnapshot = JSON.parse(
    graphJson
  ) as VisualProject;

  // --------------------------------------------------------------------------
  // RUST CODE GENERATION
  // --------------------------------------------------------------------------

  const generatedSource = await generatePawnWithSourceMap(
    graphSnapshot
  );

  if (!isActiveProject(info)) {
    throw new Error(
      'Активный проект изменился во время Rust Codegen'
    );
  }

  if (toJSON() !== graphJson) {
    throw new Error(
      'Visual Graph изменился во время генерации. Повтори сохранение.'
    );
  }

  // --------------------------------------------------------------------------
  // SINGLE BUNDLE SAVE
  // --------------------------------------------------------------------------
  //
  // Вместо трёх отдельных write_project_file:
  //
  // 1. Graph.
  // 2. Generated Pawn.
  // 3. SourceMap.
  // 4. Fingerprints в Project Manifest.
  //
  // Всё сохраняется через единый Backend API.
  //

  const validation = await invoke<GeneratedArtifactsValidation>(
    'save_visual_artifact_bundle',
    {
      root: info.root,

      graphContent: graphJson,

      generatedSource
    }
  );

  if (validation.status !== 'current') {
    throw new Error(
      'Generated Artifact Bundle не прошёл проверку: ' +
      validation.mismatches.join(', ')
    );
  }

  // --------------------------------------------------------------------------
  // PROJECT / GRAPH CONSISTENCY
  // --------------------------------------------------------------------------

  if (!isActiveProject(info)) {
    throw new Error(
      'Активный проект изменился во время сохранения Bundle'
    );
  }

  if (toJSON() !== graphJson) {
    throw new Error(
      'Visual Graph изменился во время сохранения Bundle. Повтори сохранение.'
    );
  }

  // --------------------------------------------------------------------------
  // UPDATE FRONTEND STATE
  // --------------------------------------------------------------------------

  generatedArtifactsValidation.set(validation);

  info.manifest.generated_artifacts = validation.state;

  projectInfo.set({
    ...info
  });

  // --------------------------------------------------------------------------
  // SAVE STATUS
  // --------------------------------------------------------------------------
  // Последнее сохранение завершилось успешно.
  visualAutosaveError = null;

  saveStatus.set(
    `Сохранено ${new Date().toLocaleTimeString()}`
  );

  await refreshTree();
}

export async function compileMain() {
  const info = get(projectInfo);
  if (!info) throw new Error('Проект не открыт');
  // save first
  await saveProjectFiles();

  if (!isActiveProject(info)) {
    throw new Error('Активный проект изменился во время компиляции');
  }

  const s = info.manifest.settings;
  let pawncc = s.pawncc_path || 'pawno/pawncc.exe';

  const result = await invoke<CompileResult>('compile_script', {
    root: info.root,
    sourceRel: info.manifest.main_script,
    pawnccPath: pawncc,
    includePaths: s.include_paths.length ? s.include_paths : ['pawno/include'],
    extraArgs: s.compile_args
  });
  lastCompile.set(result);

  // Старый compileMain не использует Rust SourceMap.
  visualNodeDiagnostics.set([]);

  if (!isActiveProject(info)) {
    throw new Error('Активный проект изменился во время компиляции');
  }

  const log = [
    `$ ${result.command}`,
    result.stdout,
    result.stderr,
    result.success ? `OK → ${result.output_amx}` : `FAILED (code ${result.exit_code})`
  ]
    .filter(Boolean)
    .join('\n');
  compileLog.update((prev) => (prev ? prev + '\n\n' : '') + log);
  return result;
}

// ============================================================================
// RUST VISUAL SOURCE GENERATION
// ============================================================================

/**
 * Генерирует и компилирует Visual Graph через Rust Backend.
 *
 * Pipeline:
 * 1. Снимает snapshot VisualProject.
 * 2. Генерирует Pawn + SourceMap через Rust Codegen.
 * 3. Сохраняет Graph + Pawn + SourceMap + Manifest
 *    одной транзакцией через save_visual_artifact_bundle.
 * 4. Backend повторно проверяет Generated Source.
 * 5. Проверяет fingerprints и revision перед pawncc.
 * 6. Запускает compile_script_with_source_map.
 * 7. Сохраняет Compiler Diagnostics.
 * 8. Передаёт привязки проблемных узлов в NodeGraph.
 *
 * TypeScript Codegen и пользовательский main_script
 * не участвуют в этом pipeline.
 */
export async function compileVisualMain(): Promise<CompileResult> {
  const info = get(projectInfo);

  if (!info) {
    throw new Error('Проект не открыт');
  }

  // --------------------------------------------------------------------------
  // RESET PREVIOUS RESULT
  // --------------------------------------------------------------------------

  visualNodeDiagnostics.set([]);
  lastCompile.set(null);

  // --------------------------------------------------------------------------
  // VISUAL PROJECT SNAPSHOT
  // --------------------------------------------------------------------------

  const graphJson = toJSON();

  // --------------------------------------------------------------------------
  // RUST SOURCE GENERATION
  // --------------------------------------------------------------------------

  const graphSnapshot = JSON.parse(
    graphJson
  ) as VisualProject;

  const generatedSource = await generatePawnWithSourceMap(
    graphSnapshot
  );

  if (!isActiveProject(info)) {
    throw new Error(
      'Активный проект изменился во время Rust Source Generation'
    );
  }

  if (toJSON() !== graphJson) {
    throw new Error(
      'Visual Graph изменился во время генерации. Повтори компиляцию.'
    );
  }

  // --------------------------------------------------------------------------
  // OUTPUT PATH
  // --------------------------------------------------------------------------

  const generatedSourceRel =
    info.manifest.generated_script;

  const generatedSourceMapRel =
    info.manifest.generated_source_map;

  if (!generatedSourceRel?.trim()) {
    throw new Error(
      'Project Manifest не содержит generated_script'
    );
  }

  if (!generatedSourceMapRel?.trim()) {
    throw new Error(
      'Project Manifest не содержит generated_source_map'
    );
  }

  // --------------------------------------------------------------------------
  // SINGLE TRANSACTIONAL BUNDLE SAVE
  // --------------------------------------------------------------------------
  //
  // Не вызываем write_project_file отдельно.
  // Все пять файлов сохраняются одной Backend-транзакцией.
  //

  const validation = await invoke<GeneratedArtifactsValidation>(
    'save_visual_artifact_bundle',
    {
      root: info.root,
      graphContent: graphJson,
      generatedSource
    }
  );

  if (validation.status !== 'current') {
    throw new Error(
      'Generated Artifact Bundle не прошёл проверку: ' +
      validation.mismatches.join(', ')
    );
  }

  if (!isActiveProject(info) || toJSON() !== graphJson) {
    throw new Error(
      'Visual Graph изменился во время сохранения Bundle'
    );
  }

  generatedArtifactsValidation.set(validation);

  info.manifest.generated_artifacts = validation.state;

  projectInfo.set({
    ...info
  });

  // --------------------------------------------------------------------------
  // COMPILER SETTINGS
  // --------------------------------------------------------------------------

  const settings = info.manifest.settings;

  const pawncc = settings.pawncc_path || 'pawno/pawncc.exe';

  // --------------------------------------------------------------------------
  // COMPILE WITH SOURCE MAP
  // --------------------------------------------------------------------------

  const result = await invoke<CompileResult>(
    'compile_script_with_source_map',
    {
      root: info.root,
      sourceRel: generatedSourceRel,
      pawnccPath: pawncc,

      includePaths: settings.include_paths.length
        ? settings.include_paths
        : ['pawno/include'],

      extraArgs: settings.compile_args,

      generatedSource
    }
  );

  // --------------------------------------------------------------------------
  // PROJECT / GRAPH CONSISTENCY
  // --------------------------------------------------------------------------

  if (!isActiveProject(info)) {
    throw new Error(
      'Активный проект изменился во время pawncc'
    );
  }

  if (toJSON() !== graphJson) {
    // Компилятор завершился, но диагностики относятся
    // к предыдущей версии Visual Graph.
    visualNodeDiagnostics.set([]);

    throw new Error(
      'Visual Graph изменился во время компиляции. ' +
      'Результаты диагностики не применены к новому графу.'
    );
  }

  // --------------------------------------------------------------------------
  // STORE COMPILE RESULT
  // --------------------------------------------------------------------------

  lastCompile.set(result);

  visualNodeDiagnostics.set(
    result.diagnostics.filter(
      (diagnostic) =>
        Boolean(diagnostic.graph_id && diagnostic.node_id)
    )
  );

  // --------------------------------------------------------------------------
  // COMPILE LOG
  // --------------------------------------------------------------------------

  const log = [
    `$ ${result.command}`,
    result.stdout,
    result.stderr,

    result.success
      ? `OK → ${result.output_amx}`
      : `FAILED (code ${result.exit_code})`
  ]
    .filter(Boolean)
    .join('\n');

  compileLog.update((previous) =>
    previous
      ? `${previous}\n\n${log}`
      : log
  );

  // Файл Rust-generated Source теперь существует в дереве проекта.
  await refreshTree().catch(console.warn);

  return result;
}

export async function detectPawncc() {
  const info = get(projectInfo);
  return invoke<string[]>('detect_pawncc', { root: info?.root ?? null });
}

/**
 * Debounced autosave when visual graph changes.
 *
 * Новое изменение сбрасывает предыдущий таймер.
 * Во время записи сохраняем Promise операции, чтобы
 * перед переключением проекта можно было её дождаться.
 */
export function scheduleAutosave() {
  const info = get(projectInfo);

  if (autosaveSuspended || !info?.manifest.settings.auto_save) {
    cancelAutosave();
    return;
  }

  cancelAutosave();

  const expectedRoot = info.root;

  autoTimer = setTimeout(() => {
    autoTimer = null;

    // Таймер старого проекта не должен сохранять новый проект.
    if (
      autosaveSuspended ||
      get(projectInfo)?.root !== expectedRoot
    ) {
      return;
    }

    const operation = saveProjectFiles();

    visualAutosaveInFlight = operation;

    // Ошибка не теряется: при следующем переключении проекта
    // она будет проверена и не позволит сбросить несохранённый Graph.
    void operation
      .then(
        () => {
          visualAutosaveError = null;
        },
        (error) => {
          visualAutosaveError = error;

          console.warn(
            'Не удалось автоматически сохранить Visual Graph:',
            error
          );
        }
      )
      .finally(() => {
        if (visualAutosaveInFlight === operation) {
          visualAutosaveInFlight = null;
        }
      });
  }, 1200);
}

// subscribe visual project for autosave
visualProject.subscribe(() => {
  scheduleAutosave();
});
