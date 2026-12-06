/**
 * Pawn code generator from visual graph (TypeScript).
 */
import type {
  VisualProject,
  GraphNode,
  Connection,
  GraphVariable,
  GraphFunction,
  Pin,
  PinType
} from './types';
import { defaultValueFor } from './types';

interface Graph {
  nodes: GraphNode[];
  connections: Connection[];
}

function findNode(g: Graph, id: string) {
  return g.nodes.find((n) => n.id === id);
}
function pinById(node: GraphNode, pinId: string) {
  return node.pins.find((p) => p.id === pinId);
}

function literal(type: PinType, raw?: string): string {
  const v = (raw ?? defaultValueFor(type)).trim();
  switch (type) {
    case 'string':
      if (v.startsWith('"') && v.endsWith('"')) return v;
      return `"${v.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"`;
    case 'boolean':
      return v === 'true' || v === '1' ? 'true' : 'false';
    case 'float':
      return v.includes('.') ? v : `${v || '0'}.0`;
    case 'vector': {
      const p = v.split(',').map((s) => s.trim());
      while (p.length < 3) p.push('0.0');
      return `{${p.slice(0, 3).join(', ')}}`;
    }
    case 'vector2d': {
      const p = v.split(',').map((s) => s.trim());
      while (p.length < 2) p.push('0.0');
      return `{${p.slice(0, 2).join(', ')}}`;
    }
    default:
      return v || '0';
  }
}

function pinDefault(node: GraphNode, pin: Pin, pinDefaults: Record<string, string>): string {
  return pinDefaults[pin.id] ?? node.pinValues?.[pin.id] ?? defaultValueFor(pin.type);
}

/** Temps emitted while resolving pure nodes / call results */
type EmitCtx = {
  lines: string[];
  indent: string;
  temps: Map<string, string>; // `${nodeId}:${pinId}` -> expr or temp name
  tempCount: number;
};

function tempKey(nodeId: string, pinId: string) {
  return `${nodeId}:${pinId}`;
}

function resolveInput(
  g: Graph,
  node: GraphNode,
  pinName: string,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
): string {
  const pin = node.pins.find((p) => p.direction === 'input' && p.name === pinName);
  if (!pin) return '0';

  const conn = g.connections.find((c) => c.toNode === node.id && c.toPin === pin.id);
  if (conn) {
    const src = findNode(g, conn.fromNode);
    if (!src) return literal(pin.type, pinDefault(node, pin, pinDefaults));
    const srcPin = pinById(src, conn.fromPin);
    return exprFromOutput(g, src, srcPin, pinDefaults, ctx);
  }
  return literal(pin.type, pinDefault(node, pin, pinDefaults));
}

function ensureCallEmitted(
  g: Graph,
  node: GraphNode,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
) {
  const marker = `call:${node.id}`;
  if (ctx.temps.has(marker)) return;
  ctx.temps.set(marker, '1');

  if (node.kind === 'get_name') {
    const pid = resolveInput(g, node, 'playerid', pinDefaults, ctx);
    const buf = `_name_${ctx.tempCount++}`;
    ctx.lines.push(`${ctx.indent}new ${buf}[MAX_PLAYER_NAME];`);
    ctx.lines.push(`${ctx.indent}GetPlayerName(${pid}, ${buf}, sizeof ${buf});`);
    const namePin = node.pins.find((p) => p.direction === 'output' && p.name === 'Name');
    if (namePin) ctx.temps.set(tempKey(node.id, namePin.id), buf);
    return;
  }

  if (node.kind === 'call') {
    const inArgs = node.pins.filter((p) => p.direction === 'input' && p.type !== 'exec');
    const outData = node.pins.filter((p) => p.direction === 'output' && p.type !== 'exec');
    const args = inArgs.map((p) => resolveInput(g, node, p.name, pinDefaults, ctx));

    // Prepare out buffers / vars for extra outputs (all except first used as return)
    const retPin = outData[0];
    const extraOuts = outData.slice(1);
    const extraArgNames: string[] = [];

    for (const op of extraOuts) {
      const tname = `_${op.name}_${ctx.tempCount++}`;
      if (op.type === 'string') {
        ctx.lines.push(`${ctx.indent}new ${tname}[144];`);
      } else if (op.type === 'float') {
        ctx.lines.push(`${ctx.indent}new Float:${tname};`);
      } else if (op.type === 'boolean') {
        ctx.lines.push(`${ctx.indent}new bool:${tname};`);
      } else if (op.type === 'vector') {
        // вектор — массив Float[3], а не скаляр (иначе error 035 при передаче)
        ctx.lines.push(`${ctx.indent}new Float:${tname}[3];`);
      } else if (op.type === 'vector2d') {
        ctx.lines.push(`${ctx.indent}new Float:${tname}[2];`);
      } else {
        ctx.lines.push(`${ctx.indent}new ${tname};`);
      }
      extraArgNames.push(tname);
      ctx.temps.set(tempKey(node.id, op.id), tname);
    }

    const callArgs = [...args, ...extraArgNames].join(', ');
    if (retPin) {
      const rname = `_${retPin.name}_${ctx.tempCount++}`;
      if (retPin.type === 'string') {
        // rare as return
        ctx.lines.push(`${ctx.indent}new ${rname}[144];`);
        ctx.lines.push(`${ctx.indent}${rname} = ${node.title}(${callArgs});`);
      } else if (retPin.type === 'float') {
        ctx.lines.push(`${ctx.indent}new Float:${rname} = ${node.title}(${callArgs});`);
      } else if (retPin.type === 'boolean') {
        ctx.lines.push(`${ctx.indent}new bool:${rname} = ${node.title}(${callArgs});`);
      } else {
        ctx.lines.push(`${ctx.indent}new ${rname} = ${node.title}(${callArgs});`);
      }
      ctx.temps.set(tempKey(node.id, retPin.id), rname);
    } else {
      ctx.lines.push(`${ctx.indent}${node.title}(${callArgs});`);
    }
  }
}

