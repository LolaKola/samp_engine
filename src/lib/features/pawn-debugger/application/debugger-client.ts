import { invoke } from '@tauri-apps/api/core';

import type {
  PawnDebugBreakpoint,
  PawnDebugRuntime,
  PawnDebugRuntimeCapabilities,
  PawnDebugSession,
  PawnDebugWatch
} from '../domain/debugger';

/** Создаёт новую Debug Session. */
export function createPawnDebugSession(
  sessionId: string,
  runtime: PawnDebugRuntime
): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_create_session', {
    sessionId,
    runtime
  });
}

/** Получает актуальное состояние Debug Session. */
export function getPawnDebugSession(sessionId: string): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_get_session', { sessionId });
}

/** Получает список Debug Sessions. */
export function listPawnDebugSessions(): Promise<PawnDebugSession[]> {
  return invoke<PawnDebugSession[]>('pawn_debug_list_sessions');
}

/** Удаляет только остановленную или завершившуюся ошибкой сессию. */
export function removePawnDebugSession(sessionId: string): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_remove_session', { sessionId });
}

/** Возвращает возможности runtime без предположений о поддержке отладки. */
export function getPawnDebugRuntimeCapabilities(
  runtime: PawnDebugRuntime
): Promise<PawnDebugRuntimeCapabilities> {
  return invoke<PawnDebugRuntimeCapabilities>('pawn_debug_runtime_capabilities', { runtime });
}

/** Добавляет или обновляет breakpoint. */
export function upsertPawnDebugBreakpoint(
  sessionId: string,
  breakpoint: PawnDebugBreakpoint
): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_upsert_breakpoint', {
    sessionId,
    breakpoint
  });
}

/** Удаляет breakpoint. */
export function removePawnDebugBreakpoint(
  sessionId: string,
  breakpointId: string
): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_remove_breakpoint', {
    sessionId,
    breakpointId
  });
}

/** Добавляет или обновляет watch expression. */
export function upsertPawnDebugWatch(
  sessionId: string,
  watch: PawnDebugWatch
): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_upsert_watch', {
    sessionId,
    watch
  });
}

/** Удаляет watch expression. */
export function removePawnDebugWatch(
  sessionId: string,
  watchId: string
): Promise<PawnDebugSession> {
  return invoke<PawnDebugSession>('pawn_debug_remove_watch', {
    sessionId,
    watchId
  });
}
