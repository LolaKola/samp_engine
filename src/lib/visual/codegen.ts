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

const PAWN_STRING_CAPACITY = 144;

function invalidPawnLiteral(
  type: PinType,
  value: string,
  reason: string
): never {
  throw new Error(
    `Pawn Codegen: invalid ${type} literal "${value}": ${reason}`
  );
}

/**
 * Разворачивает scientific notation в обычную десятичную запись.
 *
 * Это важно для совместимости с Rust f64::to_string():
 * TypeScript String(number) может вернуть 1e-7,
 * тогда как Rust Display возвращает десятичную запись.
 */
function expandPawnScientificNotation(value: string): string {
  const match = /^(-?)(\d+)(?:\.(\d*))?[eE]([+-]?\d+)$/.exec(value);

  if (!match) {
    return value;
  }

  const sign = match[1];
  const integerPart = match[2];
  const fractionPart = match[3] ?? '';
  const exponent = Number(match[4]);

  const digits = integerPart + fractionPart;
  const decimalPosition = integerPart.length + exponent;

  if (decimalPosition <= 0) {
    return (
      sign +
      '0.' +
      '0'.repeat(-decimalPosition) +
      digits
    );
  }

  if (decimalPosition >= digits.length) {
    return (
      sign +
      digits +
      '0'.repeat(decimalPosition - digits.length)
    );
  }

  return (
    sign +
    digits.slice(0, decimalPosition) +
    '.' +
    digits.slice(decimalPosition)
  );
}

/**
 * Нормализует Pawn Integer.
 *
 * Сохраняет исходную запись числа после trim.
 * Поддерживает десятичные int32 и hexadecimal literals.
 */
function normalizePawnIntegerLiteral(raw: string): string {
  const value = raw.trim();

  if (!value) {
    return invalidPawnLiteral(
      'integer',
      value,
      'Integer literal cannot be empty'
    );
  }

  if (/^0[xX][0-9a-fA-F]+$/.test(value)) {
    return value;
  }

  if (!/^[+-]?\d+$/.test(value)) {
    return invalidPawnLiteral(
      'integer',
      value,
      'Expected a decimal integer or hexadecimal literal'
    );
  }

  const parsed = Number(value);

  if (
    !Number.isInteger(parsed) ||
    parsed < -2147483648 ||
    parsed > 2147483647
  ) {
    return invalidPawnLiteral(
      'integer',
      value,
      'Integer literal is outside the Pawn int32 range'
    );
  }

  return value;
}

/**
 * Нормализует Pawn Float.
 *
 * Поведение синхронизировано с Rust normalize_float_literal:
 * - проверка корректного числового значения;
 * - запрет NaN и Infinity;
 * - нормализация .5 -> 0.5;
 * - нормализация 12 -> 12.0;
 * - сохранение отрицательного нуля.
 */
function normalizePawnFloatLiteral(raw: string): string {
  const value = raw.trim();

  if (!value) {
    return invalidPawnLiteral(
      'float',
      value,
      'Float literal cannot be empty'
    );
  }

  const validFloat =
    /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(value);

  if (!validFloat) {
    return invalidPawnLiteral(
      'float',
      value,
      'Expected a finite decimal floating-point value'
    );
  }

  const parsed = Number(value);

  if (!Number.isFinite(parsed)) {
    return invalidPawnLiteral(
      'float',
      value,
      'Float literal must be finite'
    );
  }

  let normalized =
    parsed === 0 && value.startsWith('-')
      ? '-0'
      : expandPawnScientificNotation(parsed.toString());

  if (normalized.startsWith('-.')) {
    normalized = normalized.replace(/^-\./, '-0.');
  } else if (normalized.startsWith('+.')) {
    normalized = normalized.replace(/^\+\./, '0.');
  } else if (normalized.startsWith('.')) {
    normalized = `0${normalized}`;
  }

  if (normalized.endsWith('.')) {
    normalized += '0';
  } else if (
    !normalized.includes('.') &&
    !/[eE]/.test(normalized)
  ) {
    normalized += '.0';
  }

  return normalized;
}

/**
 * Проверяет, является ли значение уже заключённой
 * в кавычки Pawn string constant.
 */
