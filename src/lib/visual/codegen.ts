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
      candidate.name.toLowerCase() === pinName.toLowerCase()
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

  // ========================================================================
  // GET PLAYER NAME
  // ========================================================================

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
      (pin) =>
        pin.direction === 'output' &&
        pin.name.toLowerCase() === 'name'
    );

    if (!namePin || namePin.type !== 'string') {
      throw new Error(
        `Pawn Codegen: GetPlayerName node "${node.id}" должен иметь String Output Name.`
      );
    }

    ctx.temps.set(
      tempKey(node.id, namePin.id),
      bufferName
    );

    return;
  }

  if (node.kind !== 'call') {
    return;
  }

  validatePawnIdentifier(node.title);

  // ========================================================================
  // INPUT / OUTPUT PINS
  // ========================================================================

  const inputPins = node.pins.filter(
    (pin) =>
      pin.direction === 'input' &&
      pin.type !== 'exec'
  );

  const outputPins = node.pins.filter(
    (pin) =>
      pin.direction === 'output' &&
      pin.type !== 'exec'
  );

  // Сохраняем исходный порядок Input Pins.
  const inputArguments = inputPins.map((pin) =>
    resolveInput(
      g,
      node,
      pin.name,
      pinDefaults,
      ctx
    )
  );

  // ========================================================================
  // NATIVE CALL
  // ========================================================================

  if (node.subtitle === 'native') {
    const resultPins = outputPins.filter((pin) => {
      const name = pin.name.toLowerCase();

      return (
        name === 'returnvalue' ||
        name === 'success'
      );
    });

    if (resultPins.length > 1) {
      throw new Error(
        `Pawn Codegen: Native call "${node.title}" содержит несколько ReturnValue/Success Pins.`
      );
    }

    const resultPin = resultPins[0];

    if (
      resultPin &&
      outputPins[outputPins.length - 1] !== resultPin
    ) {
      throw new Error(
        `Pawn Codegen: Native call "${node.title}" должен размещать Success/ReturnValue последним Output Pin.`
      );
    }

    if (
      resultPin &&
      ['string', 'vector', 'vector2d'].includes(resultPin.type)
    ) {
      throw new Error(
        `Pawn Codegen: Native call "${node.title}" не может возвращать массивный тип "${resultPin.type}".`
      );
    }

    // Сначала ref/out buffers.
    const refOutArguments: string[] = [];

    for (const pin of outputPins) {
      if (pin === resultPin) {
        continue;
      }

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

    // Затем scalar ReturnValue / Success.
    if (resultPin) {
      const resultName = createCallTemp(
        resultPin,
        ctx
      );

      ctx.temps.set(
        tempKey(node.id, resultPin.id),
        resultName
      );

      ctx.lines.push(
        `${ctx.indent}${resultName} = ${node.title}(${callArguments});`
      );
    } else {
      ctx.lines.push(
        `${ctx.indent}${node.title}(${callArguments});`
      );
    }

    return;
  }

  // ========================================================================
  // USER FUNCTION CALL
  // ========================================================================

  const returnPin = outputPins[0];

  const refOutPins = outputPins.slice(1);

  // Сначала ref/out buffers.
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

  // Затем scalar return.
  if (returnPin) {
    const resultName = createCallTemp(
      returnPin,
      ctx
    );

    ctx.temps.set(
      tempKey(node.id, returnPin.id),
      resultName
    );

    ctx.lines.push(
      `${ctx.indent}${resultName} = ${node.title}(${callArguments});`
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

      case 'make_vector': {
        if (pin.type !== 'vector') {
          throw new Error(
            `Pawn Codegen: MakeVector node "${node.id}" должен иметь Vector Output.`
          );
        }

        const components = [
          resolveInput(g, node, 'X', pinDefaults, ctx),
          resolveInput(g, node, 'Y', pinDefaults, ctx),
          resolveInput(g, node, 'Z', pinDefaults, ctx)
        ];

        const tempName = createCallTemp(pin, ctx);

        ctx.temps.set(key, tempName);

        for (let index = 0; index < components.length; index++) {
          ctx.lines.push(
            `${ctx.indent}${tempName}[${index}] = ${components[index]};`
          );
        }

        return tempName;
      }

      case 'make_vector2d': {
        if (pin.type !== 'vector2d') {
          throw new Error(
            `Pawn Codegen: MakeVector2D node "${node.id}" должен иметь Vector2D Output.`
          );
        }

        const components = [
          resolveInput(g, node, 'X', pinDefaults, ctx),
          resolveInput(g, node, 'Y', pinDefaults, ctx)
        ];

        const tempName = createCallTemp(pin, ctx);

        ctx.temps.set(key, tempName);

        for (let index = 0; index < components.length; index++) {
          ctx.lines.push(
            `${ctx.indent}${tempName}[${index}] = ${components[index]};`
          );
        }

        return tempName;
      }

      case 'break_vector':
      case 'break_vector2d': {
        const source = resolveInput(
          g,
          node,
          node.kind === 'break_vector' ? 'Vector' : 'Vector2D',
          pinDefaults,
          ctx
        );

        if (pin.name.toLowerCase() === 'x') {
          return `${source}[0]`;
        }

        if (pin.name.toLowerCase() === 'y') {
          return `${source}[1]`;
        }

        if (pin.name.toLowerCase() === 'z') {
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

// ============================================================================
// PAWN ARRAY ASSIGNMENTS
// ============================================================================

/**
 * Получает один компонент Pawn Vector.
 *
 * Поддерживает:
 * - literal: {1.0, 2.0, 3.0}
 * - Pawn array: position
 * - временный массив: _visual_tmp_0
 */
function pawnVectorComponent(
  value: string,
  index: number
): string {
  const normalized = value.trim();

  if (!normalized) {
    throw new Error(
      'Pawn Codegen: невозможно получить компонент пустого Vector.'
    );
  }

  if (
    normalized.startsWith('{') &&
    normalized.endsWith('}')
  ) {
    const components = normalized
      .slice(1, -1)
      .split(',')
      .map((component) => component.trim());

    const component = components[index];

    if (!component) {
      throw new Error(
        `Pawn Codegen: Vector Literal не содержит компонент ${index}.`
      );
    }

    return component;
  }

  return `${normalized}[${index}]`;
}

/**
 * Копирует Pawn value в переменную или ref/out parameter.
 *
 * Pawn не поддерживает обычное присваивание массивов через "=".
 */
function emitPawnAssignment(
  ctx: EmitCtx,
  destination: string,
  type: PinType,
  value: string
): void {
  validatePawnIdentifier(destination);

  switch (type) {
    case 'string':
      ctx.lines.push(
        `${ctx.indent}format(${destination}, sizeof ${destination}, "%s", ${value});`
      );
      return;

    case 'vector':
    case 'vector2d': {
      const componentCount = type === 'vector' ? 3 : 2;

      for (let index = 0; index < componentCount; index++) {
        const component = pawnVectorComponent(
          value,
          index
        );

        ctx.lines.push(
          `${ctx.indent}${destination}[${index}] = ${component};`
        );
      }

      return;
    }

    case 'exec':
      throw new Error(
        'Pawn Codegen: нельзя присвоить значение Execution-типа.'
      );

    case 'integer':
    case 'boolean':
    case 'float':
      ctx.lines.push(
        `${ctx.indent}${destination} = ${value};`
      );
      return;

    default:
      throw new Error(
        `Pawn Codegen: неизвестный тип присваивания "${type}".`
      );
  }
}

// ============================================================================
// EXECUTION FLOW ANALYSIS
// ============================================================================

/**
 * Проверяет достижимость завершения функции без Return.
 *
 * Семантика совпадает с Rust PawnFunctionModuleEmitter:
 * - Return -> нет fallthrough;
 * - Branch -> fallthrough, если хотя бы один путь достигает Exit;
 * - Sequence -> fallthrough, если все последовательные пути могут завершиться;
 * - обычная операция -> fallthrough, если нет следующего узла
 *   или следующий узел может завершиться.
 */
function canReachFallthrough(
  g: Graph,
  nodeId: string,
  activePath = new Set<string>()
): boolean {
  const node = findNode(g, nodeId);

  if (!node) {
    throw new Error(
      `Pawn Codegen: Control Flow ссылается на отсутствующий Node "${nodeId}".`
    );
  }

  if (node.kind === 'return') {
    return false;
  }

  if (activePath.has(nodeId)) {
    // Циклы дополнительно отклоняются отдельной проверкой.
    return false;
  }

  activePath.add(nodeId);

  try {
    if (node.kind === 'branch') {
      const trueTargets = execTargets(g, nodeId, 'True');
      const falseTargets = execTargets(g, nodeId, 'False');

      const trueFallsThrough =
        trueTargets.length === 0 ||
        trueTargets.some((target) =>
          canReachFallthrough(g, target, activePath)
        );

      const falseFallsThrough =
        falseTargets.length === 0 ||
        falseTargets.some((target) =>
          canReachFallthrough(g, target, activePath)
        );

      return trueFallsThrough || falseFallsThrough;
    }

    if (node.kind === 'sequence') {
      const targets = [
        'Then 0',
        'Then 1',
        'Then 2',
        'Then 3'
      ].flatMap((pinName) =>
        execTargets(g, nodeId, pinName)
      );

      return targets.every((target) =>
        canReachFallthrough(g, target, activePath)
      );
    }

    const targets = execTargets(g, nodeId);

    if (targets.length === 0) {
      return true;
    }

    return targets.some((target) =>
      canReachFallthrough(g, target, activePath)
    );
  } finally {
    activePath.delete(nodeId);
  }
}

/**
 * Запрещает Execution Flow циклы.
 *
 * Проверяются также изолированные компоненты графа,
 * а не только цепочки, достижимые из Event/Function Entry.
 */
function assertAcyclicExecutionFlow(
  g: Graph,
  graphId: string
): void {
  const outgoing = new Map<string, string[]>();

  for (const connection of g.connections) {
    const sourceNode = findNode(g, connection.fromNode);
    const targetNode = findNode(g, connection.toNode);

    if (!sourceNode || !targetNode) {
      continue;
    }

    const sourcePin = pinById(
      sourceNode,
      connection.fromPin
    );

    const targetPin = pinById(
      targetNode,
      connection.toPin
    );

    if (
      sourcePin?.direction !== 'output' ||
      sourcePin.type !== 'exec' ||
      targetPin?.direction !== 'input' ||
      targetPin.type !== 'exec'
    ) {
      continue;
    }

    const targets = outgoing.get(sourceNode.id) ?? [];

    targets.push(targetNode.id);
    outgoing.set(sourceNode.id, targets);
  }

  const active = new Set<string>();
  const completed = new Set<string>();

  function visit(nodeId: string): void {
    if (active.has(nodeId)) {
      throw new Error(
        `Pawn Codegen: обнаружен циклический Execution Flow: graph=${graphId}, node=${nodeId}.`
      );
    }

    if (completed.has(nodeId)) {
      return;
    }

    active.add(nodeId);

    for (const target of outgoing.get(nodeId) ?? []) {
      visit(target);
    }

    active.delete(nodeId);
    completed.add(nodeId);
  }

  for (const node of g.nodes) {
    visit(node.id);
  }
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
      const dataPin = node.pins.find(
        (pin) =>
          pin.direction === 'input' &&
          pin.type !== 'exec'
      );

      const name = node.subtitle || dataPin?.name || 'var';

      validatePawnIdentifier(name);

      const value = dataPin
        ? resolveInput(g, node, dataPin.name, pinDefaults, ctx)
        : '0';

      if (dataPin) {
        emitPawnAssignment(
          ctx,
          name,
          dataPin.type,
          value
        );
      } else {
        ctx.lines.push(
          `${ctx.indent}${name} = ${value};`
        );
      }

      for (const target of execTargets(g, nodeId)) {
        emitNode(
          g,
          target,
          pinDefaults,
          ctx,
          visited,
          stopAtReturn,
          isEvent
        );
      }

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
  isEvent = false
) {
  const dataInputs = retNode.pins.filter(
    (pin) =>
      pin.direction === 'input' &&
      pin.type !== 'exec'
  );

  if (dataInputs.length === 0) {
    ctx.lines.push(
      `${ctx.indent}${isEvent ? 'return 1;' : 'return;'}`
    );

    return;
  }

  const returnPin = dataInputs[0];

  // Сначала записываем ref/out параметры.
  for (let index = 1; index < dataInputs.length; index++) {
    const pin = dataInputs[index];

    const value = resolveInput(
      g,
      retNode,
      pin.name,
      pinDefaults,
      ctx
    );

    emitPawnAssignment(
      ctx,
      pin.name,
      pin.type,
      value
    );
  }

  // Затем обычный scalar return.
  const returnValue = resolveInput(
    g,
    retNode,
    returnPin.name,
    pinDefaults,
    ctx
  );

  ctx.lines.push(
    `${ctx.indent}return ${returnValue};`
  );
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

  const returnPin = fn.outputs[0];

  const lines: string[] = [];

  lines.push(signature);
  lines.push('{');

  // ------------------------------------------------------------------------
  // LOCAL VARIABLES
  // ------------------------------------------------------------------------

  for (const variable of fn.localVariables) {
    lines.push(
      `    ${pawnVarDecl(variable)}`
    );
  }

  if (fn.localVariables.length > 0) {
    lines.push('');
  }

  // ------------------------------------------------------------------------
  // FUNCTION ENTRY
  // ------------------------------------------------------------------------

  const entryNodes = fn.nodes.filter(
    (node) => node.kind === 'entry'
  );

  if (entryNodes.length !== 1) {
    throw new Error(
      `Pawn Codegen: функция "${fn.name}" должна иметь ровно один Entry Node. Найдено: ${entryNodes.length}.`
    );
  }

  const entry = entryNodes[0];

  const ctx: EmitCtx = {
    lines,
    indent: '    ',
    temps: new Map(),
    tempCount: 0
  };

  for (const target of execTargets(g, entry.id)) {
    const node = findNode(g, target);

    if (node?.kind === 'return') {
      emitReturn(
        g,
        node,
        pinDefaults,
        ctx
      );
    } else {
      emitNode(
        g,
        target,
        pinDefaults,
        ctx,
        new Set()
      );
    }
  }

  // ------------------------------------------------------------------------
  // CFG FALLTHROUGH
  // ------------------------------------------------------------------------

  const entryTargets = execTargets(g, entry.id);

  const canFallThrough =
    entryTargets.length === 0 ||
    entryTargets.some((target) =>
      canReachFallthrough(g, target)
    );

  if (canFallThrough) {
    if (returnPin) {
      lines.push(
        `    return ${literal(returnPin.type)};`
      );
    } else {
      lines.push('    return;');
    }
  }

  lines.push('}');

  return lines;
}

// ============================================================================
// SA-MP EVENT CALLBACK CONTRACTS
// ============================================================================

type EventParameterContract = {
  name: string;
  type: PinType;
};

type EventCallbackContract = {
  sig: string;
  defaultReturn: '0' | '1';
  parameters: readonly EventParameterContract[];
};

const EVENT_MAP: Record<string, EventCallbackContract> = {
  event_init: {
    sig: 'public OnGameModeInit()',
    defaultReturn: '1',
    parameters: []
  },

  event_exit: {
    sig: 'public OnGameModeExit()',
    defaultReturn: '1',
    parameters: []
  },

  event_request_class: {
    sig: 'public OnPlayerRequestClass(playerid, classid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'classid', type: 'integer' }
    ]
  },

  event_connect: {
    sig: 'public OnPlayerConnect(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_disconnect: {
    sig: 'public OnPlayerDisconnect(playerid, reason)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'reason', type: 'integer' }
    ]
  },

  event_spawn: {
    sig: 'public OnPlayerSpawn(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_death: {
    sig: 'public OnPlayerDeath(playerid, killerid, reason)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'killerid', type: 'integer' },
      { name: 'reason', type: 'integer' }
    ]
  },

  event_text: {
    sig: 'public OnPlayerText(playerid, text[])',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'text', type: 'string' }
    ]
  },

  event_command: {
    sig: 'public OnPlayerCommandText(playerid, cmdtext[])',
    defaultReturn: '0',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'cmdtext', type: 'string' }
    ]
  },

  event_state: {
    sig: 'public OnPlayerStateChange(playerid, newstate, oldstate)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'newstate', type: 'integer' },
      { name: 'oldstate', type: 'integer' }
    ]
  },

  event_enter_vehicle: {
    sig: 'public OnPlayerEnterVehicle(playerid, vehicleid, ispassenger)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'vehicleid', type: 'integer' },
      { name: 'ispassenger', type: 'boolean' }
    ]
  },

  event_dialog: {
    sig: 'public OnDialogResponse(playerid, dialogid, response, listitem, inputtext[])',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'dialogid', type: 'integer' },
      { name: 'response', type: 'boolean' },
      { name: 'listitem', type: 'integer' },
      { name: 'inputtext', type: 'string' }
    ]
  },

  event_key: {
    sig: 'public OnPlayerKeyStateChange(playerid, newkeys, oldkeys)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'newkeys', type: 'integer' },
      { name: 'oldkeys', type: 'integer' }
    ]
  },

  event_update: {
    sig: 'public OnPlayerUpdate(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_vehicle_spawn: {
    sig: 'public OnVehicleSpawn(vehicleid)',
    defaultReturn: '1',
    parameters: [
      { name: 'vehicleid', type: 'integer' }
    ]
  },

  event_vehicle_death: {
    sig: 'public OnVehicleDeath(vehicleid, killerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'vehicleid', type: 'integer' },
      { name: 'killerid', type: 'integer' }
    ]
  },

  event_exit_vehicle: {
    sig: 'public OnPlayerExitVehicle(playerid, vehicleid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'vehicleid', type: 'integer' }
    ]
  },

  event_checkpoint: {
    sig: 'public OnPlayerEnterCheckpoint(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_leave_cp: {
    sig: 'public OnPlayerLeaveCheckpoint(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_rcon: {
    sig: 'public OnRconCommand(cmd[])',
    defaultReturn: '1',
    parameters: [
      { name: 'cmd', type: 'string' }
    ]
  },

  event_request_spawn: {
    sig: 'public OnPlayerRequestSpawn(playerid)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' }
    ]
  },

  event_click_player: {
    sig: 'public OnPlayerClickPlayer(playerid, clickedplayerid, source)',
    defaultReturn: '1',
    parameters: [
      { name: 'playerid', type: 'integer' },
      { name: 'clickedplayerid', type: 'integer' },
      { name: 'source', type: 'integer' }
    ]
  }
};

