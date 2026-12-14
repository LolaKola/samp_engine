/** Публичный API Workspace Feature. */
export * from './domain/contracts';
export { projectClient } from './application/project-client';
export type {
  CompileScriptRequest,
  CompileScriptWithSourceMapRequest
} from './application/project-client';
export * from './state/project-session';
export * from './state/project-tree';
export * from './state/recent-projects';
export * from './state/navigation';