function isQuotedPawnString(value: string): boolean {
  if (
    value.length < 2 ||
    value[0] !== '"' ||
    value[value.length - 1] !== '"'
  ) {
    return false;
  }

  let index = 1;

  while (index < value.length - 1) {
    const character = value[index];

    if (character === '\\') {
      index += 2;

      if (index > value.length - 1) {
        return false;
      }

      continue;
    }

    if (
      character === '"' ||
      character === '\n' ||
      character === '\r'
    ) {
      return false;
    }

    index++;
  }

  return true;
}

/**
 * Форматирует строку как Pawn string literal.
 *
 * Не удаляет пробелы по краям: они являются частью
 * пользовательского строкового значения.
 */
function formatPawnStringLiteral(raw: string): string {
  if (isQuotedPawnString(raw)) {
    return raw;
  }

  let result = '"';

  for (const character of raw) {
    switch (character) {
      case '\\':
        result += '\\\\';
        break;

      case '"':
        result += '\\"';
        break;

      case '\n':
        result += '\\n';
        break;

      case '\r':
        result += '\\r';
        break;

      case '\t':
        result += '\\t';
        break;

      case '\0':
        result += '\\0';
        break;

      default:
        result += character;
        break;
    }
  }

  return `${result}"`;
}

/**
 * Форматирует Vector / Vector2D.
 *
 * Отсутствующие компоненты дополняются нулями.
 * Лишние и пустые компоненты запрещены.
 */
function formatPawnVectorLiteral(
  raw: string,
  components: number,
  type: 'vector' | 'vector2d'
): string {
  const value = raw.trim();

  const parts =
    value.length === 0
      ? []
      : value.split(',');

  if (parts.length > components) {
    return invalidPawnLiteral(
      type,
      value,
      `Expected ${components} components, received ${parts.length}`
    );
  }

  const normalized = parts.map((part) =>
    normalizePawnFloatLiteral(part)
  );

  while (normalized.length < components) {
    normalized.push('0.0');
  }

  return `{${normalized.join(', ')}}`;
}

/**
 * Единый публичный контракт Pawn literal formatting.
 *
 * Используется TypeScript Codegen и parity tests.
 * Поведение должно совпадать с Rust format_pawn_literal().
 */
export function formatPawnLiteral(
  type: PinType,
  raw?: string
): string {
  const rawValue = raw ?? defaultValueFor(type);

  switch (type) {
    case 'exec':
      return invalidPawnLiteral(
        type,
        rawValue,
        'Execution cannot be used as a Pawn value'
      );

    case 'integer':
      return normalizePawnIntegerLiteral(rawValue);

    case 'boolean': {
      const value = rawValue.trim().toLowerCase();

      if (value === 'true' || value === '1') {
        return 'true';
      }

      if (value === 'false' || value === '0') {
        return 'false';
      }

      return invalidPawnLiteral(
        type,
        value,
        'Expected true, false, 1 or 0'
      );
    }

    case 'float':
      return normalizePawnFloatLiteral(rawValue);

    case 'string':
      return formatPawnStringLiteral(rawValue);

    case 'vector':
      return formatPawnVectorLiteral(rawValue, 3, 'vector');

    case 'vector2d':
      return formatPawnVectorLiteral(rawValue, 2, 'vector2d');

    default:
      return invalidPawnLiteral(
        type,
        rawValue,
        'Unsupported Pawn literal type'
      );
  }
}

// Сохраняем существующие внутренние места вызова генератора.
const literal = formatPawnLiteral;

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

function pawnTempDeclaration(pin: Pin, name: string): string {
  switch (pin.type) {
    case 'string':
      return `new ${name}[${PAWN_STRING_CAPACITY}];`;

    case 'float':
      return `new Float:${name};`;

    case 'boolean':
      return `new bool:${name};`;

    case 'vector':
      return `new Float:${name}[3];`;

    case 'vector2d':
      return `new Float:${name}[2];`;

    default:
      return `new ${name};`;
  }
}

/**
 * Создаёт временную переменную для выходного пина.
 *
 * initializer используется только для scalar return values.
 * Pawn не возвращает массивы как обычные значения функций.
 */