/**
 * Публичное представление Event ABI.
 *
 * Используется parity tests и инструментами редактора.
 */
export function getPawnEventContract(kind: string):
  | {
      signature: string;
      defaultReturn: string;
      parameters: EventParameterContract[];
    }
  | undefined {
  const contract = EVENT_MAP[kind];

  if (!contract) {
    return undefined;
  }

  return {
    signature: contract.sig,
    defaultReturn: contract.defaultReturn,
    parameters: contract.parameters.map((parameter) => ({
      ...parameter
    }))
  };
}

/**
 * Проверяет конкретный контракт Node Pin.
 */
function assertGraphPin(
  node: GraphNode,
  direction: Pin['direction'],
  name: string,
  type: PinType
): void {
  const pins = node.pins.filter(
    (pin) =>
      pin.direction === direction &&
      pin.name.toLowerCase() === name.toLowerCase()
  );

  if (
    pins.length !== 1 ||
    pins[0].type !== type
  ) {
    throw new Error(
      `Pawn Codegen: Node "${node.id}" (${node.kind}) ` +
      `должен иметь один ${direction} Pin ${name}:${type}.`
    );
  }
}

function assertVisualCodegenContracts(project: VisualProject): void {
  const graphs = [
    {
      id: 'eventGraph',
      graph: project.eventGraph
    },
    ...project.functions.map((fn) => ({
      id: `function:${fn.id}`,
      graph: fn
    }))
  ];

  const nodes = graphs.flatMap(
    ({ graph }) => graph.nodes
  );

  // ========================================================================
  // EXECUTION FLOW CYCLES
  // ========================================================================

  for (const { id, graph } of graphs) {
    assertAcyclicExecutionFlow(graph, id);
  }

  // ========================================================================
  // UNSUPPORTED DELAY
  // ========================================================================

  const delayNode = nodes.find(
    (node) => node.kind === 'delay'
  );

  if (delayNode) {
    throw new Error(
      `Pawn Codegen: Delay node "${delayNode.id}" пока не поддерживается. ` +
      'Асинхронная реализация через SetTimerEx ещё не подключена.'
    );
  }

  // ========================================================================
  // FUNCTION ABI / ENTRY / RETURN
  // ========================================================================

  for (const fn of project.functions) {
    // Проверяем Pawn Function Signature.
    formatPawnFunctionSignature(
      fn.name,
      fn.inputs,
      fn.outputs
    );

    const entries = fn.nodes.filter(
      (node) => node.kind === 'entry'
    );

    if (entries.length !== 1) {
      throw new Error(
        `Pawn Codegen: функция "${fn.name}" должна иметь ровно один Entry Node. Найдено: ${entries.length}.`
      );
    }

    const entryDataOutputs = entries[0].pins.filter(
      (pin) =>
        pin.direction === 'output' &&
        pin.type !== 'exec'
    );

    if (entryDataOutputs.length !== fn.inputs.length) {
      throw new Error(
        `Pawn Codegen: Function Entry "${fn.name}" имеет неправильное количество параметров.`
      );
    }

    for (let index = 0; index < fn.inputs.length; index++) {
      const actual = entryDataOutputs[index];
      const expected = fn.inputs[index];

      if (
        actual.name.toLowerCase() !== expected.name.toLowerCase() ||
        actual.type !== expected.type
      ) {
        throw new Error(
          `Pawn Codegen: Function Entry "${fn.name}" не совпадает с ABI параметром "${expected.name}".`
        );
      }
    }

    // Каждый Return Node обязан соответствовать Function Outputs:
    // outputs[0] — scalar return, outputs[1..] — ref/out.
    for (const node of fn.nodes) {
      if (node.kind !== 'return') {
        continue;
      }

      const dataInputs = node.pins.filter(
        (pin) =>
          pin.direction === 'input' &&
          pin.type !== 'exec'
      );

      if (dataInputs.length !== fn.outputs.length) {
        throw new Error(
          `Pawn Codegen: Return Node "${node.id}" функции "${fn.name}" ` +
          `имеет ${dataInputs.length} Data Inputs, ожидалось ${fn.outputs.length}.`
        );
      }

      for (let index = 0; index < fn.outputs.length; index++) {
        const actual = dataInputs[index];
        const expected = fn.outputs[index];

        if (
          actual.name.toLowerCase() !== expected.name.toLowerCase() ||
          actual.type !== expected.type
        ) {
          throw new Error(
            `Pawn Codegen: Return Node "${node.id}" не соответствует ` +
            `Function Output "${expected.name}".`
          );
        }
      }
    }

    // Проверяем Local Variables до начала генерации тела.
    for (const variable of fn.localVariables) {
      pawnVarDecl(variable);
    }
  }

  // ========================================================================
  // NATIVE / USER FUNCTION CALL ABI
  // ========================================================================

  for (const node of nodes) {
    if (node.kind !== 'call') {
      continue;
    }

    validatePawnIdentifier(node.title);

    const inputPins = node.pins.filter(
      (pin) =>
        pin.direction === 'input' &&
        pin.type !== 'exec'
    );

    const outputPins = node.pins.filter(
      (pin) =>
        pin.direction === 'output' &&
        pin.type !== 'exec'
    );

    // ----------------------------------------------------------------------
    // NATIVE CALL
    // ----------------------------------------------------------------------

    if (node.subtitle === 'native') {
      const resultPins = outputPins.filter((pin) => {
        const name = pin.name.toLowerCase();

        return (
          name === 'returnvalue' ||
          name === 'success'
        );
      });

      if (resultPins.length > 1) {
        throw new Error(
          `Pawn Codegen: Native call "${node.title}" содержит несколько ReturnValue/Success Pins.`
        );
      }

      const resultPin = resultPins[0];

      if (
        resultPin &&
        outputPins[outputPins.length - 1] !== resultPin
      ) {
        throw new Error(
          `Pawn Codegen: Native call "${node.title}" должен размещать Success/ReturnValue последним Output Pin.`
        );
      }

      if (
        resultPin &&
        ['string', 'vector', 'vector2d'].includes(resultPin.type)
      ) {
        throw new Error(
          `Pawn Codegen: Native call "${node.title}" содержит недопустимый массивный ReturnValue.`
        );
      }

      continue;
    }

    // ----------------------------------------------------------------------
    // USER FUNCTION CALL
    // ----------------------------------------------------------------------

    const functionId = node.functionId;

    if (!functionId) {
      throw new Error(
        `Pawn Codegen: FunctionCall "${node.id}" не содержит Function ID.`
      );
    }

    const fn = project.functions.find(
      (candidate) => candidate.id === functionId
    );

    if (!fn) {
      throw new Error(
        `Pawn Codegen: FunctionCall "${node.id}" ссылается на отсутствующую функцию "${functionId}".`
      );
    }

    if (node.title !== fn.name) {
      throw new Error(
        `Pawn Codegen: FunctionCall "${node.id}" имеет устаревшее имя "${node.title}", ожидалось "${fn.name}".`
      );
    }

    if (inputPins.length !== fn.inputs.length) {
      throw new Error(
        `Pawn Codegen: FunctionCall "${fn.name}" имеет неправильное количество Input Pins.`
      );
    }

    if (outputPins.length !== fn.outputs.length) {
      throw new Error(
        `Pawn Codegen: FunctionCall "${fn.name}" имеет неправильное количество Output Pins.`
      );
    }

    for (let index = 0; index < fn.inputs.length; index++) {
      const actual = inputPins[index];
      const expected = fn.inputs[index];

      if (
        actual.name.toLowerCase() !== expected.name.toLowerCase() ||
        actual.type !== expected.type
      ) {
        throw new Error(
          `Pawn Codegen: FunctionCall "${fn.name}" Input ABI не совпадает с параметром "${expected.name}".`
        );
      }
    }

    for (let index = 0; index < fn.outputs.length; index++) {
      const actual = outputPins[index];
      const expected = fn.outputs[index];

      if (
        actual.name.toLowerCase() !== expected.name.toLowerCase() ||
        actual.type !== expected.type
      ) {
        throw new Error(
          `Pawn Codegen: FunctionCall "${fn.name}" Output ABI не совпадает с параметром "${expected.name}".`
        );
      }
    }
  }

  // ========================================================================
  // GET PLAYER NAME
  // ========================================================================

  for (const node of nodes) {
    if (node.kind !== 'get_name') {
      continue;
    }

    const inputs = node.pins.filter(
      (pin) =>
        pin.direction === 'input' &&
        pin.type !== 'exec'
    );

    const outputs = node.pins.filter(
      (pin) =>
        pin.direction === 'output' &&
        pin.type !== 'exec'
    );

    if (
      inputs.length !== 1 ||
      inputs[0].name.toLowerCase() !== 'playerid' ||
      inputs[0].type !== 'integer'
    ) {
      throw new Error(
        `Pawn Codegen: GetPlayerName "${node.id}" должен иметь Integer Input playerid.`
      );
    }

    if (
      outputs.length !== 1 ||
      outputs[0].name.toLowerCase() !== 'name' ||
      outputs[0].type !== 'string'
    ) {
      throw new Error(
        `Pawn Codegen: GetPlayerName "${node.id}" должен иметь String Output Name.`
      );
    }
  }

  // ========================================================================
  // EXPRESSION / DATA FLOW CONTRACTS
  // ========================================================================

  const binaryContracts: Record<
    string,
    {
      inputType: PinType;
      outputType: PinType;
    }
  > = {
    add_int: {
      inputType: 'integer',
      outputType: 'integer'
    },
    sub_int: {
      inputType: 'integer',
      outputType: 'integer'
    },
    mul_int: {
      inputType: 'integer',
      outputType: 'integer'
    },
    div_int: {
      inputType: 'integer',
      outputType: 'integer'
    },
    add_float: {
      inputType: 'float',
      outputType: 'float'
    },
    eq_int: {
      inputType: 'integer',
      outputType: 'boolean'
    },
    neq_int: {
      inputType: 'integer',
      outputType: 'boolean'
    },
    lt_int: {
      inputType: 'integer',
      outputType: 'boolean'
    },
    lte_int: {
      inputType: 'integer',
      outputType: 'boolean'
    },
    gt_int: {
      inputType: 'integer',
      outputType: 'boolean'
    },
    gte_int: {
      inputType: 'integer',
      outputType: 'boolean'
    }
  };

  for (const node of nodes) {
    const binary = binaryContracts[node.kind];

    if (binary) {
      assertGraphPin(node, 'input', 'A', binary.inputType);
      assertGraphPin(node, 'input', 'B', binary.inputType);
      assertGraphPin(node, 'output', 'Result', binary.outputType);
    }

    switch (node.kind) {
      case 'make_vector':
        assertGraphPin(node, 'input', 'X', 'float');
        assertGraphPin(node, 'input', 'Y', 'float');
        assertGraphPin(node, 'input', 'Z', 'float');
        assertGraphPin(node, 'output', 'Vector', 'vector');
        break;

      case 'break_vector':
        assertGraphPin(node, 'input', 'Vector', 'vector');
        assertGraphPin(node, 'output', 'X', 'float');
        assertGraphPin(node, 'output', 'Y', 'float');
        assertGraphPin(node, 'output', 'Z', 'float');
        break;

      case 'make_vector2d':
        assertGraphPin(node, 'input', 'X', 'float');
        assertGraphPin(node, 'input', 'Y', 'float');
        assertGraphPin(node, 'output', 'Vector2D', 'vector2d');
        break;

      case 'break_vector2d':
        assertGraphPin(node, 'input', 'Vector2D', 'vector2d');
        assertGraphPin(node, 'output', 'X', 'float');
        assertGraphPin(node, 'output', 'Y', 'float');
        break;
    }
  }

  // ========================================================================
  // EVENT CALLBACK ABI
  // ========================================================================

  for (const node of project.eventGraph.nodes) {
    if (!node.kind.startsWith('event_')) {
      continue;
    }

    const contract = EVENT_MAP[node.kind];

    if (!contract) {
      throw new Error(
        `Pawn Codegen: событие "${node.kind}" не имеет EVENT_MAP contract.`
      );
    }

    const execOutputs = node.pins.filter(
      (pin) =>
        pin.direction === 'output' &&
        pin.type === 'exec'
    );

    if (
      execOutputs.length !== 1 ||
      execOutputs[0].name !== 'Then'
    ) {
      throw new Error(
        `Pawn Codegen: Event "${node.kind}" должен иметь ровно один Exec Output Then.`
      );
    }

    const actualParameters = node.pins.filter(
      (pin) =>
        pin.direction === 'output' &&
        pin.type !== 'exec'
    );

    if (actualParameters.length !== contract.parameters.length) {
      throw new Error(
        `Pawn Codegen: Event "${node.kind}" имеет неправильное количество параметров.`
      );
    }

    for (let index = 0; index < contract.parameters.length; index++) {
      const actual = actualParameters[index];
      const expected = contract.parameters[index];

      if (
        actual.name !== expected.name ||
        actual.type !== expected.type
      ) {
        throw new Error(
          `Pawn Codegen: Event "${node.kind}" не соответствует ` +
          `Callback ABI параметру "${expected.name}".`
        );
      }
    }
  }

  // Event Return не имеет пользовательского Data Return ABI.
  for (const node of project.eventGraph.nodes) {
    if (node.kind !== 'return') {
      continue;
    }

    const dataInputs = node.pins.filter(
      (pin) =>
        pin.direction === 'input' &&
        pin.type !== 'exec'
    );

    if (dataInputs.length > 0) {
      throw new Error(
        `Pawn Codegen: Event Return Node "${node.id}" не может содержать Data Inputs.`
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
    lines.push(
      `    return ${meta.defaultReturn};`
    );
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
