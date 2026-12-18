import type {
  PinType,
  PinDirection,
  Pin,
  GraphNode,
  Connection,
  GraphVariable,
  GraphFunction,
  GraphAnnotation,
  VisualProject
} from './contracts';

export type {
  PinType,
  PinDirection,
  Pin,
  GraphNode,
  Connection,
  GraphVariable,
  GraphFunction,
  GraphAnnotation,
  VisualProject
} from './contracts';

export const PIN_COLORS: Record<PinType, string> = {
  exec: '#ffffff',
  boolean: '#e0483d',
  integer: '#3dd68c',
  float: '#3dd6b0',
  string: '#c586c0',
  vector: '#e8c547',
  vector2d: '#d4a84b',
  rotator: '#d4a84b',
  transform: '#9b8bd4',
  wildcard: '#c4a7e7'
};

export const PIN_LABELS: Record<PinType, string> = {
  exec: 'Exec',
  boolean: 'Boolean',
  integer: 'Integer',
  float: 'Float',
  string: 'String',
  vector: 'Vector (3× float)',
  vector2d: 'Vector2D (2× float)',
  rotator: 'Rotator (Pitch, Yaw, Roll)',
  transform: 'Transform (Location, Rotation, Scale)',
  wildcard: 'Wildcard (type inferred from connection)'
};

export function typeComponents(t: PinType): number {
  if (t === 'vector') return 3;
  if (t === 'vector2d') return 2;
  if (t === 'rotator') return 3;
  if (t === 'transform') return 9;
  return 1;
}

export function uid(prefix = 'id'): string {
  return `${prefix}_${Math.random().toString(36).slice(2, 10)}`;
}

export function canConnect(a: PinType, b: PinType): boolean {
  // Exec остаётся отдельной областью. Wildcard разрешён только для Data Pins.
  if (a === 'exec' || b === 'exec') {
    return a === 'exec' && b === 'exec';
  }

  return a === b || a === 'wildcard' || b === 'wildcard';
}

export function makeExecPin(dir: PinDirection, name = dir === 'input' ? 'In' : 'Out'): Pin {
  return { id: uid('pin'), name, type: 'exec', direction: dir };
}

export function makeDataPin(
  dir: PinDirection,
  type: PinType,
  name: string,
  containerKind?: 'array' | 'structure'
): Pin {
  return {
    id: uid('pin'),
    name,
    type,
    direction: dir,
    ...(containerKind ? { containerKind } : {})
  };
}

/** Возвращает литерал по умолчанию для поля Blueprint Struct. */
export function defaultStructFieldValue(
  type: Exclude<PinType, 'exec' | 'wildcard'>,
  explicitValue?: string
): string {
  if (explicitValue !== undefined) return explicitValue;
  switch (type) {
    case 'boolean': return 'false';
    case 'integer': return '0';
    case 'float': return '0.0';
    case 'string': return '';
    case 'vector':
    case 'rotator': return '0.0, 0.0, 0.0';
    case 'vector2d': return '0.0, 0.0';
    case 'transform': return '0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0';
  }
}

export interface NodeTemplate {
  kind: string;
  title: string;
  category: string;
  /** Events | Functions | Flow | Math | … */
  subcategory: string;
  color?: string;
  pins: () => Pin[];
  /** Начальные значения специальных входов, индексируемые по имени пина. */
  defaultPinValues?: Record<string, string>;
  subtitle?: string;
}

/** UE5-like: events are red */
export const CATEGORY_COLORS: Record<string, string> = {
  'samp.inc': '#c45c5c',
  'Samp Engine': '#5a7a9a',
  Variables: '#6b4a8a',
  Functions: '#4a6a8a'
};

