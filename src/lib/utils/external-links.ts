import { invoke } from '@tauri-apps/api/core';

// Единые внешние ссылки, используемые в Sidebar и Start Screen.
export const SAMP_ENGINE_GITHUB_URL = 'https://github.com/LolaKola/samp_engine';
export const SAMP_ENGINE_HELP_URL = 'https://github.com/LolaKola/samp_engine#-вклад-в-проект';

export type SampEngineExternalLink =
  | typeof SAMP_ENGINE_GITHUB_URL
  | typeof SAMP_ENGINE_HELP_URL;

/** Открывает только заранее объявленные ссылки проекта в браузере ОС. */
export async function openSampEngineExternalLink(
  url: SampEngineExternalLink
): Promise<void> {
  await invoke('open_path_native', { path: url });
}
