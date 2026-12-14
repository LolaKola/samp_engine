import { writable } from 'svelte/store';

/** Идентификаторы вкладок приложения. */
export type ModuleId =
  | 'assets'
  | 'editor'
  | 'compiler'
  | 'includes'
  | 'map'
  | 'project'
  | 'server'
  | 'settings'
  | 'cfg'
  | 'dialogs'
  | 'ui_builder'
  | 'accessories';

export type EditorMode = 'code' | 'visual' | 'pawn';

/** Навигация Workspace отделена от настроек его геометрической раскладки. */
export const activeModule = writable<ModuleId>('editor');
export const editorMode = writable<EditorMode>('code');

/** Сбрасывает только навигацию при закрытии / смене Project Session. */
export function resetWorkspaceNavigation(): void {
  activeModule.set('editor');
  editorMode.set('code');
}
