import { invoke } from '@tauri-apps/api/core';

import type { PawnGeneratedSource } from '$lib/features/workspace/domain/contracts';
import type { BackgroundJobSnapshot, PawnCompileJobRequest } from '../domain/contracts';

/**
 * Единственная IPC-точка для общего Rust Job System.
 *
 * Клиент только отправляет команды и получает снимки состояния.
 * Выполнение задач, отмена pawncc и владение результатами остаются в Rust.
 */
export const backgroundJobClient = {
  list(): Promise<BackgroundJobSnapshot[]> {
    return invoke<BackgroundJobSnapshot[]>('list_background_jobs');
  },

  get(id: string): Promise<BackgroundJobSnapshot> {
    return invoke<BackgroundJobSnapshot>('get_background_job', { id });
  },

  acknowledgeResult(id: string): Promise<BackgroundJobSnapshot> {
    return invoke<BackgroundJobSnapshot>('acknowledge_background_job_result', { id });
  },

  cancel(id: string): Promise<boolean> {
    return invoke<boolean>('cancel_background_job', { id });
  },

  clearFinished(): Promise<number> {
    return invoke<number>('clear_finished_background_jobs');
  },

  startAssetCatalogScan(gtaRoot: string, projectRoot: string | null): Promise<string> {
    return invoke<string>('start_asset_catalog_scan', { gtaRoot, projectRoot });
  },

  startPawnWorkspaceIndex(): Promise<string> {
    return invoke<string>('start_pawn_workspace_index');
  },

  startCompileScript(request: PawnCompileJobRequest): Promise<string> {
    return invoke<string>('start_compile_script', {
      root: request.root,
      sourceRel: request.sourceRel,
      pawnccPath: request.pawnccPath,
      includePaths: request.includePaths,
      extraArgs: request.extraArgs
    });
  },

  startCompileScriptWithSourceMap(
    request: PawnCompileJobRequest & { generatedSource: PawnGeneratedSource }
  ): Promise<string> {
    return invoke<string>('start_compile_script_with_source_map', {
      root: request.root,
      sourceRel: request.sourceRel,
      pawnccPath: request.pawnccPath,
      includePaths: request.includePaths,
      extraArgs: request.extraArgs,
      generatedSource: request.generatedSource
    });
  }
};
