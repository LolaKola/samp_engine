import { writable, get } from 'svelte/store';
import { invoke } from '@tauri-apps/api/core';
import {
  project as visualProject,
  loadProject,
  resetVisualProject,
  toJSON,
  generatePawnCode
} from '$lib/visual/store';
import { resetWorkspaceState } from '$lib/stores/app';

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
  main_script: string;
  visual_graph: string;
  settings: ProjectSettings;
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

export type TreeNode = {
  name: string;
  path: string;
  is_dir: boolean;
  children: TreeNode[];
};

export const projectInfo = writable<ProjectInfo | null>(null);
export const includeIndex = writable<IncIndex | null>(null);
export const lastCompile = writable<CompileResult | null>(null);
export const compileLog = writable<string>('');
export const saveStatus = writable<string>('');
export const projectTree = writable<TreeNode[]>([]);

let autoTimer: ReturnType<typeof setTimeout> | null = null;
let autosaveSuspended = false;
let closePromise: Promise<void> | null = null;

export type RecentProject = { name: string; root: string; openedAt: number };
const RECENT_KEY = 'samp_engine_recent_projects';

export const recentProjects = writable<RecentProject[]>(loadRecent());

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
 */
async function activateProject(info: ProjectInfo) {
  autosaveSuspended = true;

  clearProjectState(info.manifest.name);
  projectInfo.set(info);

  try {
    pushRecent(info);
    await afterOpen(info);
  } finally {
    autosaveSuspended = false;
  }
}

export async function createProject(parentDir: string, name: string) {
  const info = await invoke<ProjectInfo>('create_new_project', {
    parentDir,
    name
  });

  await activateProject(info);
  return info;
}

export async function openProject(root: string) {
  const info = await invoke<ProjectInfo>('open_existing_project', {
    root
  });

  await activateProject(info);
  return info;
}

/**
 * Восстанавливает активный проект из состояния Backend.
 */
export async function restoreActiveProject() {
  const root = await invoke<string | null>('get_active_project');

  if (!root) {
    return null;
  }

  return openProject(root);
}

/**
 * Безопасно закрывает активный проект.
 *
 * Frontend очищается только после успешного ответа Backend.
 */
export function closeProject(): Promise<void> {
  if (closePromise) {
    return closePromise;
  }

  const pending = (async () => {
    autosaveSuspended = true;
    cancelAutosave();

    try {
      await invoke<void>('close_active_project');

      // Backend подтвердил закрытие.
      clearProjectState();
    } finally {
      autosaveSuspended = false;
      closePromise = null;

      // При ошибке Backend сохраняем прежний проект
      // и восстанавливаем запланированный autosave.
      if (get(projectInfo)) {
        scheduleAutosave();
      }
    }
  })();

  closePromise = pending;
  return pending;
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
  if (!info) throw new Error('Проект не открыт');

  const graphJson = toJSON();
  const code = generatePawnCode();

  await invoke('write_project_file', {
    root: info.root,
    relativePath: info.manifest.visual_graph,
    content: graphJson
  });

  await invoke('write_project_file', {
    root: info.root,
    relativePath: info.manifest.main_script,
    content: code
  });

  await invoke('log_message', {
    root: info.root,
    file: 'engine.log',
    message: `Saved graph + code (${info.manifest.main_script})`
  });

  if (!isActiveProject(info)) return;

  saveStatus.set(`Сохранено ${new Date().toLocaleTimeString()}`);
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

export async function detectPawncc() {
  const info = get(projectInfo);
  return invoke<string[]>('detect_pawncc', { root: info?.root ?? null });
}

/** Debounced autosave when visual graph changes */
export function scheduleAutosave() {
  const info = get(projectInfo);

  if (autosaveSuspended || !info?.manifest.settings.auto_save) {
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

    saveProjectFiles().catch(console.warn);
  }, 1200);
}

// subscribe visual project for autosave
visualProject.subscribe(() => {
  scheduleAutosave();
});
