import { get } from 'svelte/store';

import type {
  Connection,
  GraphNode,
  GraphVariable,
  Pin,
  PinType,
  VisualProject
} from '../domain/contracts';
import {
  defaultValueFor,
  makeDataPin,
  makeExecPin,
  NODE_LIBRARY,
  uid
} from '../domain/types';
import {
  beginVisualHistoryTransaction,
  endVisualHistoryTransaction,
  project
} from '../state/project';
import {
  currentView,
  selectedNodeIds
} from '../state/editor';
import {
  getActiveGraph,
  updateActiveGraph
} from './graph-context';
import {
  pruneGraphConnections
} from './graph-integrity';
import { selectNodes } from './selection';

export function addNodeFromTemplate(
  kind: string,
  x: number,
  y: number
): string | null {
  const template = NODE_LIBRARY.find(
    (item) => item.kind === kind
  );

  if (!template) {
    return null;
  }

  let pins = template.pins();
  let subtitle = template.subtitle;

  // Сохраняем специальные значения шаблона по стабильным Pin ID.
  // Например, Scale в Make Transform начинается с единичного масштаба.
  const pinValues: Record<string, string> = {};

  for (const pin of pins) {
    const defaultValue = template.defaultPinValues?.[pin.name];

    if (defaultValue !== undefined) {
      pinValues[pin.id] = defaultValue;
    }
  }

  // Return Node получает актуальные Output Parameters функции.
  if (kind === 'return') {
    const currentProject = get(project);
    const view = get(currentView);

    const fn = view !== 'event'
      ? currentProject.functions.find(
          (item) => item.id === view
        )
      : undefined;

    pins = [
      makeExecPin('input', 'In'),

      ...(fn?.outputs.map((output) =>
        makeDataPin(
          'input',
          output.type,
          output.name
        )
      ) ?? [])
    ];

    subtitle = fn?.name;
  }

  const node: GraphNode = {
    id: uid('node'),
    kind: template.kind,
    title: template.title,
    subtitle,
    x,
    y,
    pins,
    pinValues
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
    connections
  }));

  selectNodes(
    new Set([node.id])
  );

  return node.id;
}

// ============================================================================
// CONNECT NODE FROM DRAGGED PIN
// ============================================================================

/**
 * Информация о пине, с которого пользователь начал протягивать соединение.
 */
export interface PinDragOrigin {
  nodeId: string;
  pinId: string;
  pinType: PinType;
  direction: Pin['direction'];
  /** Контейнер исходного значения: ссылки Array/Structure нельзя смешивать со scalar. */
  containerKind?: 'array' | 'structure';
}

function resolveVariablePinContainer(
  currentProject: VisualProject,
  owner: GraphNode,
  pin: Pin
): 'array' | 'structure' | undefined {
  // Element у For Each передаёт одно значение, а не ссылку на Array.
  if (
    (owner.kind === 'array_for_each' || owner.kind === 'array_for_each_with_break') &&
    pin.direction === 'output' &&
    ['element', 'array element'].includes(pin.name.toLowerCase())
  ) {
    return undefined;
  }

  if (pin.containerKind === 'array') return 'array';
  if (pin.containerKind === 'structure') return 'structure';

  if (
    owner.kind.startsWith('array_') &&
    pin.direction === 'input' &&
    pin.name.toLowerCase() === 'array'
  ) {
    return 'array';
  }

  if (owner.kind === 'var_get' || owner.kind === 'var_set') {
    const variable = [
      ...currentProject.globals,
      ...currentProject.functions.flatMap((fn) => fn.localVariables)
    ].find((item) => item.id === owner.varId);

    if (
      variable?.containerKind === 'array' ||
      (variable?.containerKind === undefined &&
        Number.isInteger(variable?.arrayCapacity) &&
        (variable?.arrayCapacity ?? 0) > 0)
    ) {
      return 'array';
    }

    // Structure Handle — отдельный тип Data Pin, а не scalar-значение.
    if (variable?.containerKind === 'structure' || variable?.structureId) {
      return 'structure';
    }
  }

  return undefined;
}

/**
 * Возвращает совместимые шаблоны для перетаскиваемого пина.
 *
 * Если пользователь тянет Output:
 *   ищем узлы с подходящим Input.
 *
 * Если пользователь тянет Input:
 *   ищем узлы с подходящим Output.
 *
 * Благодаря этому:
 * - Vector Output показывает Break Vector;
 * - Vector2D Output показывает Break Vector2D;
 * - Vector Input показывает Make Vector;
 * - Float Output показывает To Integer и Make Vector;
 * - Integer Output показывает To Float.
 */
