import type {
  GraphNode,
  Connection
} from './types';

// ============================================================================
// AUTOMATIC BLUEPRINT NODE LAYOUT
// ============================================================================

/**
 * Реальный размер Node, измеренный в DOM.
 *
 * Размеры переводятся из экранных координат в мировые,
 * поэтому алгоритм не зависит от текущего Zoom.
 */
export interface NodeLayoutSize {
  width: number;
  height: number;
}

/**
 * Новая позиция Node в мировых координатах Canvas.
 */
export interface NodeLayoutPosition {
  x: number;
  y: number;
}

/**
 * Границы всей раскладки.
 *
 * Используются NodeGraph для центрирования и подбора Zoom.
 */
export interface NodeLayoutBounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

/**
 * Результат автоматической раскладки.
 */
export interface AutomaticNodeLayoutResult {
  positions: Map<string, NodeLayoutPosition>;
  bounds: NodeLayoutBounds;
  layerCount: number;
}

/**
 * Настройки расстояний между узлами.
 */
export interface AutomaticNodeLayoutOptions {
  horizontalGap?: number;
  verticalGap?: number;
  originX?: number;
  originY?: number;
}

type NodeDirectionMap = Map<string, Set<string>>;

/**
 * Возвращает безопасный размер узла.
 *
 * Приоритет:
 * 1. Реальный размер из DOM.
 * 2. Расчётный размер на основе количества пинов.
 *
 * Второй вариант позволяет выполнить раскладку даже тогда,
 * когда DOM-элемент ещё не успел отобразиться.
 */
function getNodeSize(
  node: GraphNode,
  measurements: ReadonlyMap<string, NodeLayoutSize>
): NodeLayoutSize {
  const measured = measurements.get(node.id);

  if (
    measured &&
    Number.isFinite(measured.width) &&
    Number.isFinite(measured.height) &&
    measured.width > 0 &&
    measured.height > 0
  ) {
    return {
      width: measured.width,
      height: measured.height
    };
  }

  const inputCount = node.pins.filter(
    (pin) => pin.direction === 'input'
  ).length;

  const outputCount = node.pins.filter(
    (pin) => pin.direction === 'output'
  ).length;

  const pinRows = Math.max(inputCount, outputCount);

  const isVariableGet = node.kind === 'var_get';

  return {
    width: isVariableGet ? 154 : 210,
    height:
      (isVariableGet ? 52 : 68) +
      pinRows * 25
  };
}

/**
 * Сравнение узлов по исходному расположению.
 *
 * Используется как стабильный порядок при одинаковых
 * значениях barycenter, чтобы повторная раскладка
 * не меняла порядок узлов случайным образом.
 */
function compareOriginalPosition(
  leftId: string,
  rightId: string,
  nodesById: ReadonlyMap<string, GraphNode>
): number {
  const left = nodesById.get(leftId);
  const right = nodesById.get(rightId);

  if (!left || !right) {
    return leftId.localeCompare(rightId);
  }

  return (
    left.y - right.y ||
    left.x - right.x ||
    left.id.localeCompare(right.id)
  );
}

/**
 * Рассчитывает автоматическую раскладку активного графа.
 *
 * Используется layered layout:
 * - связи определяют направление слева направо;
 * - узлы без входящих связей образуют начальный слой;
 * - следующие слои строятся по длине пути от источников;
 * - внутри слоя узлы упорядочиваются по barycenter соседей;
 * - фактическая высота Node предотвращает вертикальное пересечение;
 * - фактическая ширина Node учитывается при расчёте расстояний.
 *
 * Циклы сначала объединяются в Strongly Connected Components.
 * Поэтому циклические связи не могут вызвать бесконечный
 * поиск следующего слоя.
 *
 * Важно:
 * VisualProject, Node ID, Pin ID и Connection ID не меняются.
 * Меняются исключительно x/y.
 */