function createCallTemp(
  pin: Pin,
  ctx: EmitCtx,
  initializer?: string
): string {
  if (
    initializer !== undefined &&
    ['string', 'vector', 'vector2d'].includes(pin.type)
  ) {
    throw new Error(
      `Pawn Codegen: нельзя использовать массивный тип "${pin.type}" ` +
      `как возвращаемое значение пина "${pin.name}". Используй ref/out.`
    );
  }

  const name = `_${pin.name}_${ctx.tempCount++}`;

  const declaration = pawnTempDeclaration(pin, name);

  if (initializer === undefined) {
    ctx.lines.push(`${ctx.indent}${declaration}`);
  } else {
    ctx.lines.push(
      `${ctx.indent}${declaration.replace(/;$/, '')} = ${initializer};`
    );
  }

  return name;
}

function resolveInput(
  g: Graph,
  node: GraphNode,
  pinName: string,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
): string {
  const pin = node.pins.find(
    (candidate) =>
      candidate.direction === 'input' &&
      candidate.name === pinName
  );

  if (!pin) {
    throw new Error(
      `Codegen: узел "${node.kind}" (${node.id}) ` +
      `не содержит input pin "${pinName}".`
    );
  }

  const connection = g.connections.find(
    (candidate) =>
      candidate.toNode === node.id &&
      candidate.toPin === pin.id
  );

  if (connection) {
    const sourceNode = findNode(g, connection.fromNode);

    if (!sourceNode) {
      throw new Error(
        `Codegen: не найден исходный узел "${connection.fromNode}".`
      );
    }

    const sourcePin = pinById(
      sourceNode,
      connection.fromPin
    );

    if (!sourcePin) {
      throw new Error(
        `Codegen: не найден исходный пин "${connection.fromPin}".`
      );
    }

    return exprFromOutput(
      g,
      sourceNode,
      sourcePin,
      pinDefaults,
      ctx
    );
  }

  return literal(
    pin.type,
    pinDefault(node, pin, pinDefaults)
  );
}

function ensureCallEmitted(
  g: Graph,
  node: GraphNode,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
) {
  const marker = `call:${node.id}`;

  if (ctx.temps.has(marker)) {
    return;
  }

  ctx.temps.set(marker, '1');

  // ------------------------------------------------------------------------
  // GET PLAYER NAME
  // ------------------------------------------------------------------------

  if (node.kind === 'get_name') {
    const playerId = resolveInput(
      g,
      node,
      'playerid',
      pinDefaults,
      ctx
    );

    const bufferName = `_name_${ctx.tempCount++}`;

    ctx.lines.push(
      `${ctx.indent}new ${bufferName}[MAX_PLAYER_NAME];`
    );

    ctx.lines.push(
      `${ctx.indent}GetPlayerName(${playerId}, ${bufferName}, sizeof ${bufferName});`
    );

    const namePin = node.pins.find(
      (pin) => pin.direction === 'output' && pin.name === 'Name'
    );

    if (namePin) {
      ctx.temps.set(
        tempKey(node.id, namePin.id),
        bufferName
      );
    }

    return;
  }

  if (node.kind !== 'call') {
    return;
  }

  // ------------------------------------------------------------------------
  // INPUT ARGUMENTS
  // ------------------------------------------------------------------------

  const inputPins = node.pins.filter(
    (pin) => pin.direction === 'input' && pin.type !== 'exec'
  );

  const outputPins = node.pins.filter(
    (pin) => pin.direction === 'output' && pin.type !== 'exec'
  );

  const inputArguments = inputPins.map((pin) =>
    resolveInput(g, node, pin.name, pinDefaults, ctx)
  );

  // ------------------------------------------------------------------------
  // NATIVE PAWN CALL
  //
  // Layout:
  // In
  // Input arguments...
  // Then
  // Ref/out outputs...
  // Success / ReturnValue
  // ------------------------------------------------------------------------

  if (node.subtitle === 'native') {
    const resultPins = outputPins.filter(
      (pin) => pin.name === 'ReturnValue' || pin.name === 'Success'
    );

    if (resultPins.length > 1) {
      throw new Error(
        `Native call "${node.title}" содержит несколько result-пинов.`
      );
    }

    const resultPin = resultPins[0];

    if (
      resultPin &&
      outputPins[outputPins.length - 1] !== resultPin
    ) {
      throw new Error(
        `Native call "${node.title}" должен размещать Success/ReturnValue ` +
        `последним выходным пином.`
      );
    }

    // Все выходы, кроме синтетического ReturnValue/Success,
    // являются настоящими Pawn ref/out параметрами.
    const refOutPins = outputPins.filter(
      (pin) => pin !== resultPin
    );

    const refOutArguments: string[] = [];

    for (const pin of refOutPins) {
      const tempName = createCallTemp(pin, ctx);

      refOutArguments.push(tempName);

      ctx.temps.set(
        tempKey(node.id, pin.id),
        tempName
      );
    }

    const callArguments = [
      ...inputArguments,
      ...refOutArguments
    ].join(', ');

    if (resultPin) {
      const resultName = createCallTemp(
        resultPin,
        ctx,
        `${node.title}(${callArguments})`
      );

      ctx.temps.set(
        tempKey(node.id, resultPin.id),
        resultName
      );
    } else {
      ctx.lines.push(
        `${ctx.indent}${node.title}(${callArguments});`
      );
    }

    return;
  }

  // ------------------------------------------------------------------------
  // USER FUNCTION CALL
  //
  // Layout:
  // In
  // Input arguments...
  // Then
  // Return value
  // Ref/out parameters...
  // ------------------------------------------------------------------------

  const returnPin = outputPins[0];

  const refOutPins = outputPins.slice(1);

  const refOutArguments: string[] = [];

  for (const pin of refOutPins) {
    const tempName = createCallTemp(pin, ctx);

    refOutArguments.push(tempName);

    ctx.temps.set(
      tempKey(node.id, pin.id),
      tempName
    );
  }

  const callArguments = [
    ...inputArguments,
    ...refOutArguments
  ].join(', ');

  if (returnPin) {
    const resultName = createCallTemp(
      returnPin,
      ctx,
      `${node.title}(${callArguments})`
    );

    ctx.temps.set(
      tempKey(node.id, returnPin.id),
      resultName
    );
  } else {
    ctx.lines.push(
      `${ctx.indent}${node.title}(${callArguments});`
    );
  }
}