export function getConnectableNodeKinds(
  pinType: PinType,
  direction: Pin['direction'],
  containerKind?: 'array' | 'structure'
): string[] {
  const requiredDirection =
    direction === 'output'
      ? 'input'
      : 'output';

  return NODE_LIBRARY
    .filter((template) => {
      const pins = template.pins();

      return pins.some(
        (pin) =>
          pin.direction === requiredDirection &&
          pin.type === pinType &&
          (pin.containerKind ?? undefined) === containerKind
      );
    })
    .map((template) => template.kind);
}

/**
 * Создаёт выбранную ноду и автоматически соединяет её
 * с исходным пином, от которого пользователь тянул провод.
 *
 * Выполняется одной транзакцией Visual History.
 *
 * В результате:
 * - Node создаётся;
 * - подходящий Input/Output подключается;
 * - второй конец соединения остаётся свободным;
 * - новая Node выделяется;
 * - Undo отменяет создание и подключение одновременно.
 */
export function addNodeConnectedToPin(
  kind: string,
  x: number,
  y: number,
  origin: PinDragOrigin
): string | null {
  const currentProject = get(project);
  const view = get(currentView);

  const graph = getActiveGraph(
    currentProject,
    view
  );

  const sourceNode = graph.nodes.find(
    (node) => node.id === origin.nodeId
  );

  const sourcePin = sourceNode?.pins.find(
    (pin) => pin.id === origin.pinId
  );

  if (
    !sourceNode ||
    !sourcePin ||
    sourcePin.type !== origin.pinType ||
    sourcePin.direction !== origin.direction ||
    resolveVariablePinContainer(currentProject, sourceNode, sourcePin) !== origin.containerKind
  ) {
    return null;
  }

  const template = NODE_LIBRARY.find(
    (item) => item.kind === kind
  );

  if (!template) {
    return null;
  }

  const requiredDirection =
    sourcePin.direction === 'output'
      ? 'input'
      : 'output';

  // Проверяем совместимость до создания ноды.
  const templatePins = template.pins();

  const compatibleTemplatePin = templatePins.find(
    (pin) =>
      pin.direction === requiredDirection &&
      pin.type === sourcePin.type &&
      (pin.containerKind ?? undefined) === resolveVariablePinContainer(currentProject, sourceNode, sourcePin)
  );

  if (!compatibleTemplatePin) {
    return null;
  }

  // Создание и подключение должны быть одной операцией Undo.
  beginVisualHistoryTransaction();

  const nodeId = addNodeFromTemplate(
    kind,
    x,
    y
  );

  if (!nodeId) {
    endVisualHistoryTransaction();
    return null;
  }

  const updatedGraph = getActiveGraph(
    get(project),
    view
  );

  const createdNode = updatedGraph.nodes.find(
    (node) => node.id === nodeId
  );

  const createdPin = createdNode?.pins.find(
    (pin) =>
      pin.direction === requiredDirection &&
      pin.type === sourcePin.type &&
      (pin.containerKind ?? undefined) === resolveVariablePinContainer(currentProject, sourceNode, sourcePin)
  );

  if (!createdNode || !createdPin) {
    // Защита от неполного или устаревшего шаблона.
    updateActiveGraph((nodes, connections) => ({
      nodes: nodes.filter(
        (node) => node.id !== nodeId
      ),
      connections
    }));

    endVisualHistoryTransaction();

    return null;
  }

  const connection: Connection = {
    id: uid('conn'),

    fromNode:
      sourcePin.direction === 'output'
        ? sourceNode.id
        : createdNode.id,

    fromPin:
      sourcePin.direction === 'output'
        ? sourcePin.id
        : createdPin.id,

    toNode:
      sourcePin.direction === 'output'
        ? createdNode.id
        : sourceNode.id,

    toPin:
      sourcePin.direction === 'output'
        ? createdPin.id
        : sourcePin.id
  };

  updateActiveGraph((nodes, connections) => {
    // Если пользователь тянул провод от уже занятого Input,
    // новое подключение заменяет только этот вход.
    const retainedConnections = connections.filter(
      (item) =>
        !(
          item.toNode === connection.toNode &&
          item.toPin === connection.toPin
        )
    );

    return {
      nodes,

      connections: [
        ...retainedConnections,
        connection
      ]
    };
  });

  selectNodes(
    new Set([createdNode.id])
  );

  endVisualHistoryTransaction();

  return createdNode.id;
}