export const NODE_LIBRARY: NodeTemplate[] = [
  // ——— samp.inc (SA-MP API / events) ———
  {
    kind: 'event_init',
    title: 'OnGameModeInit',
    category: 'samp.inc',
    subcategory: 'Events',
    color: '#a33a3a',
    pins: () => [makeExecPin('output', 'Then')]
  },
  {
    kind: 'event_connect',
    title: 'OnPlayerConnect',
    category: 'samp.inc',
    subcategory: 'Events',
    color: '#a33a3a',
    pins: () => [
      makeExecPin('output', 'Then'),
      makeDataPin('output', 'integer', 'playerid')
    ]
  },
  {
    kind: 'event_disconnect',
    title: 'OnPlayerDisconnect',
    category: 'samp.inc',
    subcategory: 'Events',
    color: '#a33a3a',
    pins: () => [
      makeExecPin('output', 'Then'),
      makeDataPin('output', 'integer', 'playerid'),
      makeDataPin('output', 'integer', 'reason')
    ]
  },
  {
    kind: 'event_command',
    title: 'OnPlayerCommandText',
    category: 'samp.inc',
    subcategory: 'Events',
    color: '#a33a3a',
    pins: () => [
      makeExecPin('output', 'Then'),
      makeDataPin('output', 'integer', 'playerid'),
      makeDataPin('output', 'string', 'cmdtext')
    ]
  },
  {
    kind: 'send_message',
    title: 'SendClientMessage',
    category: 'samp.inc',
    subcategory: 'Players',
    color: '#3d5a8a',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'integer', 'playerid'),
      makeDataPin('input', 'string', 'message'),
      makeExecPin('output', 'Then')
    ]
  },
  {
    kind: 'set_pos',
    title: 'SetPlayerPos',
    category: 'samp.inc',
    subcategory: 'Players',
    color: '#3d5a8a',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'integer', 'playerid'),
      makeDataPin('input', 'float', 'X'),
      makeDataPin('input', 'float', 'Y'),
      makeDataPin('input', 'float', 'Z'),
      makeExecPin('output', 'Then')
    ]
  },
  {
    kind: 'get_name',
    title: 'GetPlayerName',
    category: 'samp.inc',
    subcategory: 'Players',
    color: '#3d5a8a',
    pins: () => [
      makeDataPin('input', 'integer', 'playerid'),
      makeDataPin('output', 'string', 'Name')
    ]
  },
  {
    kind: 'print',
    title: 'print',
    category: 'samp.inc',
    subcategory: 'Debug',
    color: '#3d5a8a',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'string', 'Text'),
      makeExecPin('output', 'Then')
    ]
  },

  // ——— Samp Engine: pure string expressions ———
  {
    kind: 'format_string',
    title: 'Format String',
    category: 'Samp Engine',
    subcategory: 'String',
    color: '#4f7ca8',
    subtitle: 'Named / indexed placeholders',
    pins: () => [
      makeDataPin('input', 'string', 'Format'),
      makeDataPin('output', 'string', 'Result')
    ]
  },
  {
    kind: 'append_string',
    title: 'Append',
    category: 'Samp Engine',
    subcategory: 'String',
    color: '#4f7ca8',
    subtitle: 'Concatenate strings',
    pins: () => [
      makeDataPin('input', 'string', 'A'),
      makeDataPin('input', 'string', 'B'),
      makeDataPin('output', 'string', 'Result')
    ]
  },

  // ——— Samp Engine (helpers: flow, math, compare) ———
  {
    kind: 'return',
    title: 'Return',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#7a3d3d',
    pins: () => [makeExecPin('input', 'In')]
  },

  {
    kind: 'branch',
    title: 'Branch',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#5a5a6e',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'boolean', 'Condition'),
      makeExecPin('output', 'True'),
      makeExecPin('output', 'False')
    ]
  },
  {
    kind: 'for_loop',
    title: 'For Loop',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#5a5a6e',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'integer', 'First Index'),
      makeDataPin('input', 'integer', 'Last Index'),
      makeExecPin('output', 'Loop Body'),
      makeDataPin('output', 'integer', 'Index'),
      makeExecPin('output', 'Completed')
    ],
    defaultPinValues: { 'First Index': '0', 'Last Index': '10' }
  },
  {
    kind: 'sequence',
    title: 'Sequence',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#5a5a6e',
    pins: () => [
      makeExecPin('input', 'In'),
      makeExecPin('output', 'Then 0'),
      makeExecPin('output', 'Then 1')
    ]
  },
  {
    kind: 'loop_break',
    title: 'Break',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#7a3d3d',
    pins: () => [makeExecPin('input', 'In')]
  },
  {
    kind: 'loop_continue',
    title: 'Continue',
    category: 'Samp Engine',
    subcategory: 'Flow',
    color: '#7a3d3d',
    pins: () => [makeExecPin('input', 'In')]
  },
  {
    kind: 'delay',
    title: 'Delay',
    category: 'Samp Engine',
    subcategory: 'Flow',
    subtitle: 'ms',
    color: '#5a5a6e',
    pins: () => [
      makeExecPin('input', 'In'),
      makeDataPin('input', 'integer', 'Duration'),
      makeExecPin('output', 'Completed')
    ]
  },
  {
    kind: 'add_int',
    title: 'Integer +',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'integer', 'Result')
    ]
  },
  {
    kind: 'sub_int',
    title: 'Integer −',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'integer', 'Result')
    ]
  },
  {
    kind: 'mul_int',
    title: 'Integer ×',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'integer', 'Result')
    ]
  },
  {
    kind: 'div_int',
    title: 'Integer ÷',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'integer', 'Result')
    ]
  },
  {
    kind: 'add_float',
    title: 'Float +',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'float', 'Result')
    ]
  },
  // ==========================================================================
  // FLOAT ARITHMETIC
  // ==========================================================================

  {
    kind: 'sub_float',
    title: 'Float −',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'float', 'Result')
    ]
  },
  {
    kind: 'mul_float',
    title: 'Float ×',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'float', 'Result')
    ]
  },
  {
    kind: 'div_float',
    title: 'Float ÷',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'float', 'Result')
    ]
  },
  {
    kind: 'eq_int',
    title: '==',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'neq_int',
    title: '!=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'lt_int',
    title: '<',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'lte_int',
    title: '<=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'gt_int',
    title: '>',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'gte_int',
    title: '>=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Integer',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'A'),
      makeDataPin('input', 'integer', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  // ==========================================================================
  // FLOAT COMPARISON
  // ==========================================================================

  {
    kind: 'eq_float',
    title: '==',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'neq_float',
    title: '!=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'lt_float',
    title: '<',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'lte_float',
    title: '<=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'gt_float',
    title: '>',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'gte_float',
    title: '>=',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'A'),
      makeDataPin('input', 'float', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  // ==========================================================================
  // BOOLEAN LOGIC
  // ==========================================================================

  {
    kind: 'and_bool',
    title: 'AND',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Boolean',
    color: '#8874b8',
    pins: () => [
      makeDataPin('input', 'boolean', 'A'),
      makeDataPin('input', 'boolean', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'or_bool',
    title: 'OR',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Boolean',
    color: '#8874b8',
    pins: () => [
      makeDataPin('input', 'boolean', 'A'),
      makeDataPin('input', 'boolean', 'B'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },
  {
    kind: 'not_bool',
    title: 'NOT',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Boolean',
    color: '#8874b8',
    pins: () => [
      makeDataPin('input', 'boolean', 'Value'),
      makeDataPin('output', 'boolean', 'Result')
    ]
  },

  // ==========================================================================
  // NUMERIC CONVERSIONS
  // ==========================================================================

  {
    kind: 'to_float',
    title: 'To Float',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'integer', 'Value'),
      makeDataPin('output', 'float', 'Result')
    ]
  },
  {
    kind: 'to_integer',
    title: 'To Integer',
    category: 'Samp Engine',
    subcategory: 'Math',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'Value'),
      makeDataPin('output', 'integer', 'Result')
    ]
  },
  {
    kind: 'make_vector',
    title: 'Make Vector',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: '3× float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'X'),
      makeDataPin('input', 'float', 'Y'),
      makeDataPin('input', 'float', 'Z'),
      makeDataPin('output', 'vector', 'Vector')
    ]
  },
  {
    kind: 'break_vector',
    title: 'Break Vector',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'X Y Z',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'vector', 'Vector'),
      makeDataPin('output', 'float', 'X'),
      makeDataPin('output', 'float', 'Y'),
      makeDataPin('output', 'float', 'Z')
    ]
  },
  {
    kind: 'make_vector2d',
    title: 'Make Vector2D',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: '2× float',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'X'),
      makeDataPin('input', 'float', 'Y'),
      makeDataPin('output', 'vector2d', 'Vector2D')
    ]
  },
  {
    kind: 'break_vector2d',
    title: 'Break Vector2D',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'X Y',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'vector2d', 'Vector2D'),
      makeDataPin('output', 'float', 'X'),
      makeDataPin('output', 'float', 'Y')
    ]
  },
  {
    kind: 'make_rotator',
    title: 'Make Rotator',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Pitch / Yaw / Roll',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'float', 'Pitch'),
      makeDataPin('input', 'float', 'Yaw'),
      makeDataPin('input', 'float', 'Roll'),
      makeDataPin('output', 'rotator', 'Rotation')
    ]
  },
  {
    kind: 'break_rotator',
    title: 'Break Rotator',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Pitch / Yaw / Roll',
    color: '#3d8a7a',
    pins: () => [
      makeDataPin('input', 'rotator', 'Rotation'),
      makeDataPin('output', 'float', 'Pitch'),
      makeDataPin('output', 'float', 'Yaw'),
      makeDataPin('output', 'float', 'Roll')
    ]
  },
  {
    kind: 'make_transform',
    title: 'Make Transform',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Location / Rotation / Scale',
    color: '#8b77c7',
    defaultPinValues: { Scale: '1.0, 1.0, 1.0' },
    pins: () => [
      makeDataPin('input', 'vector', 'Location'),
      makeDataPin('input', 'rotator', 'Rotation'),
      makeDataPin('input', 'vector', 'Scale'),
      makeDataPin('output', 'transform', 'Transform')
    ]
  },
  {
    kind: 'break_transform',
    title: 'Break Transform',
    category: 'Samp Engine',
    subcategory: 'Math',
    subtitle: 'Location / Rotation / Scale',
    color: '#8b77c7',
    pins: () => [
      makeDataPin('input', 'transform', 'Transform'),
      makeDataPin('output', 'vector', 'Location'),
      makeDataPin('output', 'rotator', 'Rotation'),
      makeDataPin('output', 'vector', 'Scale')
    ]
  }
];

