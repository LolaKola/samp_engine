import { invoke } from '@tauri-apps/api/core';

import { backgroundJobClient } from '$lib/features/background-jobs/application/job-client';
import { backgroundJobs } from '$lib/features/background-jobs/state/jobs.svelte';

import type {
  PawnCompletionItem,
  PawnDefinition,
  PawnDocumentAnalysis,
  PawnDocumentSnapshot,
  PawnHover,
  PawnProjectIndexReport,
  PawnReference,
  PawnWorkspaceSymbol,
  SourcePosition
} from '../domain/contracts';

/**
 * Типизированная application boundary к Rust Pawn Language Engine.
 * Вся диагностика, Lexer, Completion, Definition и References выполняются Rust.
 */
export function analyzePawnDocument(document:PawnDocumentSnapshot):Promise<PawnDocumentAnalysis>{
 return invoke<PawnDocumentAnalysis>('pawn_document_analysis',{
  path:document.path,source:document.source,version:document.version
 });
}

export function completePawnDocument(
 document:PawnDocumentSnapshot,
 position:SourcePosition,
 prefix:string|null
):Promise<PawnCompletionItem[]>{
 return invoke<PawnCompletionItem[]>('pawn_document_completion',{
  path:document.path,source:document.source,version:document.version,
  line:position.line,character:position.character,prefix
 });
}

export function hoverPawnDocument(
 document:PawnDocumentSnapshot,
 position:SourcePosition
):Promise<PawnHover|null>{
 return invoke<PawnHover|null>('pawn_document_hover',{
  path:document.path,source:document.source,version:document.version,
  line:position.line,character:position.character
 });
}

export function findPawnDefinition(
 document:PawnDocumentSnapshot,
 position:SourcePosition
):Promise<PawnDefinition|null>{
 return invoke<PawnDefinition|null>('pawn_document_definition',{
  path:document.path,source:document.source,version:document.version,
  line:position.line,character:position.character
 });
}

export function findPawnReferences(
 document:PawnDocumentSnapshot,
 position:SourcePosition,
 includeDeclaration=true
):Promise<PawnReference[]>{
 return invoke<PawnReference[]>('pawn_document_references',{
  path:document.path,source:document.source,version:document.version,
  line:position.line,character:position.character,includeDeclaration
 });
}

export function searchPawnWorkspaceSymbols(query:string,limit=100):Promise<PawnWorkspaceSymbol[]>{
 return invoke<PawnWorkspaceSymbol[]>('pawn_workspace_search_symbols',{query,limit});
}

export async function indexPawnWorkspace():Promise<PawnProjectIndexReport>{
 const jobId = await backgroundJobClient.startPawnWorkspaceIndex();
 const job = await backgroundJobs.waitFor<PawnProjectIndexReport>(jobId);

 if (!job.result) {
  throw new Error('Pawn Workspace завершил индексацию без отчёта');
 }

 return job.result;
}

export function closePawnDocumentSession(path:string):Promise<void>{
 return invoke<void>('pawn_document_close',{path});
}