// ============================================================================
// DYNAMIC MATH INPUT PINS
// ============================================================================

/**
 * Проверяет, поддерживает ли нода дополнительные входы.
 *
 * Arithmetic:
 * - Add
 * - Subtract
 * - Multiply
 * - Divide
 *
 * Comparison:
 * - Equal
 * - Not Equal
 * - Less
 * - Less Or Equal
 * - Greater
 * - Greater Or Equal
 *
 * Boolean:
 * - AND
 * - OR
 */
function supportsDynamicMathInputs(
  kind: string
): boolean {
  return (
    /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/.test(kind) ||
    kind === 'and_bool' ||
    kind === 'or_bool' ||
    kind === 'append_string'
  );
}

/**
 * Добавляет новый Input Pin в математическую ноду.
 *
 * A и B всегда остаются базовыми.
 * Новые входы получают имена C, D, E...
 *
 * Ограничиваем количество входов восемью,
 * чтобы не создавать бесконечные массивы пинов.
 */
export function addDynamicMathInput(
  nodeId: string
): string | null {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const targetNode = graph.nodes.find(
    (node) => node.id === nodeId
  );

  if (
    !targetNode ||
    !supportsDynamicMathInputs(targetNode.kind)
  ) {
    return null;
  }

  const inputPins = targetNode.pins.filter(
    (pin) => pin.direction === 'input'
  );

  if (
    inputPins.length < 2 ||
    inputPins.length >= 8
  ) {
    return null;
  }

  let pinType: PinType;

  if (targetNode.kind.endsWith('_int')) {
    pinType = 'integer';
  } else if (targetNode.kind.endsWith('_float')) {
    pinType = 'float';
  } else if (targetNode.kind === 'append_string') {
    pinType = 'string';
  } else {
    pinType = 'boolean';
  }

  const pinName = String.fromCharCode(
    65 + inputPins.length
  );

  const newPin: Pin = {
    ...makeDataPin(
      'input',
      pinType,
      pinName
    ),
    dynamic: true
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((node) => {
      if (node.id !== nodeId) {
        return node;
      }

      const inputs = node.pins.filter(
        (pin) => pin.direction === 'input'
      );

      const outputs = node.pins.filter(
        (pin) => pin.direction === 'output'
      );

      return {
        ...node,

        // Все Input Pins находятся перед Output Pins.
        pins: [
          ...inputs,
          newPin,
          ...outputs
        ],

        pinValues: {
          ...(node.pinValues ?? {}),
          [newPin.id]: defaultValueFor(pinType)
        }
      };
    }),
    connections
  }));

  return newPin.id;
}

/**
 * Удаляет дополнительный Input Pin через контекстное меню.
 *
 * Базовые A/B удалить нельзя.
 * После удаления динамические входы перенумеровываются:
 * C, D, E...
 *
 * ID оставшихся пинов и их значения сохраняются.
 */
export function removeDynamicMathInput(
  nodeId: string,
  pinId: string
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const node = graph.nodes.find(
    (item) => item.id === nodeId
  );

  if (!node || !supportsDynamicMathInputs(node.kind)) {
    return false;
  }

  const pin = node.pins.find(
    (item) => item.id === pinId
  );

  if (
    !pin ||
    pin.direction !== 'input' ||
    pin.dynamic !== true
  ) {
    return false;
  }

  const inputCount = node.pins.filter(
    (item) => item.direction === 'input'
  ).length;

  if (inputCount <= 2) {
    return false;
  }

  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((item) => {
      if (item.id !== nodeId) {
        return item;
      }

      const pinValues = {
        ...(item.pinValues ?? {})
      };

      delete pinValues[pinId];

      const remainingInputs = item.pins
        .filter(
          (itemPin) =>
            itemPin.direction === 'input' &&
            itemPin.id !== pinId
        )
        .map((itemPin, index) => ({
          ...itemPin,
          name: String.fromCharCode(65 + index),
          dynamic: index >= 2
        }));

      const outputs = item.pins.filter(
        (itemPin) => itemPin.direction === 'output'
      );

      return {
        ...item,

        // Сохраняем ID и значения, меняем только названия.
        pins: [
          ...remainingInputs,
          ...outputs
        ],

        pinValues
      };
    }),

    // Удаляем Wire только удалённого пина.
    connections: connections.filter(
      (connection) =>
        !(
          (
            connection.fromNode === nodeId &&
            connection.fromPin === pinId
          ) ||
          (
            connection.toNode === nodeId &&
            connection.toPin === pinId
          )
        )
    )
  }));

  return true;
}