export function createEmptyProject(name = 'Untitled'): VisualProject {
  type Ev = { kind: string; title: string; pins: Pin[] };
  const mk = (kind: string, title: string, data: [PinType, string][] = []): Ev => ({
    kind,
    title,
    pins: [makeExecPin('output', 'Then'), ...data.map(([t, n]) => makeDataPin('output', t, n))]
  });
  const events: Ev[] = [
    mk('event_init', 'OnGameModeInit'),
    mk('event_exit', 'OnGameModeExit'),
    mk('event_request_class', 'OnPlayerRequestClass', [['integer', 'playerid'], ['integer', 'classid']]),
    mk('event_connect', 'OnPlayerConnect', [['integer', 'playerid']]),
    mk('event_disconnect', 'OnPlayerDisconnect', [['integer', 'playerid'], ['integer', 'reason']]),
    mk('event_spawn', 'OnPlayerSpawn', [['integer', 'playerid']]),
    mk('event_death', 'OnPlayerDeath', [['integer', 'playerid'], ['integer', 'killerid'], ['integer', 'reason']]),
    mk('event_vehicle_spawn', 'OnVehicleSpawn', [['integer', 'vehicleid']]),
    mk('event_vehicle_death', 'OnVehicleDeath', [['integer', 'vehicleid'], ['integer', 'killerid']]),
    mk('event_text', 'OnPlayerText', [['integer', 'playerid'], ['string', 'text']]),
    mk('event_command', 'OnPlayerCommandText', [['integer', 'playerid'], ['string', 'cmdtext']]),
    mk('event_enter_vehicle', 'OnPlayerEnterVehicle', [['integer', 'playerid'], ['integer', 'vehicleid'], ['boolean', 'ispassenger']]),
    mk('event_exit_vehicle', 'OnPlayerExitVehicle', [['integer', 'playerid'], ['integer', 'vehicleid']]),
    mk('event_state', 'OnPlayerStateChange', [['integer', 'playerid'], ['integer', 'newstate'], ['integer', 'oldstate']]),
    mk('event_checkpoint', 'OnPlayerEnterCheckpoint', [['integer', 'playerid']]),
    mk('event_leave_cp', 'OnPlayerLeaveCheckpoint', [['integer', 'playerid']]),
    mk('event_rcon', 'OnRconCommand', [['string', 'cmd']]),
    mk('event_request_spawn', 'OnPlayerRequestSpawn', [['integer', 'playerid']]),
    mk('event_key', 'OnPlayerKeyStateChange', [['integer', 'playerid'], ['integer', 'newkeys'], ['integer', 'oldkeys']]),
    mk('event_update', 'OnPlayerUpdate', [['integer', 'playerid']]),
    mk('event_dialog', 'OnDialogResponse', [['integer', 'playerid'], ['integer', 'dialogid'], ['boolean', 'response'], ['integer', 'listitem'], ['string', 'inputtext']]),
    mk('event_click_player', 'OnPlayerClickPlayer', [['integer', 'playerid'], ['integer', 'clickedplayerid'], ['integer', 'source']])
  ];
  const startY = 60;
  const gap = 96;
  const nodes = events.map((ev, i) => ({
    id: uid('node'),
    kind: ev.kind,
    title: ev.title,
    x: 72,
    y: startY + i * gap,
    pins: ev.pins,
    pinValues: {} as Record<string, string>
  }));
  return {
    version: 1,
    name,
    globals: [],
    macros: [],
    eventGraph: { nodes, connections: [] },
    functions: []
  };
}