function exprFromOutput(
  g: Graph,
  node: GraphNode,
  pin: Pin | undefined,
  pinDefaults: Record<string, string>,
  ctx: EmitCtx
): string {
  if (!pin) {
    throw new Error(
      `Codegen: отсутствует выходной пин узла "${node.title}".`
    );
  }

  const key = tempKey(node.id, pin.id);

  const cached = ctx.temps.get(key);

  if (cached) {
    return cached;
  }

  const resolvingKey = `resolving:${key}`;

  if (ctx.temps.has(resolvingKey)) {
    throw new Error(
      `Обнаружена циклическая зависимость Data Flow: ` +
      `node=${node.id}, pin=${pin.name}.`
    );
  }

  ctx.temps.set(resolvingKey, '1');

  try {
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
        const source = resolveInput(
          g,
          node,
          node.kind === 'break_vector' ? 'Vector' : 'Vector2D',
          pinDefaults,
          ctx
        );

        if (pin.name === 'X') {
          return `${source}[0]`;
        }

        if (pin.name === 'Y') {
          return `${source}[1]`;
        }

        if (pin.name === 'Z') {
          return `${source}[2]`;
        }

        throw new Error(
          `Неизвестный выходной пин ${pin.name} узла ${node.kind}.`
        );
      }

      case 'get_name':
      case 'call': {
        ensureCallEmitted(g, node, pinDefaults, ctx);

        const result = ctx.temps.get(key);

        if (!result) {
          throw new Error(
            `Codegen не смог получить результат ${node.title}.${pin.name}.`
          );
        }

        return result;
      }

      default:
        throw new Error(
          `Не реализована генерация Data output для узла "${node.kind}".`
        );
    }
  } finally {
    ctx.temps.delete(resolvingKey);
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

const EXEC_CODEGEN_NODE_KINDS = new Set([
  'branch',
  'sequence',
  'print',
  'send_message',
  'set_pos',
  'var_set',
  'call',
  'get_name',
  'return'
]);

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
    emitReturn(
      g,
      node,
      pinDefaults,
      ctx,
      isEvent
    );

    return;
  }

	// Ensure pure side of call nodes still emit if on exec chain
	if (node.kind === 'call' || node.kind === 'get_name') {
		ensureCallEmitted(g, node, pinDefaults, ctx);
	}

  if (!EXEC_CODEGEN_NODE_KINDS.has(node.kind)) {
    throw new Error(
      `Pawn Codegen: отсутствует Execution lowering для узла "${node.kind}".`
    );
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

const PAWN_RESERVED_IDENTIFIERS = new Set([
  'and',
  'assert',
  'break',
  'case',
  'char',
  'const',
  'continue',
  'default',
  'defined',
  'do',
  'else',
  'enum',
  'exit',
  'for',
  'forward',
  'goto',
  'if',
  'ifnot',
  'include',
  'native',
  'new',
  'not',
  'operator',
  'or',
  'public',
  'return',
  'sizeof',
  'sleep',
  'state',
  'static',
  'stock',
  'switch',
  'tagof',
  'while',
  'xor'
]);

/**
 * Повторяет контракт Rust validate_pawn_identifier().
 */
function validatePawnIdentifier(identifier: string): void {
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(identifier)) {
    throw new Error(
      `Pawn Codegen: недопустимый Pawn identifier: ${identifier}`
    );
  }

  if (PAWN_RESERVED_IDENTIFIERS.has(identifier.toLowerCase())) {
    throw new Error(
      `Pawn Codegen: имя "${identifier}" является зарезервированным словом Pawn.`
    );
  }
}