/**
 * Переключает математическую ноду между Integer и Float.
 *
 * Node ID и Pin ID сохраняются.
 * Значения входов преобразуются.
 * Несовместимые Wire удаляются через Graph Integrity.
 *
 * Для преобразования значений между разными узлами
 * используйте отдельные To Float / To Integer.
 */
export function convertMathNodeType(
  nodeId: string,
  targetType: 'integer' | 'float'
): boolean {
  const graph = getActiveGraph(
    get(project),
    get(currentView)
  );

  const node = graph.nodes.find(
    (item) => item.id === nodeId
  );

  if (!node) {
    return false;
  }

  const match = node.kind.match(
    /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/
  );

  if (!match) {
    return false;
  }

  const currentType =
    match[2] === 'int'
      ? 'integer'
      : 'float';

  if (currentType === targetType) {
    return false;
  }

  const nextSuffix =
    targetType === 'integer'
      ? 'int'
      : 'float';

  const nextKind = `${match[1]}_${nextSuffix}`;

  const isComparison = /^(eq|neq|lt|lte|gt|gte)_/.test(
    node.kind
  );

  const typeLabel =
    targetType === 'integer'
      ? 'Integer'
      : 'Float';

  const operator = node.title.replace(
    /^(Integer|Float)\s+/,
    ''
  );

  const nextTitle = isComparison
    ? operator
    : `${typeLabel} ${operator}`;

  const nextConnections = graph.connections;

  const nextNodes = graph.nodes.map((item) => {
    if (item.id !== nodeId) {
      return item;
    }

    const nextPinValues = {
      ...(item.pinValues ?? {})
    };

    for (const pin of item.pins) {
      if (
        pin.direction !== 'input' ||
        pin.type !== currentType
      ) {
        continue;
      }

      const rawValue = nextPinValues[pin.id];

      if (rawValue === undefined) {
        continue;
      }

      const parsed = Number(rawValue);

      if (!Number.isFinite(parsed)) {
        nextPinValues[pin.id] = defaultValueFor(targetType);
      } else if (targetType === 'integer') {
        nextPinValues[pin.id] = String(
          Math.trunc(parsed)
        );
      } else {
        nextPinValues[pin.id] = Number.isInteger(parsed)
          ? `${parsed}.0`
          : String(parsed);
      }
    }

    const nextPins = item.pins.map((pin) => {
      if (
        pin.direction === 'input' &&
        pin.type === currentType
      ) {
        return {
          ...pin,
          type: targetType
        };
      }

      if (
        !isComparison &&
        pin.direction === 'output' &&
        pin.type === currentType
      ) {
        return {
          ...pin,
          type: targetType
        };
      }

      return pin;
    });

    return {
      ...item,

      kind: nextKind,
      title: nextTitle,

      subtitle: isComparison
        ? typeLabel
        : item.subtitle,

      pins: nextPins,
      pinValues: nextPinValues
    };
  });

  const safeGraph = pruneGraphConnections({
    nodes: nextNodes,
    connections: nextConnections
  });

  updateActiveGraph(() => safeGraph);

  return true;
}

export function addVariableGet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  const isArray = v.containerKind === 'array' ||
    (v.containerKind === undefined && Number.isInteger(v.arrayCapacity) && (v.arrayCapacity ?? 0) > 0);
  const isStructure = !isArray && (v.containerKind === 'structure' || Boolean(v.structureId));
  // UE5-style pure Get node: compact, title Get, subtitle var name.
  // Array Get возвращает ссылку на контейнер, поэтому его пин квадратный.
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_get',
    title: 'Get',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [makeDataPin('output', t, v.name, isArray ? 'array' : isStructure ? 'structure' : undefined)]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

export function addVariableSet(varId: string, x: number, y: number) {
  const p = get(project);
  const view = get(currentView);
  let v: GraphVariable | undefined = p.globals.find((g) => g.id === varId);
  if (!v && view !== 'event') {
    const fn = p.functions.find((f) => f.id === view);
    v = fn?.localVariables.find((l) => l.id === varId);
  }
  if (!v) return;
  const t = v.type === 'exec' ? 'integer' : v.type;
  const isArray = v.containerKind === 'array' ||
    (v.containerKind === undefined && Number.isInteger(v.arrayCapacity) && (v.arrayCapacity ?? 0) > 0);
  const isStructure = !isArray && (v.containerKind === 'structure' || Boolean(v.structureId));
  const node: GraphNode = {
    id: uid('node'),
    kind: 'var_set',
    title: 'Set',
    subtitle: v.name,
    x,
    y,
    varId: v.id,
    pins: [
      makeExecPin('input', 'In'),
      makeDataPin('input', t, v.name, isArray ? 'array' : isStructure ? 'structure' : undefined),
      makeExecPin('output', 'Then')
    ]
  };
  updateActiveGraph((nodes, connections) => ({
    nodes: [...nodes, node],
    connections
  }));
  selectNodes(new Set([node.id]));
}