function exprFromOutput(
  g: Graph,
  node: GraphNode,
  pin: Pin | undefined,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
): string {
  if (!pin) return '0';

  const cached = ctx.temps.get(tempKey(node.id, pin.id));
  if (cached) return cached;

  switch (node.kind) {
    case 'var_get':
      return node.subtitle || 'unknown_var';
    case 'entry':
      return pin.name;
    case 'add_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} + ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'sub_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} - ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'mul_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} * ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'div_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} / ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'add_float':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} + ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'eq_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} == ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'neq_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} != ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'lt_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} < ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'lte_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} <= ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'gt_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} > ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'gte_int':
      return `(${resolveInput(g, node, 'A', pinDefaults, ctx)} >= ${resolveInput(g, node, 'B', pinDefaults, ctx)})`;
    case 'make_vector':
      return `{${resolveInput(g, node, 'X', pinDefaults, ctx)}, ${resolveInput(g, node, 'Y', pinDefaults, ctx)}, ${resolveInput(g, node, 'Z', pinDefaults, ctx)}}`;
    case 'make_vector2d':
      return `{${resolveInput(g, node, 'X', pinDefaults, ctx)}, ${resolveInput(g, node, 'Y', pinDefaults, ctx)}}`;
    case 'break_vector':
    case 'break_vector2d': {
      const src = resolveInput(
        g,
        node,
        node.kind === 'break_vector' ? 'Vector' : 'Vector2D',
        pinDefaults,
        ctx
      );
      if (pin.name === 'X') return `${src}[0]`;
      if (pin.name === 'Y') return `${src}[1]`;
      if (pin.name === 'Z') return `${src}[2]`;
      return '0.0';
    }
    case 'get_name':
    case 'call': {
      ensureCallEmitted(g, node, pinDefaults, ctx);
      return ctx.temps.get(tempKey(node.id, pin.id)) ?? '0';
    }
    default:
      return pin.name;
  }
}

function execTargets(g: Graph, nodeId: string, outPinName?: string): string[] {
  const node = findNode(g, nodeId);
  if (!node) return [];
  const outs = node.pins.filter(
    (p) =>
      p.direction === 'output' &&
      p.type === 'exec' &&
      (outPinName ? p.name === outPinName : true)
  );
  const result: string[] = [];
  for (const op of outs) {
    for (const c of g.connections) {
      if (c.fromNode === nodeId && c.fromPin === op.id) result.push(c.toNode);
    }
  }
  return result;
}

