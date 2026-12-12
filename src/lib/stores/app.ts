import { writable } from 'svelte/store';

export type ModuleId =
  | 'assets'
  | 'editor'
  | 'compiler'
  | 'map'
  | 'project'
  | 'server'
  | 'settings'
  | 'cfg'
  | 'dialogs'
  | 'ui_builder'
  | 'accessories';

export type EditorMode = 'code' | 'visual' | 'pawn';

export const activeModule = writable<ModuleId>('editor');
export const editorMode = writable<EditorMode>('code');

export function resetWorkspaceState() {
  activeModule.set('editor');
  editorMode.set('code');
}

export type AppSettings = {
  gta_sa_path: string;
  language: string;
};

const SETTINGS_KEY = 'samp_engine_app_settings';

function loadSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);
    if (raw) return { gta_sa_path: '', language: 'ru', ...JSON.parse(raw) };
  } catch { /* */ }
  return { gta_sa_path: '', language: 'ru' };
}

export const appSettings = writable<AppSettings>(loadSettings());

appSettings.subscribe((v) => {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(v));
  } catch { /* */ }
});