/**
 * Создаёт Call Node пользовательской функции.
 *
 * Pure Call Node работает только через Data Pins.
 * Impure Call Node использует Exec In / Then.
 */
export function addFunctionCall(
  fnId: string,
  x: number,
  y: number
): void {
  const currentProject = get(project);

  const fn = currentProject.functions.find(
    (item) => item.id === fnId
  );

  if (!fn) {
    return;
  }

  if (fn.pure && fn.outputs.length === 0) {
    return;
  }

  const pins: Pin[] = [
    ...(
      fn.pure
        ? []
        : [makeExecPin('input', 'In')]
    ),

    ...fn.inputs.map((input) =>
      makeDataPin(
        'input',
        input.type,
        input.name
      )
    ),

    ...(
      fn.pure
        ? []
        : [makeExecPin('output', 'Then')]
    ),

    ...fn.outputs.map((output) =>
      makeDataPin(
        'output',
        output.type,
        output.name
      )
    )
  ];

  const node: GraphNode = {
    id: uid('node'),

    kind: 'call',

    title: fn.name,

    subtitle: fn.pure
      ? 'Pure'
      : 'Function',

    x,
    y,

    functionId: fn.id,

    pins
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
    connections
  }));

  selectNodes(new Set([node.id]));
}

/**
 * Создаёт вызов переиспользуемого Macro Asset с ABI-пинами из определения.
 * ID пинов вызова независимы от ID интерфейса Macro Asset.
 */
export function addMacroCall(macroId: string, x: number, y: number): string | null {
  const macro = (get(project).macros ?? []).find((item) => item.id === macroId);
  if (!macro || (macro.pure && macro.outputs.length === 0)) return null;

  const pins: Pin[] = [
    ...(macro.pure ? [] : [makeExecPin('input', 'In')]),
    ...macro.inputs.map((pin) => ({ ...makeDataPin('input', pin.type, pin.name), macroPinId: pin.id })),
    ...(macro.pure ? [] : [makeExecPin('output', 'Then')]),
    ...macro.outputs.map((pin) => ({ ...makeDataPin('output', pin.type, pin.name), macroPinId: pin.id }))
  ];
  const node: GraphNode = {
    id: uid('node'),
    kind: 'macro_call',
    title: macro.name,
    subtitle: macro.pure ? 'Pure Macro' : 'Macro',
    x,
    y,
    macroId: macro.id,
    pins
  };

  updateActiveGraph((nodes, connections) => ({ nodes: [...nodes, node], connections }));
  selectNodes(new Set([node.id]));
  return node.id;
}

/**
 * Применяет рассчитанные координаты к активному Visual Graph.
 *
 * Важно:
 * - меняются исключительно координаты x/y;
 * - Node ID остаются прежними;
 * - Pin ID остаются прежними;
 * - Connection ID и связи не изменяются;
 * - все перемещения записываются одним изменением проекта;
 * - автоматическая раскладка поддерживает Undo/Redo.
 *
 * Возвращает количество реально перемещённых узлов.
 */
export function applyActiveGraphLayout(
  positions: ReadonlyMap<
    string,
    {
      x: number;
      y: number;
    }
  >
): number {
  if (positions.size === 0) {
    return 0;
  }

  const view = get(currentView);

  const activeGraph = getActiveGraph(
    get(project),
    view
  );

  let movedCount = 0;

  const nextNodes = activeGraph.nodes.map((node) => {
    const position = positions.get(node.id);

    if (
      !position ||
      !Number.isFinite(position.x) ||
      !Number.isFinite(position.y)
    ) {
      return node;
    }

    const nextX = Math.round(position.x);
    const nextY = Math.round(position.y);

    if (
      node.x === nextX &&
      node.y === nextY
    ) {
      return node;
    }

    movedCount++;

    return {
      ...node,
      x: nextX,
      y: nextY
    };
  });

  // Не создаём запись Undo, если расположение уже совпадает.
  if (movedCount === 0) {
    return 0;
  }

  // Один project.update — одна операция Undo.
  updateActiveGraph(() => ({
    nodes: nextNodes,
    connections: activeGraph.connections
  }));

  return movedCount;
}