function pawnTag(type: PinType): string {
  if (type === 'boolean') return 'bool:';
  if (type === 'float') return 'Float:';
  return '';
}

/**
 * Формирует Pawn parameter declaration.
 *
 * Pawn arrays:
 * - string[] — без дополнительного &
 * - Float:vector[3] — без дополнительного &
 * - Float:vector2d[2] — без дополнительного &
 *
 * Scalar ref/out:
 * - &value
 * - &bool:enabled
 * - &Float:amount
 */
function paramDecl(p: Pin, asRef = false): string {
  validatePawnIdentifier(p.name);

  switch (p.type) {
    case 'string':
      return `${p.name}[]`;

    case 'vector':
      return `Float:${p.name}[3]`;

    case 'vector2d':
      return `Float:${p.name}[2]`;

    case 'integer':
    case 'boolean':
    case 'float': {
      const ref = asRef ? '&' : '';
      return `${ref}${pawnTag(p.type)}${p.name}`;
    }

    case 'exec':
      throw new Error(
        `Pawn Codegen: Execution pin "${p.name}" нельзя использовать в Pawn Function ABI.`
      );

    default:
      throw new Error(
        `Pawn Codegen: неизвестный тип параметра "${p.name}".`
      );
  }
}

/**
 * Общий контракт Pawn Function Signature.
 *
 * Соглашение:
 * - inputs — входные параметры;
 * - outputs[0] — scalar return value;
 * - outputs[1..] — ref/out parameters.
 *
 * Массивные return values Pawn запрещены.
 */
export function formatPawnFunctionSignature(
  functionName: string,
  inputs: Pin[],
  outputs: Pin[]
): string {
  validatePawnIdentifier(functionName);

  const params: string[] = [];

  for (const pin of inputs) {
    if (pin.direction !== 'input') {
      throw new Error(
        `Pawn Codegen: входной параметр "${pin.name}" функции "${functionName}" имеет неправильное направление.`
      );
    }

    params.push(paramDecl(pin, false));
  }

  const returnPin = outputs[0];

  let returnTag = '';

  if (returnPin) {
    if (returnPin.direction !== 'output') {
      throw new Error(
        `Pawn Codegen: Return Pin функции "${functionName}" имеет неправильное направление.`
      );
    }

    if (
      returnPin.type === 'exec' ||
      returnPin.type === 'string' ||
      returnPin.type === 'vector' ||
      returnPin.type === 'vector2d'
    ) {
      throw new Error(
        `Pawn Codegen: функция "${functionName}" не может возвращать массивный или Execution тип "${returnPin.type}". Используй ref/out.`
      );
    }

    validatePawnIdentifier(returnPin.name);

    returnTag = pawnTag(returnPin.type);
  }

  for (const pin of outputs.slice(1)) {
    if (pin.direction !== 'output') {
      throw new Error(
        `Pawn Codegen: ref/out параметр "${pin.name}" функции "${functionName}" имеет неправильное направление.`
      );
    }

    params.push(paramDecl(pin, true));
  }

  return `stock ${returnTag}${functionName}(${params.join(', ')})`;
}