export function calculateAutomaticNodeLayout(
  nodes: GraphNode[],
  connections: Connection[],
  measurements: ReadonlyMap<string, NodeLayoutSize>,
  options: AutomaticNodeLayoutOptions = {}
): AutomaticNodeLayoutResult {
  const horizontalGap = Math.max(
    24,
    options.horizontalGap ?? 144
  );

  const verticalGap = Math.max(
    12,
    options.verticalGap ?? 36
  );

  const originX = options.originX ?? 80;
  const originY = options.originY ?? 80;

  const positions = new Map<string, NodeLayoutPosition>();

  if (nodes.length === 0) {
    return {
      positions,
      bounds: {
        minX: originX,
        minY: originY,
        maxX: originX,
        maxY: originY
      },
      layerCount: 0
    };
  }

  // --------------------------------------------------------------------------
  // NODE INDEX
  // --------------------------------------------------------------------------

  const nodesById = new Map(
    nodes.map((node) => [node.id, node])
  );

  const outgoing: NodeDirectionMap = new Map();
  const incoming: NodeDirectionMap = new Map();

  for (const node of nodes) {
    outgoing.set(node.id, new Set());
    incoming.set(node.id, new Set());
  }

  // --------------------------------------------------------------------------
  // CONNECTION INDEX
  // --------------------------------------------------------------------------

  for (const connection of connections) {
    const sourceExists = nodesById.has(
      connection.fromNode
    );

    const targetExists = nodesById.has(
      connection.toNode
    );

    if (!sourceExists || !targetExists) {
      continue;
    }

    // Самосвязи не создают отдельный слой.
    if (connection.fromNode === connection.toNode) {
      continue;
    }

    outgoing.get(connection.fromNode)?.add(
      connection.toNode
    );

    incoming.get(connection.toNode)?.add(
      connection.fromNode
    );
  }

  // --------------------------------------------------------------------------
  // STRONGLY CONNECTED COMPONENTS
  // --------------------------------------------------------------------------

  /*
   * Tarjan SCC.
   *
   * Узлы внутри одного цикла объединяются в компонент.
   * После этого компоненты образуют ациклический граф,
   * на котором можно безопасно рассчитывать слои.
   */

  let nextIndex = 0;

  const indexByNode = new Map<string, number>();
  const lowLinkByNode = new Map<string, number>();

  const stack: string[] = [];
  const onStack = new Set<string>();

  const components: string[][] = [];

  function strongConnect(nodeId: string): void {
    const currentIndex = nextIndex++;

    indexByNode.set(nodeId, currentIndex);
    lowLinkByNode.set(nodeId, currentIndex);

    stack.push(nodeId);
    onStack.add(nodeId);

    for (const neighborId of outgoing.get(nodeId) ?? []) {
      if (!indexByNode.has(neighborId)) {
        strongConnect(neighborId);

        const currentLowLink =
          lowLinkByNode.get(nodeId) ?? currentIndex;

        const neighborLowLink =
          lowLinkByNode.get(neighborId) ?? currentIndex;

        lowLinkByNode.set(
          nodeId,
          Math.min(
            currentLowLink,
            neighborLowLink
          )
        );
      } else if (onStack.has(neighborId)) {
        const currentLowLink =
          lowLinkByNode.get(nodeId) ?? currentIndex;

        const neighborIndex =
          indexByNode.get(neighborId) ?? currentIndex;

        lowLinkByNode.set(
          nodeId,
          Math.min(
            currentLowLink,
            neighborIndex
          )
        );
      }
    }

    const currentLowLink =
      lowLinkByNode.get(nodeId);

    if (currentLowLink !== currentIndex) {
      return;
    }

    const component: string[] = [];

    while (stack.length > 0) {
      const memberId = stack.pop();

      if (memberId === undefined) {
        break;
      }

      onStack.delete(memberId);
      component.push(memberId);

      if (memberId === nodeId) {
        break;
      }
    }

    components.push(component);
  }

  for (const node of nodes) {
    if (!indexByNode.has(node.id)) {
      strongConnect(node.id);
    }
  }

  // --------------------------------------------------------------------------
  // COMPONENT INDEX
  // --------------------------------------------------------------------------

  const componentByNode = new Map<string, number>();

  components.forEach((component, componentIndex) => {
    for (const nodeId of component) {
      componentByNode.set(
        nodeId,
        componentIndex
      );
    }
  });

  // --------------------------------------------------------------------------
  // CONDENSED COMPONENT GRAPH
  // --------------------------------------------------------------------------

  const componentOutgoing = components.map(
    () => new Set<number>()
  );

  const componentIncomingCount = components.map(
    () => 0
  );

  for (const [sourceId, targets] of outgoing) {
    const sourceComponent = componentByNode.get(
      sourceId
    );

    if (sourceComponent === undefined) {
      continue;
    }

    for (const targetId of targets) {
      const targetComponent = componentByNode.get(
        targetId
      );

      if (
        targetComponent === undefined ||
        sourceComponent === targetComponent
      ) {
        continue;
      }

      const componentTargets =
        componentOutgoing[sourceComponent];

      if (!componentTargets || componentTargets.has(targetComponent)) {
        continue;
      }

      componentTargets.add(targetComponent);

      componentIncomingCount[targetComponent] =
        (componentIncomingCount[targetComponent] ?? 0) + 1;
    }
  }

  // --------------------------------------------------------------------------
  // TOPOLOGICAL LAYER ASSIGNMENT
  // --------------------------------------------------------------------------

  const componentRank = components.map(
    () => 0
  );

  const componentAnchorY = components.map(
    (component) => {
      const totalY = component.reduce(
        (sum, nodeId) => {
          return sum + (
            nodesById.get(nodeId)?.y ?? 0
          );
        },
        0
      );

      return totalY / Math.max(component.length, 1);
    }
  );

  const ready: number[] = [];

  for (
    let componentIndex = 0;
    componentIndex < components.length;
    componentIndex++
  ) {
    if (
      componentIncomingCount[componentIndex] === 0
    ) {
      ready.push(componentIndex);
    }
  }

  // Стабильный порядок исходных компонентов.
  ready.sort(
    (a, b) =>
      (componentAnchorY[a] ?? 0) -
      (componentAnchorY[b] ?? 0)
  );

  while (ready.length > 0) {
    const currentComponent = ready.shift();

    if (currentComponent === undefined) {
      break;
    }

    const currentRank =
      componentRank[currentComponent] ?? 0;

    for (
      const nextComponent of
      componentOutgoing[currentComponent] ?? []
    ) {
      componentRank[nextComponent] = Math.max(
        componentRank[nextComponent] ?? 0,
        currentRank + 1
      );

      componentIncomingCount[nextComponent] =
        (componentIncomingCount[nextComponent] ?? 0) - 1;

      if (
        componentIncomingCount[nextComponent] === 0
      ) {
        ready.push(nextComponent);

        ready.sort(
          (a, b) =>
            (componentAnchorY[a] ?? 0) -
            (componentAnchorY[b] ?? 0)
        );
      }
    }
  }

  // --------------------------------------------------------------------------
  // NODE LAYERS
  // --------------------------------------------------------------------------

  const rankByNode = new Map<string, number>();

  for (const node of nodes) {
    const componentIndex = componentByNode.get(
      node.id
    );

    const rank =
      componentIndex === undefined
        ? 0
        : componentRank[componentIndex] ?? 0;

    rankByNode.set(node.id, rank);
  }

  const maxRank = Math.max(
    0,
    ...rankByNode.values()
  );

  const layers: string[][] = Array.from(
    { length: maxRank + 1 },
    () => []
  );

  for (const node of nodes) {
    const rank = rankByNode.get(node.id) ?? 0;

    layers[rank]?.push(node.id);
  }

  for (const layer of layers) {
    layer.sort(
      (left, right) =>
        compareOriginalPosition(
          left,
          right,
          nodesById
        )
    );
  }

  // --------------------------------------------------------------------------
  // BARYCENTER ORDERING
  // --------------------------------------------------------------------------

  /*
   * Упорядочиваем узлы внутри слоёв.
   *
   * Forward sweep:
   * выравниваем узел относительно входящих соседей.
   *
   * Backward sweep:
   * учитываем расположение исходящих соседей.
   *
   * Несколько проходов уменьшают количество пересечений
   * между соединениями без изменения самих связей.
   */

  const orderIndex = new Map<string, number>();

  function refreshOrderIndex(): void {
    for (const layer of layers) {
      layer.forEach((nodeId, index) => {
        orderIndex.set(nodeId, index);
      });
    }
  }

  function sortLayer(
    rank: number,
    direction: 'parents' | 'children'
  ): void {
    const layer = layers[rank];

    if (!layer || layer.length < 2) {
      return;
    }

    const currentIndices = new Map(
      layer.map((nodeId, index) => [
        nodeId,
        index
      ])
    );

    function barycenter(nodeId: string): number {
      const neighbors =
        direction === 'parents'
          ? incoming.get(nodeId)
          : outgoing.get(nodeId);

      if (!neighbors || neighbors.size === 0) {
        return currentIndices.get(nodeId) ?? 0;
      }

      let total = 0;
      let count = 0;

      for (const neighborId of neighbors) {
        const neighborRank =
          rankByNode.get(neighborId) ?? rank;

        const isRelevant =
          direction === 'parents'
            ? neighborRank < rank
            : neighborRank > rank;

        if (!isRelevant) {
          continue;
        }

        total += orderIndex.get(neighborId) ?? 0;
        count++;
      }

      return count > 0
        ? total / count
        : currentIndices.get(nodeId) ?? 0;
    }

    layer.sort((leftId, rightId) => {
      const difference =
        barycenter(leftId) -
        barycenter(rightId);

      if (Math.abs(difference) > 0.0001) {
        return difference;
      }

      return compareOriginalPosition(
        leftId,
        rightId,
        nodesById
      );
    });
  }

  refreshOrderIndex();

  // Четыре прохода дают более устойчивое выравнивание.
  for (let pass = 0; pass < 4; pass++) {
    // От источников к выходам.
    for (
      let rank = 1;
      rank <= maxRank;
      rank++
    ) {
      sortLayer(rank, 'parents');
      refreshOrderIndex();
    }

    // От выходов к источникам.
    for (
      let rank = maxRank - 1;
      rank >= 0;
      rank--
    ) {
      sortLayer(rank, 'children');
      refreshOrderIndex();
    }
  }

  // --------------------------------------------------------------------------
  // NODE DIMENSIONS
  // --------------------------------------------------------------------------

  const sizesByNode = new Map<string, NodeLayoutSize>();

  for (const node of nodes) {
    sizesByNode.set(
      node.id,
      getNodeSize(node, measurements)
    );
  }

  // --------------------------------------------------------------------------
  // LAYER DIMENSIONS
  // --------------------------------------------------------------------------

  const layerWidths = layers.map((layer) => {
    let width = 0;

    for (const nodeId of layer) {
      width = Math.max(
        width,
        sizesByNode.get(nodeId)?.width ?? 210
      );
    }

    return width;
  });

  const layerHeights = layers.map((layer) => {
    let height = 0;

    for (const nodeId of layer) {
      height += sizesByNode.get(nodeId)?.height ?? 70;
    }

    if (layer.length > 1) {
      height += verticalGap * (layer.length - 1);
    }

    return height;
  });

  const contentHeight = Math.max(
    1,
    ...layerHeights
  );

  // --------------------------------------------------------------------------
  // FINAL POSITIONS
  // --------------------------------------------------------------------------

  let currentX = originX;
  let contentRight = originX;

  for (
    let rank = 0;
    rank < layers.length;
    rank++
  ) {
    const layer = layers[rank] ?? [];

    const layerHeight =
      layerHeights[rank] ?? 0;

    const layerWidth =
      layerWidths[rank] ?? 210;

    // Центрируем короткие слои относительно длинных.
    let currentY =
      originY +
      (contentHeight - layerHeight) / 2;

    for (const nodeId of layer) {
      const size =
        sizesByNode.get(nodeId) ?? {
          width: 210,
          height: 70
        };

      positions.set(nodeId, {
        x: Math.round(currentX),
        y: Math.round(currentY)
      });

      currentY += size.height + verticalGap;
    }

    contentRight = Math.max(
      contentRight,
      currentX + layerWidth
    );

    currentX += layerWidth + horizontalGap;
  }

  return {
    positions,

    bounds: {
      minX: originX,
      minY: originY,
      maxX: contentRight,
      maxY: originY + contentHeight
    },

    layerCount: layers.length
  };
}