export function moveNodes(ids: Set<string>, dx: number, dy: number) {
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.map((n) =>
      ids.has(n.id) ? { ...n, x: n.x + dx, y: n.y + dy } : n
    ),
    connections
  }));
}

/**
 * Обновляет выбранные стандартные ноды по актуальным шаблонам.
 * Сохраняет ID совместимых пинов, значения и динамические входы.
 * Связи с удалёнными или несовместимыми пинами безопасно удаляются.
 */
export function refreshSelectedNodes(): number {
  const selectedIds = get(selectedNodeIds);
  if (selectedIds.size === 0) return 0;

  const activeGraph = getActiveGraph(get(project), get(currentView));
  const refreshableIds = new Set(activeGraph.nodes
    .filter((node) => selectedIds.has(node.id) && NODE_LIBRARY.some((item) => item.kind === node.kind))
    .map((node) => node.id));
  if (refreshableIds.size === 0) return 0;

  const refreshedPinIds = new Map<string, Set<string>>();
  let refreshedCount = 0;

  updateActiveGraph((nodes, connections) => {
    const nextNodes = nodes.map((node) => {
      if (!refreshableIds.has(node.id)) return node;
      const template = NODE_LIBRARY.find((item) => item.kind === node.kind);
      if (!template) return node;

      const templatePins = template.pins();
      const consumed = new Set<string>();
      const stablePins = templatePins.map((freshPin) => {
        const previous = node.pins.find((pin) =>
          !consumed.has(pin.id) &&
          pin.name === freshPin.name &&
          pin.direction === freshPin.direction
        );
        if (previous) consumed.add(previous.id);
        return {
          ...freshPin,
          id: previous?.id ?? freshPin.id
        };
      });
      const dynamicPins = node.pins.filter((pin) =>
        pin.dynamic && !consumed.has(pin.id)
      );
      const pins = [...stablePins, ...dynamicPins];
      const validPinIds = new Set(pins.map((pin) => pin.id));
      refreshedPinIds.set(node.id, validPinIds);
      refreshedCount++;

      const pinValues = Object.fromEntries(
        Object.entries(node.pinValues ?? {}).filter(([pinId]) =>
          validPinIds.has(pinId) || pinId.startsWith('__structFieldId:')
        )
      );

      return {
        ...node,
        title: template.title,
        subtitle: template.subtitle ?? node.subtitle,
        pins,
        pinValues
      };
    });

    const nextConnections = connections.filter((connection) => {
      const fromPins = refreshedPinIds.get(connection.fromNode);
      const toPins = refreshedPinIds.get(connection.toNode);
      return (!fromPins || fromPins.has(connection.fromPin)) &&
        (!toPins || toPins.has(connection.toPin));
    });

    return { nodes: nextNodes, connections: nextConnections };
  });

  return refreshedCount;
}

export function deleteSelected() {
  const ids = get(selectedNodeIds);
  if (ids.size === 0) return;
  updateActiveGraph((nodes, connections) => ({
    nodes: nodes.filter((n) => !ids.has(n.id)),
    connections: connections.filter(
      (c) => !ids.has(c.fromNode) && !ids.has(c.toNode)
    )
  }));
  selectedNodeIds.set(new Set());
}

// ============================================================================
// BLUEPRINT NODE CLIPBOARD OPERATIONS
// ============================================================================

/**
 * Копирует выделенные узлы активного графа.
 *
 * Сохраняются:
 * - параметры и координаты узлов;
 * - типы и направления пинов;
 * - значения входных пинов;
 * - соединения между скопированными узлами.
 *
 * Entry и Event Nodes не копируются:
 * они являются структурными точками входа графов, и их
 * дублирование может создать повторные определения Pawn callbacks.
 */


// ============================================================================
// COLLAPSE TO NODES / EXPAND NODE
// ============================================================================