function pawnVarDecl(
  v: Pick<GraphVariable, 'name' | 'type' | 'defaultValue'>
): string {
  validatePawnIdentifier(v.name);

  const def = v.defaultValue ?? defaultValueFor(v.type);

  if (v.type === 'exec') {
    throw new Error(
      `Pawn Codegen: переменная "${v.name}" не может иметь тип Execution.`
    );
  }

  const initializer = formatPawnLiteral(v.type, def);

  switch (v.type) {
    case 'string':
      return `new ${v.name}[${PAWN_STRING_CAPACITY}] = ${initializer};`;

    case 'vector':
      return `new Float:${v.name}[3] = ${initializer};`;

    case 'vector2d':
      return `new Float:${v.name}[2] = ${initializer};`;

    case 'float':
      return `new Float:${v.name} = ${initializer};`;

    case 'boolean':
      return `new bool:${v.name} = ${initializer};`;

    case 'integer':
      return `new ${v.name} = ${initializer};`;

    default:
      throw new Error(
        `Pawn Codegen: неизвестный тип переменной "${v.name}".`
      );
  }
}

/**
 * Публичная точка проверки Pawn Variable Declaration.
 * Используется общими Rust / TypeScript parity tests.
 */
export function formatPawnVariableDeclaration(
  variable: Pick<GraphVariable, 'name' | 'type' | 'defaultValue'>
): string {
  return pawnVarDecl(variable);
}

function generateFunction(
  fn: GraphFunction,
  pinDefaults: Record<string, string>
): string[] {
  const g: Graph = {
    nodes: fn.nodes,
    connections: fn.connections
  };

  const signature = formatPawnFunctionSignature(
    fn.name,
    fn.inputs,
    fn.outputs
  );

  const retOut = fn.outputs[0];

  const lines: string[] = [];

  lines.push(signature);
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
        emitNode(g, t, pinDefaults, ctx, new Set());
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

function assertVisualCodegenContracts(project: VisualProject): void {
  const graphs = [
    project.eventGraph,
    ...project.functions
  ];

  const nodes = graphs.flatMap((graph) => graph.nodes);

  // ------------------------------------------------------------------------
  // DELAY
  // ------------------------------------------------------------------------

  const delayNode = nodes.find(
    (node) => node.kind === 'delay'
  );

  if (delayNode) {
    throw new Error(
      `Pawn Codegen: Delay node "${delayNode.id}" пока не поддерживается. ` +
      `Асинхронная реализация через SetTimerEx ещё не подключена.`
    );
  }

  // ------------------------------------------------------------------------
  // PAWN FUNCTION RETURN ABI
  //
  // Pawn не возвращает массивы обычным return.
  // Строки и векторы должны использовать ref/out.
  // ------------------------------------------------------------------------

  for (const fn of project.functions) {
    const returnPin = fn.outputs.find(
      (pin) => pin.type !== 'exec'
    );

    if (
      returnPin &&
      ['string', 'vector', 'vector2d'].includes(returnPin.type)
    ) {
      throw new Error(
        `Pawn Codegen: функция "${fn.name}" не может возвращать ` +
        `массивный тип "${returnPin.type}". Используй ref/out-параметр.`
      );
    }
  }

  // ------------------------------------------------------------------------
  // NATIVE RETURN ABI
  // ------------------------------------------------------------------------

  for (const node of nodes) {
    if (
      node.kind !== 'call' ||
      node.subtitle !== 'native'
    ) {
      continue;
    }

    const resultPin = node.pins.find(
      (pin) =>
        pin.direction === 'output' &&
        (pin.name === 'ReturnValue' || pin.name === 'Success')
    );

    if (
      resultPin &&
      ['string', 'vector', 'vector2d'].includes(resultPin.type)
    ) {
      throw new Error(
        `Pawn Codegen: native call "${node.title}" содержит ` +
        `недопустимый массивный return type "${resultPin.type}".`
      );
    }
  }

  // ------------------------------------------------------------------------
  // EVENT MAP
  // ------------------------------------------------------------------------

  for (const node of project.eventGraph.nodes) {
    if (
      node.kind.startsWith('event_') &&
      !EVENT_MAP[node.kind]
    ) {
      throw new Error(
        `Pawn Codegen: событие "${node.kind}" не имеет EVENT_MAP contract.`
      );
    }
  }
}

export function generatePawnCode(
  project: VisualProject,
  pinDefaults: Record<string, string> = {}
): string {
  assertVisualCodegenContracts(project);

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
