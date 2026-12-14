import { invoke } from '@tauri-apps/api/core';

import type {
  CompileResult,
  GeneratedArtifactsValidation,
  IncIndex,
  PawnGeneratedSource,
  ProjectInfo,
  ProjectManifest,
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
  createProject(parentDir: string, name: string): Promise<ProjectInfo> {
    return invoke<ProjectInfo>('create_new_project', { parentDir, name });
  },

  openProject(root: string): Promise<ProjectInfo> {
    return invoke<ProjectInfo>('open_existing_project', { root });
  },

  getActiveProjectRoot(): Promise<string | null> {
    return invoke<string | null>('get_active_project');
  },

  closeProject(): Promise<void> {
    return invoke<void>('close_active_project');
  },

  readProjectFile(root: string, relativePath: string): Promise<string> {
    return invoke<string>('read_project_file', { root, relativePath });
  },

  saveManifest(root: string, manifest: ProjectManifest): Promise<void> {
    return invoke<void>('save_project_manifest', { root, manifest });
  },

  validateGeneratedArtifacts(root: string): Promise<GeneratedArtifactsValidation> {
    return invoke<GeneratedArtifactsValidation>(
      'validate_visual_artifact_bundle',
      { root }
    );
  },

  saveGeneratedArtifactBundle(
    root: string,
    graphContent: string,
    generatedSource: PawnGeneratedSource
  ): Promise<GeneratedArtifactsValidation> {
    return invoke<GeneratedArtifactsValidation>(
      'save_visual_artifact_bundle',
      { root, graphContent, generatedSource }
    );
  },

  indexIncludes(dirs: string[]): Promise<IncIndex> {
    return invoke<IncIndex>('index_includes', { dirs });
  },

  getProjectTree(root: string, maxDepth = 6): Promise<TreeNode[]> {
    return invoke<TreeNode[]>('project_tree', { root, maxDepth });
  },

  detectPawnCompiler(root: string | null): Promise<string[]> {
    return invoke<string[]>('detect_pawncc', { root });
  },

  compileScript(request: CompileScriptRequest): Promise<CompileResult> {
    return invoke<CompileResult>('compile_script', {
      root: request.root,
      sourceRel: request.sourceRel,
      pawnccPath: request.pawnccPath,
      includePaths: request.includePaths,
      extraArgs: request.extraArgs
    });
  },

  compileScriptWithSourceMap(
    request: CompileScriptWithSourceMapRequest
  ): Promise<CompileResult> {
    return invoke<CompileResult>('compile_script_with_source_map', {
      root: request.root,
      sourceRel: request.sourceRel,
      pawnccPath: request.pawnccPath,
      includePaths: request.includePaths,
      extraArgs: request.extraArgs,
      generatedSource: request.generatedSource
    });
  },

  openNativePath(path: string): Promise<void> {
    return invoke<void>('open_path_native', { path });
  }
};