/** Сворачивает выбранные ноды во вложенный граф, сохраняя каждый внешний провод. */
function collapseSelectedNodesIntoContainer(kind: 'collapsed_nodes' | 'macro', title: string): { ok: boolean; message: string } {
  const view = get(currentView);
  const selected = get(selectedNodeIds);
  const current = get(project);
  if (selected.size === 0) return { ok: false, message: 'Сначала выделите ноды.' };

  const graph = getActiveGraph(current, view);
  const selectedNodes = graph.nodes.filter((node) => selected.has(node.id));
  if (selectedNodes.length !== selected.size) return { ok: false, message: 'Выделение содержит отсутствующие ноды.' };
  if (selectedNodes.some((node) =>
    node.kind === 'entry' || node.kind === 'return' || node.kind.startsWith('event_')
  )) {
    return { ok: false, message: 'Entry, Return и Event Nodes нельзя сворачивать.' };
  }
  if (selectedNodes.some((node) => node.kind === 'collapsed_nodes' || node.kind === 'macro')) {
    return { ok: false, message: 'Сначала разверните уже свёрнутый узел или Macro Graph.' };
  }

  const selectedIds = new Set(selectedNodes.map((node) => node.id));
  const nodeIndex = new Map(graph.nodes.map((node) => [node.id, node]));
  const resolvePin = (nodeId: string, pinId: string) =>
    nodeIndex.get(nodeId)?.pins.find((pin) => pin.id === pinId);

  const incoming = graph.connections.filter((edge) =>
    !selectedIds.has(edge.fromNode) && selectedIds.has(edge.toNode)
  );
  const outgoing = graph.connections.filter((edge) =>
    selectedIds.has(edge.fromNode) && !selectedIds.has(edge.toNode)
  );
  const internal = graph.connections.filter((edge) =>
    selectedIds.has(edge.fromNode) && selectedIds.has(edge.toNode)
  );

  const pins: Pin[] = [];
  const nestedPinMappings: Record<string, { nodeId: string; pinId: string }> = {};
  const incomingPinByTarget = new Map<string, Pin>();
  const outgoingPinBySource = new Map<string, Pin>();

  for (const edge of incoming) {
    const source = resolvePin(edge.fromNode, edge.fromPin);
    const target = resolvePin(edge.toNode, edge.toPin);
    if (!source || !target || source.type !== target.type ||
      (source.containerKind ?? undefined) !== (target.containerKind ?? undefined) ||
      source.structureId !== target.structureId) {
      return { ok: false, message: 'Обнаружено некорректное внешнее входное соединение.' };
    }
    const key = edge.toNode + ':' + edge.toPin;
    let outer = incomingPinByTarget.get(key);
    if (!outer) {
      outer = { ...target, id: uid('pin'), direction: 'input', name: target.name };
      pins.push(outer);
      incomingPinByTarget.set(key, outer);
      nestedPinMappings[outer.id] = { nodeId: edge.toNode, pinId: edge.toPin };
    }
  }

  for (const edge of outgoing) {
    const source = resolvePin(edge.fromNode, edge.fromPin);
    const target = resolvePin(edge.toNode, edge.toPin);
    if (!source || !target || source.type !== target.type ||
      (source.containerKind ?? undefined) !== (target.containerKind ?? undefined) ||
      source.structureId !== target.structureId) {
      return { ok: false, message: 'Обнаружено некорректное внешнее выходное соединение.' };
    }
    const key = edge.fromNode + ':' + edge.fromPin;
    let outer = outgoingPinBySource.get(key);
    if (!outer) {
      outer = { ...source, id: uid('pin'), direction: 'output', name: source.name };
      pins.push(outer);
      outgoingPinBySource.set(key, outer);
      nestedPinMappings[outer.id] = { nodeId: edge.fromNode, pinId: edge.fromPin };
    }
  }

  const minX = Math.min(...selectedNodes.map((node) => node.x));
  const minY = Math.min(...selectedNodes.map((node) => node.y));
  const collapsed: GraphNode = {
    id: uid('node'),
    kind,
    title,
    subtitle: selectedNodes.length + ' Nodes',
    x: minX,
    y: minY,
    pins,
    pinValues: {},
    nestedGraph: {
      nodes: selectedNodes.map((node) => ({
        ...node,
        pins: node.pins.map((pin) => ({ ...pin })),
        pinValues: { ...(node.pinValues ?? {}) }
      })),
      connections: internal.map((edge) => ({ ...edge }))
    },
    nestedPinMappings
  };

  const nextConnections: Connection[] = graph.connections.filter((edge) =>
    !selectedIds.has(edge.fromNode) && !selectedIds.has(edge.toNode)
  );
  for (const edge of incoming) {
    const outer = incomingPinByTarget.get(edge.toNode + ':' + edge.toPin);
    if (!outer) return { ok: false, message: 'Не удалось создать входной интерфейс вложенного графа.' };
    nextConnections.push({
      id: uid('conn'),
      fromNode: edge.fromNode,
      fromPin: edge.fromPin,
      toNode: collapsed.id,
      toPin: outer.id
    });
  }
  for (const edge of outgoing) {
    const outer = outgoingPinBySource.get(edge.fromNode + ':' + edge.fromPin);
    if (!outer) return { ok: false, message: 'Не удалось создать выходной интерфейс вложенного графа.' };
    nextConnections.push({
      id: uid('conn'),
      fromNode: collapsed.id,
      fromPin: outer.id,
      toNode: edge.toNode,
      toPin: edge.toPin
    });
  }

  beginVisualHistoryTransaction();
  try {
    updateActiveGraph((nodes) => ({
      nodes: [...nodes.filter((node) => !selectedIds.has(node.id)), collapsed],
      connections: nextConnections
    }));
    selectedNodeIds.set(new Set([collapsed.id]));
  } finally {
    endVisualHistoryTransaction();
  }

  return { ok: true, message: (kind === 'macro' ? 'Создан Macro Graph: ' : 'Свёрнуто нод: ') + selectedNodes.length + '. Внешние Data/Exec связи сохранены.' };
}

