import { invoke } from '@tauri-apps/api/core';

import { backgroundJobClient } from '$lib/features/background-jobs/application/job-client';
import { backgroundJobs } from '$lib/features/background-jobs/state/jobs.svelte';

import type {
  CompileResult,
  GeneratedArtifactsValidation,
  IncIndex,
  PawnGeneratedSource,
  ProjectInfo,
  ProjectManifest,
  ProjectSessionSnapshot,
  ProjectSessionOpenResult,
  TreeNode
} from '../domain/contracts';

/** Параметры обычной компиляции пользовательского Pawn Source. */
export type CompileScriptRequest = {
  root: string;
  sourceRel: string;
  pawnccPath: string;
  includePaths: string[];
  extraArgs: string[];
};

/** Параметры компиляции результата Rust Visual Compiler. */
export type CompileScriptWithSourceMapRequest = CompileScriptRequest & {
  generatedSource: PawnGeneratedSource;
};

/**
 * Единственная точка Tauri IPC для Project / Workspace.
 *
 * Здесь находятся только транспортные вызовы. Правила жизненного цикла,
 * проверка активной сессии и сохранение состояния принадлежат application state.
 */
export const projectClient = {
  createProject(parentDir: string, name: string): Promise<ProjectSessionOpenResult> {
    return invoke<ProjectSessionOpenResult>('create_new_project_with_session', { parentDir, name });
  },

  openProject(root: string): Promise<ProjectSessionOpenResult> {
    return invoke<ProjectSessionOpenResult>('open_existing_project_with_session', { root });
  },

  getActiveProjectRoot(): Promise<string | null> {
    return invoke<string | null>('get_active_project');
  },

  getProjectSession(): Promise<ProjectSessionSnapshot> {
    return invoke<ProjectSessionSnapshot>('get_project_session');
  },

  closeProject(): Promise<ProjectSessionSnapshot> {
    return invoke<ProjectSessionSnapshot>('close_active_project');
  },

  readProjectFile(
    root: string,
    relativePath: string,
    sessionId?: string
  ): Promise<string> {
    return invoke<string>('read_project_file', { root, relativePath, sessionId });
  },

  saveManifest(
    root: string,
    manifest: ProjectManifest,
    sessionId?: string
  ): Promise<void> {
    return invoke<void>('save_project_manifest', { root, manifest, sessionId });
  },

  validateGeneratedArtifacts(
    root: string,
    sessionId?: string
  ): Promise<GeneratedArtifactsValidation> {
    return invoke<GeneratedArtifactsValidation>(
      'validate_visual_artifact_bundle',
      { root, sessionId }
    );
  },

  saveGeneratedArtifactBundle(
    root: string,
    graphContent: string,
    generatedSource: PawnGeneratedSource,
    sessionId?: string
  ): Promise<GeneratedArtifactsValidation> {
    return invoke<GeneratedArtifactsValidation>(
      'save_visual_artifact_bundle',
      { root, graphContent, generatedSource, sessionId }
    );
  },

  indexIncludes(dirs: string[], sessionId?: string): Promise<IncIndex> {
    return invoke<IncIndex>('index_includes', { dirs, sessionId });
  },

  getProjectTree(
    root: string,
    maxDepth = 6,
    sessionId?: string
  ): Promise<TreeNode[]> {
    return invoke<TreeNode[]>('project_tree', { root, maxDepth, sessionId });
  },

  detectPawnCompiler(root: string | null): Promise<string[]> {
    return invoke<string[]>('detect_pawncc', { root });
  },

  async compileScript(request: CompileScriptRequest): Promise<CompileResult> {
    const jobId = await backgroundJobClient.startCompileScript(request);
    const job = await backgroundJobs.waitFor<CompileResult>(jobId);

    if (!job.result) {
      throw new Error('Pawn Compiler завершился без результата');
    }

    return job.result;
  },

  async compileScriptWithSourceMap(
    request: CompileScriptWithSourceMapRequest
  ): Promise<CompileResult> {
    const jobId = await backgroundJobClient.startCompileScriptWithSourceMap(request);
    const job = await backgroundJobs.waitFor<CompileResult>(jobId);

    if (!job.result) {
      throw new Error('Pawn Compiler завершился без результата');
    }

    return job.result;
  },

  openNativePath(path: string): Promise<void> {
    return invoke<void>('open_path_native', { path });
  }
};