export function createFunctionEntryNodes(fn: GraphFunction): {
  nodes: GraphNode[];
  connections: Connection[];
} {
  const entryPins: Pin[] = [
    makeExecPin('output', 'Then'),
    ...fn.inputs.map((p) => ({ ...p, id: uid('pin'), direction: 'output' as const }))
  ];
  const returnPins: Pin[] = [
    makeExecPin('input', 'In'),
    ...fn.outputs.map((p) => ({ ...p, id: uid('pin'), direction: 'input' as const }))
  ];
  return {
    nodes: [
      {
        id: uid('node'),
        kind: 'entry',
        title: fn.name,
        subtitle: 'Entry',
        x: 80,
        y: 120,
        pins: entryPins,
        pinValues: {}
      },
      {
        id: uid('node'),
        kind: 'return',
        title: 'Return',
        subtitle: fn.name,
        x: 480,
        y: 120,
        pins: returnPins,
        pinValues: {}
      }
    ],
    connections: []
  };
}

export function defaultValueFor(type: PinType): string {
  switch (type) {
    case 'boolean':
      return 'false';
    case 'integer':
      return '0';
    case 'float':
      return '0.0';
    case 'string':
      return '';
    case 'vector':
      return '0.0, 0.0, 0.0';
    case 'vector2d':
      return '0.0, 0.0';
    case 'rotator':
      return '0.0, 0.0, 0.0';
    case 'transform':
      return '0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0';
    default:
      return '';
  }
}