/** Создаёт из выделения самостоятельный Macro Graph-контейнер. */
export function collapseSelectedNodesToNodes(): { ok: boolean; message: string } {
  return collapseSelectedNodesIntoContainer('collapsed_nodes', 'Collapsed Nodes');
}

/** Создаёт Macro Graph с теми же контрактами входов/выходов и внешних связей. */
export function collapseSelectedNodesToMacro(): { ok: boolean; message: string } {
  return collapseSelectedNodesIntoContainer('macro', 'Macro');
}

/** Разворачивает один Collapse to Nodes или Macro Graph и восстанавливает связи. */
export function expandSelectedCollapsedNode(): { ok: boolean; message: string } {
  const view = get(currentView);
  const selected = get(selectedNodeIds);
  if (selected.size !== 1) return { ok: false, message: 'Для Expand Node выберите ровно один свёрнутый узел.' };

  const current = get(project);
  const graph = getActiveGraph(current, view);
  const collapsed = graph.nodes.find((node) => selected.has(node.id));
  if (!collapsed || !['collapsed_nodes', 'macro'].includes(collapsed.kind) || !collapsed.nestedGraph) {
    return { ok: false, message: 'Выбранный узел не содержит вложенного графа.' };
  }

  const mapping = collapsed.nestedPinMappings ?? {};
  const outerConnections = graph.connections.filter((edge) =>
    edge.fromNode === collapsed.id || edge.toNode === collapsed.id
  );
  const restoredConnections: Connection[] = [];
  for (const edge of outerConnections) {
    if (edge.fromNode === collapsed.id) {
      const endpoint = mapping[edge.fromPin];
      if (!endpoint) return { ok: false, message: 'Не найден внутренний Output для внешнего соединения.' };
      restoredConnections.push({
        ...edge,
        fromNode: endpoint.nodeId,
        fromPin: endpoint.pinId
      });
    } else {
      const endpoint = mapping[edge.toPin];
      if (!endpoint) return { ok: false, message: 'Не найден внутренний Input для внешнего соединения.' };
      restoredConnections.push({
        ...edge,
        toNode: endpoint.nodeId,
        toPin: endpoint.pinId
      });
    }
  }

  const restoredNodes = collapsed.nestedGraph.nodes.map((node) => ({
    ...node,
    pins: node.pins.map((pin) => ({ ...pin })),
    pinValues: { ...(node.pinValues ?? {}) }
  }));
  const restoredIds = new Set(restoredNodes.map((node) => node.id));
  const remainingNodes = graph.nodes.filter((node) => node.id !== collapsed.id);
  if (remainingNodes.some((node) => restoredIds.has(node.id))) {
    return { ok: false, message: 'Невозможно развернуть граф: обнаружен конфликт ID нод.' };
  }

  const nextConnections = [
    ...graph.connections.filter((edge) => edge.fromNode !== collapsed.id && edge.toNode !== collapsed.id),
    ...collapsed.nestedGraph.connections.map((edge) => ({ ...edge })),
    ...restoredConnections
  ];

  beginVisualHistoryTransaction();
  try {
    updateActiveGraph(() => ({
      nodes: [...remainingNodes, ...restoredNodes],
      connections: nextConnections
    }));
    selectedNodeIds.set(new Set(restoredNodes.map((node) => node.id)));
  } finally {
    endVisualHistoryTransaction();
  }

  return { ok: true, message: 'Восстановлено нод: ' + restoredNodes.length + '.' };
}