function emitNode(
	g: Graph,
	nodeId: string,
	pinDefaults: Record<string, string>,
	ctx: EmitCtx,
	visited: Set<string>,
	stopAtReturn = true,
	isEvent = false // контекст public-колбэка: Return без значения = return 1
) {
	if (visited.has(nodeId)) return;
	visited.add(nodeId);
	const node = findNode(g, nodeId);
	if (!node) return;

	if (node.kind === 'return') {
		// handled by parent function emitter
		return;
	}

	// Ensure pure side of call nodes still emit if on exec chain
	if (node.kind === 'call' || node.kind === 'get_name') {
		ensureCallEmitted(g, node, pinDefaults, ctx);
	}

	switch (node.kind) {
		case 'sequence': {
			for (const name of ['Then 0', 'Then 1', 'Then 2', 'Then 3']) {
				for (const t of execTargets(g, nodeId, name)) {
					emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
				}
			}
			break;
		}
		case 'branch': {
			const cond = resolveInput(g, node, 'Condition', pinDefaults, ctx);
			ctx.lines.push(`${ctx.indent}if (${cond})`);
			ctx.lines.push(`${ctx.indent}{`);
			const trueCtx: EmitCtx = {
				lines: ctx.lines,
				indent: ctx.indent + '    ',
				temps: ctx.temps,
				tempCount: ctx.tempCount
			};
			for (const t of execTargets(g, nodeId, 'True')) {
				const tn = findNode(g, t);
				if (tn?.kind === 'return') {
					emitReturn(g, tn, pinDefaults, trueCtx, isEvent);
				} else {
					emitNode(g, t, pinDefaults, trueCtx, new Set(visited), stopAtReturn, isEvent);
				}
			}
			ctx.tempCount = trueCtx.tempCount;
			ctx.lines.push(`${ctx.indent}}`);

			const falses = execTargets(g, nodeId, 'False');
			if (falses.length) {
				ctx.lines.push(`${ctx.indent}else`);
				ctx.lines.push(`${ctx.indent}{`);
				const falseCtx: EmitCtx = {
					lines: ctx.lines,
					indent: ctx.indent + '    ',
					temps: ctx.temps,
					tempCount: ctx.tempCount
				};
				for (const t of falses) {
					const tn = findNode(g, t);
					if (tn?.kind === 'return') {
						emitReturn(g, tn, pinDefaults, falseCtx, isEvent);
					} else {
						emitNode(g, t, pinDefaults, falseCtx, new Set(visited), stopAtReturn, isEvent);
					}
				}
				ctx.tempCount = falseCtx.tempCount;
				ctx.lines.push(`${ctx.indent}}`);
			}
			break;
		}
		case 'print': {
			const text = resolveInput(g, node, 'Text', pinDefaults, ctx);
			ctx.lines.push(`${ctx.indent}print(${text});`);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		case 'send_message': {
			ctx.lines.push(
				`${ctx.indent}SendClientMessage(${resolveInput(g, node, 'playerid', pinDefaults, ctx)}, -1, ${resolveInput(g, node, 'message', pinDefaults, ctx)});`
			);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		case 'set_pos': {
			ctx.lines.push(
				`${ctx.indent}SetPlayerPos(${resolveInput(g, node, 'playerid', pinDefaults, ctx)}, ${resolveInput(g, node, 'X', pinDefaults, ctx)}, ${resolveInput(g, node, 'Y', pinDefaults, ctx)}, ${resolveInput(g, node, 'Z', pinDefaults, ctx)});`
			);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		case 'var_set': {
			const dataPin = node.pins.find((p) => p.direction === 'input' && p.type !== 'exec');
			const name = node.subtitle || dataPin?.name || 'var';
			const v = dataPin ? resolveInput(g, node, dataPin.name, pinDefaults, ctx) : '0';
			ctx.lines.push(`${ctx.indent}${name} = ${v};`);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		case 'delay': {
			ctx.lines.push(
				`${ctx.indent}// TODO delay ${resolveInput(g, node, 'Duration', pinDefaults, ctx)} ms`
			);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		case 'call': {
			ensureCallEmitted(g, node, pinDefaults, ctx);
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
			break;
		}
		default: {
			for (const t of execTargets(g, nodeId)) emitNode(g, t, pinDefaults, ctx, visited, stopAtReturn, isEvent);
		}
	}
}

function emitReturn(
g: Graph,
retNode: GraphNode,
pinDefaults: Record<string, string>,
ctx: EmitCtx,
isEvent = false // true для public-колбэков: они обязаны возвращать значение
) {
// Assign ref outs then return first data pin if any
const dataIns = retNode.pins.filter((p) => p.direction === 'input' && p.type !== 'exec');
if (dataIns.length === 0) {
	// В событии голый return; даёт warning 209 — возвращаем 1
	ctx.lines.push(`${ctx.indent}${isEvent ? 'return 1;' : 'return;'}`);
	return;
}
// Convention matching generateFunction signature:
// first output of fn = return value; rest = by-ref params already named as pins
const retPin = dataIns[0];
for (let i = 1; i < dataIns.length; i++) {
	const p = dataIns[i];
	const expr = resolveInput(g, retNode, p.name, pinDefaults, ctx);
	if (p.type === 'string') {
		// string arrays: use format/copy
		ctx.lines.push(`${ctx.indent}format(${p.name}, sizeof ${p.name}, "%s", ${expr});`);
	} else if (p.type === 'vector' || p.type === 'vector2d') {
		// присваивание массива литералом {..} в Pawn запрещено — только поэлементно
		const n = p.type === 'vector' ? 3 : 2;
		const parts = expr.replace(/^\{|\}$/g, '').split(',').map((s) => s.trim());
		while (parts.length < n) parts.push('0.0');
		for (let k = 0; k < n; k++) {
			ctx.lines.push(`${ctx.indent}${p.name}[${k}] = ${parts[k]};`);
		}
	} else {
		ctx.lines.push(`${ctx.indent}${p.name} = ${expr};`);
	}
}
const retExpr = resolveInput(g, retNode, retPin.name, pinDefaults, ctx);
ctx.lines.push(`${ctx.indent}return ${retExpr};`);
}

function pawnTag(type: PinType): string {
  if (type === 'boolean') return 'bool:';
  if (type === 'float') return 'Float:';
  return '';
}

function paramDecl(p: Pin, asRef = false): string {
  // Pawn arrays are always by reference — no &
  if (p.type === 'string') return `${p.name}[]`;
  if (p.type === 'vector') return `Float:${p.name}[3]`;
  if (p.type === 'vector2d') return `Float:${p.name}[2]`;
  const ref = asRef ? '&' : '';
  return `${ref}${pawnTag(p.type)}${p.name}`;
}

function pawnVarDecl(v: GraphVariable): string {
  const def = v.defaultValue ?? defaultValueFor(v.type);
  if (v.type === 'string') {
    const s = def.includes('"') ? def : `"${def}"`;
    return `new ${v.name}[144] = ${s};`;
  }
  if (v.type === 'vector') {
    const parts = def.split(',').map((x) => x.trim());
    while (parts.length < 3) parts.push('0.0');
    return `new Float:${v.name}[3] = {${parts.slice(0, 3).join(', ')}};`;
  }
  if (v.type === 'vector2d') {
    const parts = def.split(',').map((x) => x.trim());
    while (parts.length < 2) parts.push('0.0');
    return `new Float:${v.name}[2] = {${parts.slice(0, 2).join(', ')}};`;
  }
  if (v.type === 'float') return `new Float:${v.name} = ${def.includes('.') ? def : def + '.0'};`;
  if (v.type === 'boolean')
    return `new bool:${v.name} = ${def === 'true' || def === '1' ? 'true' : 'false'};`;
  return `new ${v.name} = ${def || '0'};`;
}

function generateFunction(fn: GraphFunction, pinDefaults: Record<string, string>): string[] {
  const g: Graph = { nodes: fn.nodes, connections: fn.connections };
  const dataOutputs = fn.outputs.filter((p) => p.type !== 'exec');
  const retOut = dataOutputs[0];
  const refOuts = dataOutputs.slice(1);

  const params = [
    ...fn.inputs.map((p) => paramDecl(p, false)),
    ...refOuts.map((p) => paramDecl(p, true))
  ];
  const retTag = retOut ? pawnTag(retOut.type) : '';
  const lines: string[] = [];
  lines.push(`stock ${retTag}${fn.name}(${params.join(', ')})`);
  lines.push('{');

  for (const loc of fn.localVariables) lines.push(`    ${pawnVarDecl(loc)}`);

  const entry = fn.nodes.find((n) => n.kind === 'entry');
  const retNode = fn.nodes.find((n) => n.kind === 'return');
  const ctx: EmitCtx = { lines, indent: '    ', temps: new Map(), tempCount: 0 };

  if (entry) {
    for (const t of execTargets(g, entry.id)) {
      const n = findNode(g, t);
      if (n?.kind === 'return') {
        emitReturn(g, n, pinDefaults, ctx);
      } else {
        emitNode(g, t, pinDefaults, ctx, new Set(retNode ? [retNode.id] : []));
      }
    }
  }

  // If nothing returned yet, default return
  if (!lines.some((l) => l.trim().startsWith('return'))) {
    if (retNode) {
      emitReturn(g, retNode, pinDefaults, ctx);
    } else if (retOut) {
      lines.push(`    return ${literal(retOut.type)};`);
    }
  }

  lines.push('}');
  return lines;
}

const EVENT_MAP: Record<string, { sig: string; footer?: string[] }> = {
  event_init: { sig: 'public OnGameModeInit()', footer: ['    return 1;'] },
  event_exit: { sig: 'public OnGameModeExit()', footer: ['    return 1;'] },
  event_request_class: {
    sig: 'public OnPlayerRequestClass(playerid, classid)',
    footer: ['    return 1;']
  },
  event_connect: { sig: 'public OnPlayerConnect(playerid)', footer: ['    return 1;'] },
  event_disconnect: {
    sig: 'public OnPlayerDisconnect(playerid, reason)',
    footer: ['    return 1;']
  },
  event_spawn: { sig: 'public OnPlayerSpawn(playerid)', footer: ['    return 1;'] },
  event_death: {
    sig: 'public OnPlayerDeath(playerid, killerid, reason)',
    footer: ['    return 1;']
  },
  event_text: {
    sig: 'public OnPlayerText(playerid, text[])',
    footer: ['    return 1;']
  },
  event_command: {
    sig: 'public OnPlayerCommandText(playerid, cmdtext[])',
    footer: ['    return 0;']
  },
  event_state: {
    sig: 'public OnPlayerStateChange(playerid, newstate, oldstate)',
    footer: ['    return 1;']
  },
  event_enter_vehicle: {
    sig: 'public OnPlayerEnterVehicle(playerid, vehicleid, ispassenger)',
    footer: ['    return 1;']
  },
  event_dialog: {
    sig: 'public OnDialogResponse(playerid, dialogid, response, listitem, inputtext[])',
    footer: ['    return 1;']
  },
  event_key: {
    sig: 'public OnPlayerKeyStateChange(playerid, newkeys, oldkeys)',
    footer: ['    return 1;']
  },
  event_update: {
    sig: 'public OnPlayerUpdate(playerid)',
    footer: ['    return 1;']
  },
  event_vehicle_spawn: { sig: 'public OnVehicleSpawn(vehicleid)', footer: ['    return 1;'] },
  event_vehicle_death: { sig: 'public OnVehicleDeath(vehicleid, killerid)', footer: ['    return 1;'] },
  event_exit_vehicle: { sig: 'public OnPlayerExitVehicle(playerid, vehicleid)', footer: ['    return 1;'] },
  event_checkpoint: { sig: 'public OnPlayerEnterCheckpoint(playerid)', footer: ['    return 1;'] },
  event_leave_cp: { sig: 'public OnPlayerLeaveCheckpoint(playerid)', footer: ['    return 1;'] },
  event_rcon: { sig: 'public OnRconCommand(cmd[])', footer: ['    return 1;'] },
  event_request_spawn: { sig: 'public OnPlayerRequestSpawn(playerid)', footer: ['    return 1;'] },
  event_click_player: { sig: 'public OnPlayerClickPlayer(playerid, clickedplayerid, source)', footer: ['    return 1;'] }
};

export function generatePawnCode(
  project: VisualProject,
  pinDefaults: Record<string, string> = {}
): string {
  const lines: string[] = [];
  lines.push('// Generated by Samp Engine Visual Graph');
  lines.push('#include <a_samp>');
  lines.push('');

  for (const g of project.globals) lines.push(pawnVarDecl(g));
  if (project.globals.length) lines.push('');

  for (const fn of project.functions) {
    lines.push(...generateFunction(fn, pinDefaults));
    lines.push('');
  }

  const eg = project.eventGraph;
  const eventNodes = eg.nodes.filter((n) => n.kind.startsWith('event_'));
  const emitted = new Set<string>();

  for (const ev of eventNodes) {
    const meta = EVENT_MAP[ev.kind];
    if (!meta || emitted.has(ev.kind)) continue;
    emitted.add(ev.kind);

    lines.push(meta.sig);
    lines.push('{');
    const ctx: EmitCtx = { lines, indent: '    ', temps: new Map(), tempCount: 0 };
    const same = eventNodes.filter((n) => n.kind === ev.kind);
    for (const e of same) {
      for (const t of execTargets(eg, e.id)) {
        const tn = findNode(eg, t);
        if (tn?.kind === 'return') {
          emitReturn(eg, tn, pinDefaults, ctx, true); // событие: Return без значения = return 1
        } else {
          emitNode(eg, t, pinDefaults, ctx, new Set(), true, true);
        }
      }
    }
    if (meta.footer) lines.push(...meta.footer);
    lines.push('}');
    lines.push('');
  }

  if (!emitted.has('event_init')) {
    lines.push('public OnGameModeInit()');
    lines.push('{');
    lines.push('    SetGameModeText("Samp Engine");');
    lines.push('    return 1;');
    lines.push('}');
    lines.push('');
  }

  lines.push('main() {}');
  lines.push('');
  return lines.join('\n');
}
