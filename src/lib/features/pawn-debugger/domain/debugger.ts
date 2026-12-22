/** Типы общего Pawn Debugger API. Все поля соответствуют Rust serde camelCase. */

export type PawnDebugRuntime = 'local_amx' | 'samp_server';
export type PawnDebugSessionStatus = 'created' | 'starting' | 'running' | 'paused' | 'stopping' | 'stopped' | 'failed';

export type PawnDebugSourceLocation = {
  file: string;
  line: number;
  column: number;
};

export type PawnDebugBreakpoint = {
  id: string;
  location: PawnDebugSourceLocation;
  enabled: boolean;
  condition: string | null;
  hitCondition: number | null;
  hitCount: number;
  logMessage: string | null;
};

export type PawnDebugVariable = {
  name: string;
  value: string;
  typeName: string;
  evaluateName: string | null;
  variablesReference: number;
};

export type PawnDebugStackFrame = {
  id: number;
  name: string;
  location: PawnDebugSourceLocation | null;
  module: string | null;
};

export type PawnDebugWatch = {
  id: string;
  expression: string;
  value: string | null;
  typeName: string | null;
  error: string | null;
};

export type PawnDebugEventKind =
  | 'session_created'
  | 'session_started'
  | 'session_paused'
  | 'session_resumed'
  | 'breakpoint_changed'
  | 'breakpoint_hit'
  | 'step_completed'
  | 'runtime_output'
  | 'runtime_error'
  | 'session_stopped';

export type PawnDebugEvent = {
  sequence: number;
  kind: PawnDebugEventKind;
  message: string | null;
  location: PawnDebugSourceLocation | null;
};

export type PawnDebugSession = {
  id: string;
  runtime: PawnDebugRuntime;
  status: PawnDebugSessionStatus;
  breakpoints: PawnDebugBreakpoint[];
  stack: PawnDebugStackFrame[];
  variables: PawnDebugVariable[];
  watches: PawnDebugWatch[];
  events: PawnDebugEvent[];
  adapterAttached: boolean;
  lastError: string | null;
};

export type PawnDebugRuntimeCapabilities = {
  canLaunch: boolean;
  canAttach: boolean;
  canPause: boolean;
  canStep: boolean;
  supportsBreakpoints: boolean;
  supportsConditionalBreakpoints: boolean;
  supportsWatchEvaluation: boolean;
  description: string;
};
