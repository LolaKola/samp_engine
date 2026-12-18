<script lang="ts">
  import { get } from 'svelte/store';
  import GraphNode from './GraphNode.svelte';
  import GraphToolbar from '$lib/features/visual/components/GraphToolbar.svelte';
  import GraphWireLayer from '$lib/features/visual/components/GraphWireLayer.svelte';
  import { createGraphAnnotation, updateGraphAnnotation, deleteGraphAnnotation } from '$lib/features/visual/commands/annotations';

  import {
    visualNodeDiagnostics
  } from './diagnostics';

  import {
    pendingVisualNodeFocus,
    clearPendingVisualNodeFocus
  } from './editor-state';

  import ContextMenu from './ContextMenu.svelte';
  import SpawnNodeMenu from './SpawnNodeMenu.svelte';
  import NodeAlignmentMenu, { type NodeAlignmentAction } from './NodeAlignmentMenu.svelte';
  import NodeContextMenu, { type NodeContextAction } from './NodeContextMenu.svelte';

  import {
    project,
    currentView,
    nestedGraphPath,
    openNestedGraph,
    navigateNestedGraph,
    resetNestedGraphPath,
    selectedNodeIds,
    hasVisualBreakpoint,
    addVisualBreakpoint,
    toggleVisualBreakpoint,
    camera,
    linking,
    getActiveGraph,
    applyActiveGraphLayout,
    moveNodes,
    deleteSelected,
    refreshSelectedNodes,
    breakSelectedNodeLinks,
    copySelectedVisualNodes,
    pasteVisualNodes,
    duplicateSelectedVisualNodes,
    tryConnect,
    selectNodes,
    disconnectPin,
    addFunctionCall,
    collapseSelectedNodesToFunction,
    collapseSelectedNodesToNodes,
    collapseSelectedNodesToMacro,
    expandSelectedCollapsedNode,
    focusFunction,
    beginVisualHistoryTransaction,
    endVisualHistoryTransaction,

    // Blueprint Node Graph Assistant.
    deleteConnectionById,
    reconnectConnectionEndpoint,
    selectConnectedNodes,
    duplicateConnectionsFromSelection,

    // Создание узла непосредственно из перетаскиваемого пина.
    addNodeConnectedToPin,

    // Динамические входы Math Nodes.
    addDynamicMathInput,
    removeDynamicMathInput,
    convertMathNodeType,

    type PinDragOrigin
  } from './store';

  // addFunctionCall используется для перетаскивания Function из Sidebar.
  import {
    PIN_COLORS,
    type Pin,
    type GraphNode as GNode
  } from './types';

  import {
    calculateAutomaticNodeLayout
  } from './layout';

  import {
    buildWirePath as routeWirePath,
    findPinElement,
    indexDiagnosticsByNode,
    screenToWorld as transformScreenToWorld,
    zoomCameraAtPoint,
    type WirePoint
  } from '$lib/features/visual/graph';

  import { appSettings } from '$lib/stores/app';
  import { onMount } from 'svelte';

  // ============================================================================
  // BLUEPRINT WIRES
  // ============================================================================

  // Геометрические типы Canvas и функции находятся в Visual Graph layer.

  // Положение последнего курсора внутри Canvas.
  // Используется для привязки Ctrl+V к рабочей области.
  let lastPointerClient: {
    x: number;
    y: number;
  } | null = null;

  // SVG path каждого соединения.
  let wirePaths = $state<Record<string, string>>({});

  // Один запланированный пересчёт геометрии за кадр.
  let wireMeasureFrame: number | null = null;

  let viewport: HTMLDivElement | undefined = $state();
  /**
   * Состояние контекстного меню Canvas.
   *
   * connectionId присутствует только тогда,
   * когда меню открыто непосредственно над Wire.
   */
  type NodeGraphContextMenuState = {
    x: number;
    y: number;

    worldX: number;
    worldY: number;

    connectionId?: string;
  };

  let ctx = $state<NodeGraphContextMenuState | null>(null);

  // Контекстное меню выравнивания выбранной группы узлов.
  let alignmentMenu = $state<{ x: number; y: number; nodeIds: string[] } | null>(null);
  let nodeContextMenu = $state<{ x: number; y: number; nodeIds: string[] } | null>(null);

  /**
   * Ожидающее переподключение соединения.
   *
   * После выбора команды в контекстном меню
   * пользователь нажимает новый Output или Input pin.
   */
  let pendingWireReconnect = $state<{
    connectionId: string;
    endpoint: 'source' | 'target';
  } | null>(null);

    // ==========================================================================
  // PIN DRAG SPAWN MENU
  // ==========================================================================

  /**
   * Контекстное меню, которое появляется после отпускания
   * провода в пустом месте Canvas.
   */
  let pinSpawnCtx = $state<{
    x: number;
    y: number;

    worldX: number;
    worldY: number;

    origin: PinDragOrigin;
  } | null>(null);

  // ==========================================================================
  // PIN CONTEXT MENU
  // ==========================================================================

  /**
   * Контекстное меню конкретного пина.
   *
   * Используется для:
   * - Format to Integer;
   * - Format to Float;
   * - Remove Parameter.
   */
  let pinContextMenu = $state<{
    x: number;
    y: number;
    nodeId: string;
    pinId: string;
  } | null>(null);

  const pinContextNode = $derived.by(() => {
    // Сохраняем snapshot состояния для корректного сужения nullable-типа.
    const menu = pinContextMenu;

    if (!menu) {
      return null;
    }

    return graph.nodes.find(
      (node) => node.id === menu.nodeId
    ) ?? null;
  });

  const pinContextPin = $derived.by(() => {
    // Локальные ссылки позволяют TypeScript корректно определить типы.
    const menu = pinContextMenu;
    const node = pinContextNode;

    if (!menu || !node) {
      return null;
    }

    return node.pins.find(
      (pin) => pin.id === menu.pinId
    ) ?? null;
  });

  /**
   * Определяет текущий тип числовой математической ноды.
   */
  function getNumericMathType(
    kind: string
  ): 'integer' | 'float' | null {
    const match = kind.match(
      /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/
    );

    if (!match) {
      return null;
    }

    return match[2] === 'int'
      ? 'integer'
      : 'float';
  }

  /**
   * Результат последней операции Assistant Tools.
   */
  let assistantStatus = $state('');

  let panning = false;
  let panStart = { x: 0, y: 0, camX: 0, camY: 0 };

  // ========================================================================
  // NODE DRAGGING
  // ========================================================================

  let dragging = false;

  // Координаты мыши в момент начала перетаскивания.
  let dragPointerOrigin = {
    x: 0,
    y: 0
  };

  // Начальные координаты опорной ноды выделенной группы.
  let dragAnchorOrigin = {
    x: 0,
    y: 0
  };

  // Смещение, которое уже применено к выделенным нодам.
  let dragApplied = {
    x: 0,
    y: 0
  };

  // Zoom фиксируется на начале операции.
  let dragOriginZoom = 1;

  // Набор нод, перемещаемых в текущей операции.
  let draggedNodeIds = new Set<string>();

  let dragHistoryActive = false;

  /** Текущий жест перемещения или изменения размера Graph Annotation. */
  type AnnotationGesture = {
    id: string;
    mode: 'move' | 'resize';
    pointerX: number;
    pointerY: number;
    originX: number;
    originY: number;
    originWidth: number;
    originHeight: number;
    zoom: number;
  };

  let annotationGesture = $state<AnnotationGesture | null>(null);

  const graph = $derived(getActiveGraph($project, $currentView));
  const cam = $derived($camera);

  const nestedBreadcrumbs = $derived.by(() => {
    const macroView = $currentView.startsWith('macro:');
    const macroId = macroView ? $currentView.slice('macro:'.length) : '';
    const macro = macroView ? ($project.macros ?? []).find((item) => item.id === macroId) : undefined;
    const fn = !macroView && $currentView !== 'event' ? $project.functions.find((item) => item.id === $currentView) : undefined;
    let nodes = $currentView === 'event' ? $project.eventGraph.nodes : macro ? macro.nodes : fn?.nodes ?? [];
    const items: Array<{ label: string; depth: number }> = [
      { label: $currentView === 'event' ? 'Event Graph' : macro?.name ?? fn?.name ?? 'Graph', depth: 0 }
    ];
    for (let index = 0; index < $nestedGraphPath.length; index++) {
      const container = nodes.find((node) => node.id === $nestedGraphPath[index]);
      if (!container?.nestedGraph) break;
      items.push({ label: container.title || (container.kind === 'macro' ? 'Macro' : 'Collapsed Nodes'), depth: index + 1 });
      nodes = container.nestedGraph.nodes;
    }
    return items;
  });

  /** Ограничивает цвет аннотации безопасным HEX значением из проекта. */
  function getAnnotationColor(color: string): string {
    return /^#[0-9a-f]{6}$/i.test(color) ? color : '#64748b';
  }

  /** Размещает новую аннотацию около центра текущего viewport. */
  function addGraphAnnotation(kind: 'comment' | 'region'): void {
    if (!viewport) return;
    const zoom = Math.max(cam.zoom, 0.25);
    const centerX = (viewport.clientWidth / 2 - cam.x) / zoom;
    const centerY = (viewport.clientHeight / 2 - cam.y) / zoom;
    createGraphAnnotation(kind, centerX - 120, centerY - 75);
  }

  /** Начинает перемещение или изменение размера Comment / Region. */
  function startAnnotationGesture(
    event: PointerEvent,
    annotation: NonNullable<typeof graph.annotations>[number],
    mode: AnnotationGesture['mode']
  ): void {
    if (event.button !== 0 || annotationGesture) return;
    event.preventDefault();
    event.stopPropagation();

    const target = event.currentTarget;
    if (target instanceof HTMLElement) target.setPointerCapture(event.pointerId);

    beginVisualHistoryTransaction();
    annotationGesture = {
      id: annotation.id,
      mode,
      pointerX: event.clientX,
      pointerY: event.clientY,
      originX: annotation.x,
      originY: annotation.y,
      originWidth: annotation.width,
      originHeight: annotation.height,
      zoom: Math.max(cam.zoom, 0.25)
    };
  }

  // ==========================================================================
  // AUTOMATIC NODE FORMATTING
  // ==========================================================================

  /**
   * Компактный режим использует меньшие промежутки между Node.
   *
   * Сами размеры узлов не меняются:
   * учитывается выбранное оформление Blueprint Nodes.
   */
  let compactLayout = $state(false);

  /**
   * Автоматически размещает узлы активного Graph.
   *
   * Сначала измеряем реальные DOM-размеры Node,
   * затем рассчитываем слои и новые мировые координаты.
   *
   * После применения раскладки:
   * - центрируем камеру;
   * - выбираем подходящий Zoom;
   * - обновляем геометрию Wire.
   */
  function autoArrangeGraph(): void {
    if (!viewport || graph.nodes.length === 0) {
      return;
    }

    // ------------------------------------------------------------------------
    // MEASURE NODE ELEMENTS
    // ------------------------------------------------------------------------

    const measurements = new Map<
      string,
      {
        width: number;
        height: number;
      }
    >();

    const elements = viewport.querySelectorAll<HTMLElement>(
      '.node[data-node-id]'
    );

    for (const element of elements) {
      const nodeId = element.dataset.nodeId;

      if (!nodeId) {
        continue;
      }

      const rect = element.getBoundingClientRect();

      // DOM возвращает экранные размеры с учётом Camera Zoom.
      // Layout работает только в мировых координатах.
      measurements.set(nodeId, {
        width: rect.width / Math.max(cam.zoom, 0.25),
        height: rect.height / Math.max(cam.zoom, 0.25)
      });
    }

    // ------------------------------------------------------------------------
    // CALCULATE LAYOUT
    // ------------------------------------------------------------------------

    const layout = calculateAutomaticNodeLayout(
      graph.nodes,
      graph.connections,
      measurements,
      {
        // Компактный режим уменьшает промежутки,
        // но не допускает наложения соседних узлов.
        horizontalGap: compactLayout ? 92 : 144,
        verticalGap: compactLayout ? 18 : 36,

        originX: 80,
        originY: 80
      }
    );

    // ------------------------------------------------------------------------
    // APPLY NODE POSITIONS
    // ------------------------------------------------------------------------

    const movedCount = applyActiveGraphLayout(
      layout.positions
    );

    // Если координаты уже актуальны, история проекта не меняется.
    // Камеру всё равно можно центрировать на текущем расположении.
    void movedCount;

    // ------------------------------------------------------------------------
    // FIT CAMERA TO GRAPH
    // ------------------------------------------------------------------------

    const viewportRect = viewport.getBoundingClientRect();

    const graphWidth = Math.max(
      1,
      layout.bounds.maxX - layout.bounds.minX
    );

    const graphHeight = Math.max(
      1,
      layout.bounds.maxY - layout.bounds.minY
    );

    const availableWidth = Math.max(
      1,
      viewportRect.width - 96
    );

    const availableHeight = Math.max(
      1,
      viewportRect.height - 120
    );

    const fitZoom = Math.min(
      availableWidth / graphWidth,
      availableHeight / graphHeight,
      1.2
    );

    const nextZoom = Math.max(
      0.25,
      fitZoom
    );

    const graphCenterX =
      (layout.bounds.minX + layout.bounds.maxX) / 2;

    const graphCenterY =
      (layout.bounds.minY + layout.bounds.maxY) / 2;

    camera.set({
      zoom: nextZoom,

      x:
        viewportRect.width / 2 -
        graphCenterX * nextZoom,

      y:
        viewportRect.height / 2 -
        graphCenterY * nextZoom
    });

    // DOM обновит координаты Node, затем пересчитываем Wire.
    scheduleWireGeometryRefresh();
  }

  // ============================================================================
  // NODE NAVIGATION
  // ============================================================================

  /**
   * Центрирует NodeGraph на ноде, открытой из Compiler Diagnostics.
   *
   * Камера сохраняет текущий zoom.
   */
  $effect(() => {
    const request = $pendingVisualNodeFocus;

    if (!request || !viewport) {
      return;
    }

    const activeGraphId =
      $currentView === 'event'
        ? 'eventGraph'
        : `function:${$currentView}`;

    if (request.graphId !== activeGraphId) {
      return;
    }

    const target = graph.nodes.find(
      (node) => node.id === request.nodeId
    );

    if (!target) {
      return;
    }

    const zoom = cam.zoom;

    const targetCenterX = target.x + 90;
    const targetCenterY = target.y + 45;

    camera.set({
      ...cam,

      x: viewport.clientWidth / 2 - targetCenterX * zoom,
      y: viewport.clientHeight / 2 - targetCenterY * zoom
    });

    clearPendingVisualNodeFocus(request.requestId);
  });

  // ============================================================================
  // NODE DIAGNOSTICS INDEX
  // ============================================================================

  /**
   * Группирует Compiler Diagnostics по Node ID активного Graph.
   *
   * SourceMap хранит graph_id в формате:
   * - eventGraph;
   * - function:<function_id>.
   */
  const diagnosticsByNode = $derived.by(() => {
    const activeGraphId =
      $currentView === 'event'
        ? 'eventGraph'
        : `function:${$currentView}`;

    return indexDiagnosticsByNode(
      $visualNodeDiagnostics,
      activeGraphId
    );
  });

  function screenToWorld(sx: number, sy: number): WirePoint {
    return transformScreenToWorld(
      sx,
      sy,
      viewport!.getBoundingClientRect(),
      cam
    );
  }

  /**
   * Возвращает мировые координаты текущей позиции курсора.
   *
   * Если курсор не находится в Canvas, используем центр рабочей области.
   */
  function getPasteAnchorWorld(): WirePoint | null {
    if (!viewport) {
      return null;
    }

    const rect = viewport.getBoundingClientRect();

    const pointerIsInside =
      lastPointerClient !== null &&
      lastPointerClient.x >= rect.left &&
      lastPointerClient.x <= rect.right &&
      lastPointerClient.y >= rect.top &&
      lastPointerClient.y <= rect.bottom;

    const screenX = pointerIsInside
      ? lastPointerClient!.x
      : rect.left + rect.width / 2;

    const screenY = pointerIsInside
      ? lastPointerClient!.y
      : rect.top + rect.height / 2;

    return screenToWorld(screenX, screenY);
  }

  /**
   * Копирует входящие соединения первого выделенного узла
   * на другие однотипные выделенные узлы.
   */
  function duplicateSelectedConnectionsAction(): void {
    const count = duplicateConnectionsFromSelection();

    assistantStatus = count > 0
      ? `Создано соединений: ${count}`
      : 'Нет свободных совместимых входов для копирования.';
  }

  // Открывает контекстное меню конкретного пина.
  function openPinContextMenu(
    event: MouseEvent,
    node: GNode,
    pin: Pin
  ): void {
    event.preventDefault();
    event.stopPropagation();

    ctx = null;
    pinSpawnCtx = null;

    pinContextMenu = {
      x: event.clientX,
      y: event.clientY,
      nodeId: node.id,
      pinId: pin.id
    };
  }

  // Создаёт Node из меню перетаскиваемого пина.
  function selectSpawnNode(
    kind: string,
    worldX: number,
    worldY: number,
    origin: PinDragOrigin
  ): void {
    const nodeId = addNodeConnectedToPin(
      kind,
      worldX,
      worldY,
      origin
    );

    if (!nodeId) {
      assistantStatus =
        'Не удалось создать совместимое соединение.';

      return;
    }

    pinSpawnCtx = null;
    assistantStatus = 'Нода создана и подключена.';
  }

  // Меняет тип всей Math Node.
  function formatPinContextNode(
    targetType: 'integer' | 'float'
  ): void {
    if (!pinContextMenu) {
      return;
    }

    const success = convertMathNodeType(
      pinContextMenu.nodeId,
      targetType
    );

    assistantStatus = success
      ? `Node преобразована в ${targetType === 'integer' ? 'Integer' : 'Float'}.`
      : 'Тип Node уже соответствует выбранному формату.';

    pinContextMenu = null;
  }

  // Удаляет только дополнительный Input Pin.
  function removePinContextParameter(): void {
    if (!pinContextMenu) {
      return;
    }

    const removed = removeDynamicMathInput(
      pinContextMenu.nodeId,
      pinContextMenu.pinId
    );

    assistantStatus = removed
      ? 'Дополнительный параметр удалён.'
      : 'Этот параметр нельзя удалить.';

    pinContextMenu = null;
  }

  function onWheel(e: WheelEvent) {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    e.preventDefault();

    const rect = viewport!.getBoundingClientRect();
    const mx = e.clientX - rect.left;
    const my = e.clientY - rect.top;
    const delta = e.deltaY > 0 ? 0.9 : 1.1;

    camera.set(
      zoomCameraAtPoint(
        cam,
        { x: mx, y: my },
        delta
      )
    );
  }

  function onPointerDown(e: PointerEvent) {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    if (e.button === 1 || (e.button === 0 && e.altKey && !(e.target as HTMLElement).closest('.pin'))) {
      panning = true;
      panStart = { x: e.clientX, y: e.clientY, camX: cam.x, camY: cam.y };
      return;
    }
    if (e.button === 0 && !(e.target as HTMLElement).closest('.node')) {
      selectNodes(new Set());
      ctx = null;
    }
  }

  function onPointerMove(e: PointerEvent) {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    if (annotationGesture) {
      const gesture = annotationGesture;
      const deltaX = (e.clientX - gesture.pointerX) / gesture.zoom;
      const deltaY = (e.clientY - gesture.pointerY) / gesture.zoom;

      if (gesture.mode === 'move') {
        updateGraphAnnotation(gesture.id, {
          x: gesture.originX + deltaX,
          y: gesture.originY + deltaY
        });
      } else {
        updateGraphAnnotation(gesture.id, {
          width: gesture.originWidth + deltaX,
          height: gesture.originHeight + deltaY
        });
      }
      return;
    }

    if (panning) {
      camera.set({
        ...cam,
        x: panStart.camX + (e.clientX - panStart.x),
        y: panStart.camY + (e.clientY - panStart.y)
      });
      return;
    }

    // ========================================================================
    // MOVE SELECTED NODES
    // ========================================================================

    if (dragging && draggedNodeIds.size > 0) {
      // Получаем полное смещение от исходного положения мыши.
      // Используем Zoom, сохранённый в момент начала перетаскивания.
      const rawDx =
        (e.clientX - dragPointerOrigin.x) / dragOriginZoom;

      const rawDy =
        (e.clientY - dragPointerOrigin.y) / dragOriginZoom;

      const canvasSettings = $appSettings.blueprintCanvas;

      let nextDx = rawDx;
      let nextDy = rawDy;

      // ---------------------------------------------------------------
      // SNAP TO GRID
      // ---------------------------------------------------------------

      if (canvasSettings.snapToGrid) {
        const gridSize = Math.max(
          1,
          canvasSettings.gridSize
        );

        // Определяем целевую позицию опорной ноды.
        // Остальные ноды получают такое же смещение,
        // поэтому структура выделенной группы не деформируется.
        const snappedX =
          Math.round(
            (dragAnchorOrigin.x + rawDx) / gridSize
          ) * gridSize;

        const snappedY =
          Math.round(
            (dragAnchorOrigin.y + rawDy) / gridSize
          ) * gridSize;

        nextDx = snappedX - dragAnchorOrigin.x;
        nextDy = snappedY - dragAnchorOrigin.y;
      }

      // moveNodes принимает относительное смещение.
      // Вычитаем уже применённое, чтобы не накапливать ошибку.
      const deltaX = nextDx - dragApplied.x;
      const deltaY = nextDy - dragApplied.y;

      if (
        Math.abs(deltaX) > 0.0001 ||
        Math.abs(deltaY) > 0.0001
      ) {
        moveNodes(
          draggedNodeIds,
          deltaX,
          deltaY
        );
      }

      dragApplied = {
        x: nextDx,
        y: nextDy
      };
    }

    if ($linking) {
      linking.update((l) => (l ? { ...l, mouseX: e.clientX, mouseY: e.clientY } : null));
    }
  }

  /**
   * Завершает перемещение и фиксирует одну Undo-транзакцию.
   */
  function onPointerUp(): void {
    panning = false;
    dragging = false;

    if (annotationGesture) {
      annotationGesture = null;
      endVisualHistoryTransaction();
    }

    draggedNodeIds = new Set<string>();

    dragApplied = {
      x: 0,
      y: 0
    };

    if (dragHistoryActive) {
      dragHistoryActive = false;

      endVisualHistoryTransaction();
    }
  }

  /**
   * Завершает перемещение и забывает последний курсор,
   * если он вышел за пределы рабочей области.
   */
  function onPointerLeave() {
    lastPointerClient = null;
    onPointerUp();
  }
  
  function onDragOver(e: DragEvent) {
    if (e.dataTransfer?.types.includes('application/x-samp-fn')) {
      e.preventDefault();
      e.dataTransfer.dropEffect = 'copy';
    }
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    const id = e.dataTransfer?.getData('application/x-samp-fn');
    if (!id || !viewport) return;
    const w = screenToWorld(e.clientX, e.clientY);
    addFunctionCall(id, w.x, w.y);
  }

  /**
   * Выравнивает или распределяет выбранные узлы по фактическим размерам DOM.
   * Все изменения объединяются в одну Undo-транзакцию.
   */
  function applyNodeAlignment(action: NodeAlignmentAction): void {
    const menu = alignmentMenu;
    if (!menu || menu.nodeIds.length < 2) return;

    const selected = graph.nodes.filter((node) => menu.nodeIds.includes(node.id));
    const measurements = selected.map((node) => {
      const element = viewport?.querySelector<HTMLElement>(
        `.node[data-node-id="${CSS.escape(node.id)}"]`
      );
      return {
        node,
        width: Math.max(1, element?.offsetWidth ?? 180),
        height: Math.max(1, element?.offsetHeight ?? 90)
      };
    });
    if (measurements.length < 2) return;

    const minX = Math.min(...measurements.map((item) => item.node.x));
    const minY = Math.min(...measurements.map((item) => item.node.y));
    const maxRight = Math.max(...measurements.map((item) => item.node.x + item.width));
    const maxBottom = Math.max(...measurements.map((item) => item.node.y + item.height));
    const centerX = (minX + maxRight) / 2;
    const centerY = (minY + maxBottom) / 2;
    const positions = new Map<string, { x: number; y: number }>();

    for (const item of measurements) {
      positions.set(item.node.id, { x: item.node.x, y: item.node.y });
    }

    if (action === 'left' || action === 'right' || action === 'center-x') {
      for (const item of measurements) {
        const x = action === 'left'
          ? minX
          : action === 'right'
            ? maxRight - item.width
            : centerX - item.width / 2;
        positions.set(item.node.id, { x, y: item.node.y });
      }
    } else if (action === 'top' || action === 'bottom' || action === 'center-y') {
      for (const item of measurements) {
        const y = action === 'top'
          ? minY
          : action === 'bottom'
            ? maxBottom - item.height
            : centerY - item.height / 2;
        positions.set(item.node.id, { x: item.node.x, y });
      }
    } else if (action === 'distribute-horizontal' || action === 'distribute-vertical') {
      if (measurements.length < 3) return;
      const horizontal = action === 'distribute-horizontal';
      const ordered = [...measurements].sort((a, b) => horizontal
        ? a.node.x - b.node.x
        : a.node.y - b.node.y
      );
      const totalSize = ordered.reduce((sum, item) => sum + (horizontal ? item.width : item.height), 0);
      const firstStart = horizontal ? ordered[0].node.x : ordered[0].node.y;
      const last = ordered[ordered.length - 1];
      const lastEnd = horizontal ? last.node.x + last.width : last.node.y + last.height;
      const gap = (lastEnd - firstStart - totalSize) / (ordered.length - 1);
      let cursor = firstStart;
      for (const item of ordered) {
        positions.set(item.node.id, horizontal
          ? { x: cursor, y: item.node.y }
          : { x: item.node.x, y: cursor }
        );
        cursor += (horizontal ? item.width : item.height) + gap;
      }
    }

    beginVisualHistoryTransaction();
    try {
      for (const item of measurements) {
        const next = positions.get(item.node.id);
        if (!next) continue;
        const dx = next.x - item.node.x;
        const dy = next.y - item.node.y;
        if (Math.abs(dx) > 0.001 || Math.abs(dy) > 0.001) {
          moveNodes(new Set([item.node.id]), dx, dy);
        }
      }
    } finally {
      endVisualHistoryTransaction();
    }

    alignmentMenu = null;
    assistantStatus = 'Выравнивание узлов выполнено.';
    scheduleWireGeometryRefresh();
  }

  function runNodeContextAction(action: NodeContextAction): void {
    const menu = nodeContextMenu;
    if (!menu) return;

    if (action === 'collapse-nodes') {
      const result = collapseSelectedNodesToNodes();
      assistantStatus = result.message;
      if (result.ok) scheduleWireGeometryRefresh();
    } else if (action === 'collapse-macro') {
      const result = collapseSelectedNodesToMacro();
      assistantStatus = result.message;
      if (result.ok) scheduleWireGeometryRefresh();
    } else if (action === 'expand-node') {
      const result = expandSelectedCollapsedNode();
      assistantStatus = result.message;
      if (result.ok) scheduleWireGeometryRefresh();
    } else if (action === 'collapse-function') {
      const result = collapseSelectedNodesToFunction();
      assistantStatus = result.message;
      if (result.ok) scheduleWireGeometryRefresh();
    } else if (action === 'delete') {
      deleteSelected();
      assistantStatus = 'Выбранные ноды удалены.';
    } else if (action === 'cut') {
      const copied = copySelectedVisualNodes();
      if (copied > 0) {
        deleteSelected();
        assistantStatus = `Вырезано нод: ${copied}.`;
      }
    } else if (action === 'copy') {
      const copied = copySelectedVisualNodes();
      assistantStatus = copied > 0
        ? `Скопировано нод: ${copied}.`
        : 'Выбранные ноды нельзя скопировать.';
    } else if (action === 'duplicate') {
      const duplicated = duplicateSelectedVisualNodes();
      assistantStatus = duplicated > 0
        ? `Дублировано нод: ${duplicated}.`
        : 'Не удалось дублировать выбранные ноды.';
    } else if (action === 'refresh') {
      const refreshed = refreshSelectedNodes();
      assistantStatus = refreshed > 0
        ? `Обновлено нод: ${refreshed}. Устаревшие связи удалены.`
        : 'Для выбранных нод нет актуальных шаблонов обновления.';
      scheduleWireGeometryRefresh();
    } else if (action === 'break-links') {
      const removed = breakSelectedNodeLinks();
      assistantStatus = removed > 0
        ? `Разорвано соединений: ${removed}.`
        : 'У выбранных нод нет соединений.';
      scheduleWireGeometryRefresh();
    } else if (action === 'toggle-breakpoint') {
      const nodeIds = menu.nodeIds;
      let enabledCount = 0;
      for (const nodeId of nodeIds) {
        if (toggleVisualBreakpoint($currentView, nodeId)) enabledCount++;
      }
      assistantStatus = enabledCount > 0
        ? `Добавлено точек останова: ${enabledCount}.`
        : 'Точки останова сняты.';
    } else if (action === 'add-breakpoint') {
      let addedCount = 0;
      for (const nodeId of menu.nodeIds) {
        if (addVisualBreakpoint($currentView, nodeId)) addedCount++;
      }
      assistantStatus = addedCount > 0
        ? `Добавлено точек останова: ${addedCount}.`
        : 'У выбранных нод уже есть точки останова.';
    } else if (action === 'alignment') {
      if (menu.nodeIds.length > 1) {
        alignmentMenu = { x: menu.x, y: menu.y, nodeIds: menu.nodeIds };
      }
    }

    nodeContextMenu = null;
  }

  function onContextMenu(e: MouseEvent): void {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    e.preventDefault();

    pinSpawnCtx = null;
    pinContextMenu = null;
    ctx = null;

    const target = e.target instanceof Element
      ? e.target
      : null;

    const nodeElement = target?.closest<HTMLElement>('.node[data-node-id]');
    if (nodeElement) {
      const nodeId = nodeElement.dataset.nodeId;
      if (!nodeId) return;

      // ПКМ по уже выделенной ноде сохраняет мультивыбор, иначе выбирает только её.
      if (!$selectedNodeIds.has(nodeId)) {
        selectNodes(new Set([nodeId]));
      }
      const nodeIds = [...$selectedNodeIds];
      alignmentMenu = null;
      nodeContextMenu = { x: e.clientX, y: e.clientY, nodeIds };
      return;
    }
    alignmentMenu = null;
    nodeContextMenu = null;

    // Проверяем, находится ли курсор над существующим Wire.
    const wireElement = target?.closest(
      '[data-connection-id]'
    );

    const connectionId =
      wireElement?.getAttribute('data-connection-id') ??
      undefined;

    const worldPosition = screenToWorld(
      e.clientX,
      e.clientY
    );

    ctx = {
      x: e.clientX,
      y: e.clientY,

      worldX: worldPosition.x,
      worldY: worldPosition.y,

      ...(connectionId
        ? { connectionId }
        : {})
    };
  }

  function selectNode(node: GNode, e: MouseEvent) {
    if (e.shiftKey) {
      // additive toggle
      selectNodes(new Set([node.id]), true);
    } else if (!$selectedNodeIds.has(node.id)) {
      // new single selection
      selectNodes(new Set([node.id]), false);
    }
    // if already selected without shift — keep multi-selection for group drag
    ctx = null;
  }

  /**
   * Начинает перемещение ноды или группы выделенных нод.
   *
   * Опорная нода нужна для группового Snap To Grid:
   * все остальные узлы сохраняют исходное взаимное расположение.
   */
  function startDrag(
    e: MouseEvent,
    node: GNode
  ): void {
    if (e.button !== 0) {
      return;
    }

    // Одна операция перемещения должна создавать одну Undo-запись.
    if (!dragHistoryActive) {
      beginVisualHistoryTransaction();
      dragHistoryActive = true;
    }

    // Если нода входит в выделение, перемещаем всю группу.
    // Если Shift-клик снял выделение с неё, перемещаем только эту ноду.
    draggedNodeIds = $selectedNodeIds.has(node.id)
      ? new Set($selectedNodeIds)
      : new Set([node.id]);

    // Выбираем первую существующую ноду группы в активном графе.
    const anchorNode =
      graph.nodes.find((item) => draggedNodeIds.has(item.id)) ?? node;

    dragPointerOrigin = {
      x: e.clientX,
      y: e.clientY
    };

    dragAnchorOrigin = {
      x: anchorNode.x,
      y: anchorNode.y
    };

    dragOriginZoom = Math.max(cam.zoom, 0.25);

    dragApplied = {
      x: 0,
      y: 0
    };

    dragging = true;
  }

  function pinDown(
    e: MouseEvent,
    node: GNode,
    pin: Pin
  ): void {
    e.preventDefault();
    e.stopPropagation();

    // ========================================================================
    // RECONNECT EXISTING WIRE
    // ========================================================================

    if (pendingWireReconnect) {
      const pending = pendingWireReconnect;

      const reconnected = reconnectConnectionEndpoint(
        pending.connectionId,
        pending.endpoint,
        node.id,
        pin.id
      );

      if (reconnected) {
        pendingWireReconnect = null;

        assistantStatus =
          'Соединение успешно переподключено.';

        ctx = null;
      } else {
        const expectedPin =
          pending.endpoint === 'source'
            ? 'Output'
            : 'Input';

        assistantStatus =
          `Выбери ${expectedPin} с таким же типом данных. ` +
          'Занятый Input нельзя перезаписать.';
      }

      return;
    }

    // ========================================================================
    // ALT + LMB — DISCONNECT PIN
    // ========================================================================

    if (e.altKey) {
      disconnectPin(node.id, pin.id);
      return;
    }

    // ========================================================================
    // START WIRE DRAGGING
    // ========================================================================

    const projectState = get(project);
    const linkedVariable = node.kind === 'var_get' || node.kind === 'var_set'
      ? [
          ...projectState.globals,
          ...projectState.functions.flatMap((fn) => fn.localVariables)
        ].find((variable) => variable.id === node.varId)
      : undefined;
    const isArrayHandle = pin.containerKind === 'array' ||
      (node.kind.startsWith('array_') && pin.name.toLowerCase() === 'array') ||
      linkedVariable?.containerKind === 'array' ||
      (linkedVariable?.containerKind === undefined &&
        Number.isInteger(linkedVariable?.arrayCapacity) &&
        (linkedVariable?.arrayCapacity ?? 0) > 0);

    const origin: PinDragOrigin = {
      nodeId: node.id,
      pinId: pin.id,
      pinType: pin.type,
      direction: pin.direction,
      ...(isArrayHandle ? { containerKind: 'array' as const } : {})
    };

    linking.set({
      fromNode: node.id,
      fromPin: pin.id,

      pinType: pin.type,
      direction: pin.direction,

      mouseX: e.clientX,
      mouseY: e.clientY
    });

    const onUp = (event: PointerEvent) => {
      window.removeEventListener(
        'pointerup',
        onUp
      );

      const activeLink = $linking;

      const element = document.elementFromPoint(
        event.clientX,
        event.clientY
      ) as HTMLElement | null;

      // ----------------------------------------------------------------------
      // DROP ON ANOTHER PIN
      // ----------------------------------------------------------------------

      const pinElement = element?.closest(
        '[data-pin]'
      ) as HTMLElement | null;

      const nodeElement = pinElement?.closest(
        '.node'
      ) as HTMLElement | null;

      if (
        pinElement &&
        nodeElement &&
        activeLink
      ) {
        const targetNodeId =
          nodeElement.dataset.nodeId;

        const targetPinId =
          pinElement.dataset.pin;

        if (targetNodeId && targetPinId) {
          tryConnect(
            activeLink.fromNode,
            activeLink.fromPin,
            targetNodeId,
            targetPinId
          );
        }

        linking.set(null);

        return;
      }

      // ----------------------------------------------------------------------
      // DROP ON EMPTY CANVAS — OPEN COMPATIBLE NODE MENU
      // ----------------------------------------------------------------------

      if (activeLink && viewport) {
        const rect = viewport.getBoundingClientRect();

        const insideCanvas =
          event.clientX >= rect.left &&
          event.clientX <= rect.right &&
          event.clientY >= rect.top &&
          event.clientY <= rect.bottom;

        const overNode = Boolean(
          element?.closest('.node')
        );

        const overToolbar = Boolean(
          element?.closest('.graph-toolbar')
        );

        if (
          insideCanvas &&
          !overNode &&
          !overToolbar
        ) {
          const world = screenToWorld(
            event.clientX,
            event.clientY
          );

          // Открываем меню вместо обрыва соединения.
          pinSpawnCtx = {
            x: event.clientX,
            y: event.clientY,

            worldX: world.x,
            worldY: world.y,

            origin
          };

          ctx = null;
          pinContextMenu = null;
        }
      }

      // Временный провод убираем только после обработки drop.
      linking.set(null);
    };

    window.addEventListener(
      'pointerup',
      onUp
    );
  }

  /**
   * Получает точный центр настоящего HTML-пина.
   *
   * DOMRect учитывает:
   * - реальный размер Node;
   * - размеры текста;
   * - количество Pins;
   * - значения Input Controls;
   * - текущий Zoom;
   * - положение Camera.
   *
   * SVG находится внутри того же transformed World.
   * Поэтому экранные координаты переводятся обратно
   * в систему координат World через screenToWorld().
   */
  function getPinWorldPosition(
    nodeId: string,
    pinId: string
  ): WirePoint | null {
    if (!viewport) {
      return null;
    }

    const element = findPinElement(viewport, nodeId, pinId);

    if (!element) {
      return null;
    }

    const rect = element.getBoundingClientRect();

    return screenToWorld(
      rect.left + rect.width / 2,
      rect.top + rect.height / 2
    );
  }

  /**
   * Создаёт SVG Path для последовательности точек
   * с настройкой скругления углов.
   */
  /**
   * Строит маршрут соединения согласно настройкам Blueprint.
   *
   * Bezier:
   *   Плавная кривая.
   *
   * Manhattan:
   *   Горизонтальные и вертикальные сегменты.
   *
   * Subway:
   *   Диагональные участки 45° и прямые участки.
   */
  function buildWirePath(
    start: WirePoint,
    end: WirePoint
  ): string {
    return routeWirePath(
      start,
      end,
      $appSettings.blueprintWires,
      cam.zoom
    );
  }

  /**
   * Пересчитывает геометрию всех соединений.
   *
   * Точки начала и конца считываются с реальных DOM Pins.
   */
  function refreshWireGeometry(): void {
    if (!viewport) {
      return;
    }

    const next: Record<string, string> = {};

    for (const connection of graph.connections) {
      const start = getPinWorldPosition(
        connection.fromNode,
        connection.fromPin
      );

      const end = getPinWorldPosition(
        connection.toNode,
        connection.toPin
      );

      if (!start || !end) {
        continue;
      }

      next[connection.id] = buildWirePath(
        start,
        end
      );
    }

    wirePaths = next;
  }

  /**
   * Объединяет множество обновлений в один пересчёт за кадр.
   */
  function scheduleWireGeometryRefresh(): void {
    if (!viewport) {
      return;
    }

    if (wireMeasureFrame !== null) {
      cancelAnimationFrame(wireMeasureFrame);
    }

    wireMeasureFrame = requestAnimationFrame(() => {
      wireMeasureFrame = null;

      refreshWireGeometry();
    });
  }

  // Пересчитываем соединения при:
  // - перемещении Node;
  // - изменении Pin;
  // - изменении размера Node;
  // - смене графа;
  // - перемещении Camera;
  // - изменении Zoom;
  // - изменении настроек линий.
  $effect(() => {
    const layoutRevision = graph.nodes
      .map((node) => {
        const pins = node.pins
          .map((pin) =>
            `${pin.id}:${pin.name}:${pin.direction}:${pin.type}`
          )
          .join(',');

        return [
          node.id,
          node.x,
          node.y,
          node.title,
          node.subtitle ?? '',
          pins,
          JSON.stringify(node.pinValues ?? {})
        ].join(':');
      })
      .join('|');

    const connectionRevision = graph.connections
      .map((connection) =>
        [
          connection.id,
          connection.fromNode,
          connection.fromPin,
          connection.toNode,
          connection.toPin
        ].join(':')
      )
      .join('|');

    const cameraRevision =
      `${cam.x}:${cam.y}:${cam.zoom}`;

    const wireSettings = $appSettings.blueprintWires;

    // Читаем все параметры, чтобы изменение любого из них
    // инициировало пересчёт геометрии.
    void layoutRevision;
    void connectionRevision;
    void cameraRevision;
    void wireSettings.style;
    void wireSettings.thickness;
    void wireSettings.cornerRadius;
    void wireSettings.leadLength;
    void wireSettings.opacity;

    // Оформление нод меняет реальные DOM-размеры пинов.
    // После настройки ширины, плотности или размера пина
    // заново измеряем координаты всех подключений.
    const nodeSettings = $appSettings.blueprintNodes;

    void nodeSettings.style;
    void nodeSettings.density;
    void nodeSettings.cornerRadius;
    void nodeSettings.minWidth;
    void nodeSettings.pinSize;
    void nodeSettings.showCategory;
    void nodeSettings.showSubtitles;
    void nodeSettings.showPinLabels;
    void nodeSettings.showShadows;

    scheduleWireGeometryRefresh();
  });

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;

      // Не перехватываем сочетания в полях редактирования.
      const editingText = Boolean(
        target?.closest(
          'input, textarea, select, [contenteditable="true"]'
        )
      );

      if (editingText) {
        return;
      }

      const shortcut = e.ctrlKey || e.metaKey;

      // e.code определяет физическую клавишу и не зависит
      // от активной языковой раскладки Windows.
      const code = e.code;

      // ======================================================================
      // CTRL+SHIFT+L — AUTOMATIC NODE FORMATTING
      // ======================================================================

      if (
        shortcut &&
        e.shiftKey &&
        code === 'KeyL'
      ) {
        e.preventDefault();

        autoArrangeGraph();

        return;
      }

      // ======================================================================
      // CTRL+C — COPY
      // ======================================================================

      if (shortcut && code === 'KeyC') {
        const copied = copySelectedVisualNodes();

        if (copied > 0) {
          e.preventDefault();
        }

        return;
      }

      // ======================================================================
      // CTRL+V — PASTE AT CURSOR
      // ======================================================================

      if (shortcut && code === 'KeyV') {
        const anchor = getPasteAnchorWorld();

        const pasted = anchor
          ? pasteVisualNodes(anchor)
          : pasteVisualNodes();

        if (pasted > 0) {
          e.preventDefault();
        }

        return;
      }

      // ======================================================================
      // CTRL+D — DUPLICATE
      // ======================================================================

      if (shortcut && code === 'KeyD') {
        const duplicated = duplicateSelectedVisualNodes();

        if (duplicated > 0) {
          e.preventDefault();
        }

        return;
      }

      // ======================================================================
      // DELETE
      // ======================================================================

      if (
        code === 'Delete' ||
        code === 'Backspace'
      ) {
        e.preventDefault();
        deleteSelected();
        return;
      }

      // ======================================================================
      // ESCAPE
      // ======================================================================

      if (code === 'Escape') {
        ctx = null;

        pinSpawnCtx = null;
        pinContextMenu = null;

        linking.set(null);

        pendingWireReconnect = null;

        assistantStatus = '';

        selectNodes(new Set());

        return;
      }

      // ======================================================================
      // CTRL+A — SELECT ALL
      // ======================================================================

      if (shortcut && code === 'KeyA') {
        e.preventDefault();

        selectNodes(
          new Set(graph.nodes.map((node) => node.id))
        );
      }
    };

    window.addEventListener('keydown', onKey);

    // Размер Canvas тоже влияет на положение пинов на экране.
    const resizeObserver = new ResizeObserver(() => {
      scheduleWireGeometryRefresh();
    });

    if (viewport) {
      resizeObserver.observe(viewport);
    }

    window.addEventListener(
      'resize',
      scheduleWireGeometryRefresh
    );

    scheduleWireGeometryRefresh();

    return () => {
      window.removeEventListener('keydown', onKey);

      window.removeEventListener(
        'resize',
        scheduleWireGeometryRefresh
      );

      resizeObserver.disconnect();

      if (wireMeasureFrame !== null) {
        cancelAnimationFrame(wireMeasureFrame);
        wireMeasureFrame = null;
      }
    };
  });

  const linkPreview = $derived.by(() => {
    const activeLink = $linking;

    if (!activeLink || !viewport) {
      return null;
    }

    const fromNode = graph.nodes.find(
      (node) => node.id === activeLink.fromNode
    );

    if (!fromNode) {
      return null;
    }

    const pin = fromNode.pins.find(
      (item) => item.id === activeLink.fromPin
    );

    if (!pin) {
      return null;
    }

    // Реальные координаты исходного DOM-пина.
    const anchor = getPinWorldPosition(
      fromNode.id,
      pin.id
    );

    if (!anchor) {
      return null;
    }

    // Координаты конца временного соединения.
    const cursor = screenToWorld(
      activeLink.mouseX,
      activeLink.mouseY
    );

    return {
      a: anchor,
      b: cursor,
      color: PIN_COLORS[activeLink.pinType]
    };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="viewport"
  bind:this={viewport}
  onwheel={onWheel}
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  onpointerleave={onPointerLeave}
  oncontextmenu={onContextMenu}
  ondragover={onDragOver}
  ondrop={onDrop}
>
  <!-- ====================================================================== -->
  <!-- BLUEPRINT EDITOR TOOLBAR                                               -->
  <!-- ====================================================================== -->



  {#if $nestedGraphPath.length > 0}
    <nav class="nested-breadcrumb" aria-label="Навигация по вложенным графам">
      {#each nestedBreadcrumbs as item, index (item.depth)}
        {#if index > 0}<span class="breadcrumb-separator">›</span>{/if}
        <button
          type="button"
          class:current={index === nestedBreadcrumbs.length - 1}
          aria-current={index === nestedBreadcrumbs.length - 1 ? 'page' : undefined}
          onclick={() => {
            navigateNestedGraph(item.depth);
            selectNodes(new Set());
            camera.set({ x: 0, y: 0, zoom: 1 });
            scheduleWireGeometryRefresh();
          }}
        >{item.label}</button>
      {/each}
      <button
        type="button"
        class="breadcrumb-close"
        aria-label="Закрыть вложенный граф"
        title="Вернуться в корневой граф"
        onclick={() => {
          resetNestedGraphPath();
          selectNodes(new Set());
          camera.set({ x: 0, y: 0, zoom: 1 });
          scheduleWireGeometryRefresh();
        }}
      >×</button>
    </nav>
  {/if}

  <GraphToolbar
    compactLayout={compactLayout}
    nodeCount={graph.nodes.length}
    selectedNodeCount={$selectedNodeIds.size}
    pendingWireReconnect={pendingWireReconnect}
    assistantStatus={assistantStatus}
    onAutoArrange={autoArrangeGraph}
    onCompactLayoutChange={(value) => {
      compactLayout = value;
    }}
    onDuplicateConnections={duplicateSelectedConnectionsAction}
    onCancelReconnect={() => {
      pendingWireReconnect = null;
      assistantStatus = '';
    }}
  />

  <div class="annotation-toolbar" aria-label="Blueprint annotations">
    <button type="button" onclick={() => addGraphAnnotation('comment')}>+ Comment</button>
    <button type="button" onclick={() => addGraphAnnotation('region')}>+ Region</button>
  </div>

  <div class="world" style="transform: translate({cam.x}px, {cam.y}px) scale({cam.zoom})">

    <!-- Размер визуальной сетки соответствует настройке Blueprint Canvas. -->
    <div
      class="grid"
      style={`background-size: ${$appSettings.blueprintCanvas.gridSize}px ${$appSettings.blueprintCanvas.gridSize}px;`}
    ></div>

    {#each (graph.annotations ?? []) as annotation (annotation.id)}
      <div
        class="graph-annotation"
        class:region={annotation.kind === 'region'}
        style={'left:' + annotation.x + 'px;top:' + annotation.y + 'px;width:' + annotation.width + 'px;height:' + annotation.height + 'px;--annotation-color:' + getAnnotationColor(annotation.color) + ';'}
        aria-label={annotation.kind + ': ' + annotation.title}
      >
        <div
          class="annotation-header"
          onpointerdown={(event) => startAnnotationGesture(event, annotation, 'move')}
        >
          <input class="annotation-title-input" aria-label="Annotation title" value={annotation.title} onpointerdown={(event) => event.stopPropagation()} oninput={(event) => updateGraphAnnotation(annotation.id, { title: event.currentTarget.value })} />
          <button type="button" class="annotation-delete" aria-label="Delete annotation" onpointerdown={(event) => event.stopPropagation()} onclick={() => deleteGraphAnnotation(annotation.id)}>×</button>
        </div>
        {#if annotation.text}
          <textarea class="annotation-text" aria-label="Annotation text" value={annotation.text} onpointerdown={(event) => event.stopPropagation()} oninput={(event) => updateGraphAnnotation(annotation.id, { text: event.currentTarget.value })}></textarea>
        {/if}
        <button
          type="button"
          class="annotation-resize-handle"
          aria-label="Resize annotation"
          onpointerdown={(event) => startAnnotationGesture(event, annotation, 'resize')}
        ></button>
      </div>
    {/each}

    <GraphWireLayer
      connections={graph.connections}
      nodes={graph.nodes}
      wirePaths={wirePaths}
      pinColors={PIN_COLORS}
      thickness={$appSettings.blueprintWires.thickness}
      opacity={$appSettings.blueprintWires.opacity}
      zoom={cam.zoom}
      {linkPreview}
      buildPath={buildWirePath}
    />

    {#each graph.nodes as node (node.id)}
      <GraphNode
        onPinContextMenu={(e, pin) =>
          openPinContextMenu(e, node, pin)
        }

        onAddInput={(nodeId) => {
          const pinId = addDynamicMathInput(nodeId);

          assistantStatus = pinId
            ? 'Добавлен новый входной параметр.'
            : 'Невозможно добавить ещё один параметр.';
        }}

        {node}
        selected={$selectedNodeIds.has(node.id)}
        breakpoint={hasVisualBreakpoint($currentView, node.id)}
        diagnostics={diagnosticsByNode.get(node.id) ?? []}
        onSelect={(e) => selectNode(node, e)}
        onDragStart={(event) => startDrag(event, node)}
        onPinDown={(e, pin) => pinDown(e, node, pin)}
        onOpenFunction={(fnId) => focusFunction(fnId)}
        onOpenNested={(nodeId) => {
          openNestedGraph(nodeId);
          selectNodes(new Set());
          camera.set({ x: 0, y: 0, zoom: 1 });
          assistantStatus = 'Открыт вложенный граф.';
          scheduleWireGeometryRefresh();
        }}
      />
    {/each}
  </div>

  <div class="hint">
    Shift+клик — мультивыбор · Ctrl+A — все ·
    Ctrl+C/V — копировать/вставить · Ctrl+D — дублировать ·
    Ctrl+Shift+L — авто-раскладка ·
    Delete — удалить · Alt+ЛКМ на пин — отсоединить ·
    ПКМ по выделенным нодам — выравнивание · ПКМ на проводе — Wire Assistant ·
    СКМ/Alt — перемещение
  </div>
</div>

{#if pinSpawnCtx}
  <button
    class="spawn-menu-backdrop"
    type="button"
    aria-label="Закрыть меню совместимых узлов"
    tabindex="-1"
    onclick={() => {
      pinSpawnCtx = null;
    }}
  ></button>

  <SpawnNodeMenu
    x={pinSpawnCtx.x}
    y={pinSpawnCtx.y}

    worldX={pinSpawnCtx.worldX}
    worldY={pinSpawnCtx.worldY}

    origin={pinSpawnCtx.origin}

    onClose={() => {
      pinSpawnCtx = null;
    }}

    onSelect={selectSpawnNode}
  />
{/if}

{#if pinContextMenu && pinContextNode && pinContextPin}
  <button
    class="pin-context-backdrop"
    type="button"
    aria-label="Закрыть меню пина"
    tabindex="-1"
    onclick={() => {
      pinContextMenu = null;
    }}
  ></button>

  <div
    class="pin-context-menu"
    role="group"
    aria-label="Действия с пином"
    style={`left: ${pinContextMenu.x}px; top: ${pinContextMenu.y}px`}
    onpointerdown={(event) => event.stopPropagation()}
  >
    <div class="pin-context-title">
      {pinContextPin.name}
    </div>

    {#if pinContextPin.dynamic}
      <button
        type="button"
        class="pin-context-action danger"
        onclick={removePinContextParameter}
      >
        <icon name="trash-2" size="13"></icon>
        Удалить параметр
      </button>
    {/if}

    {#if getNumericMathType(pinContextNode.kind)}
      <div class="pin-context-divider"></div>

      <div class="pin-context-section">
        Формат математической ноды
      </div>

      <button
        type="button"
        class="pin-context-action"
        onclick={() => formatPinContextNode('integer')}
      >
        <span class="format-type integer"></span>
        Format to Integer
      </button>

      <button
        type="button"
        class="pin-context-action"
        onclick={() => formatPinContextNode('float')}
      >
        <span class="format-type float"></span>
        Format to Float
      </button>
    {/if}

    {#if !pinContextPin.dynamic && !getNumericMathType(pinContextNode.kind)}
      <div class="pin-context-empty">
        Для этого пина нет дополнительных действий.
      </div>
    {/if}
  </div>
{/if}

{#if nodeContextMenu}
  <button
    class="alignment-menu-backdrop"
    type="button"
    aria-label="Закрыть контекстное меню ноды"
    tabindex="-1"
    onclick={() => (nodeContextMenu = null)}
  ></button>
  <NodeContextMenu
    x={nodeContextMenu.x}
    y={nodeContextMenu.y}
    nodeCount={nodeContextMenu.nodeIds.length}
    canExpand={nodeContextMenu.nodeIds.length === 1 && graph.nodes.some((node) => node.id === nodeContextMenu?.nodeIds[0] && (node.kind === 'collapsed_nodes' || node.kind === 'macro'))}
    breakpointCount={nodeContextMenu.nodeIds.filter((nodeId) => hasVisualBreakpoint($currentView, nodeId)).length}
    onClose={() => (nodeContextMenu = null)}
    onAction={runNodeContextAction}
  />
{/if}

{#if alignmentMenu}
  <button
    class="alignment-menu-backdrop"
    type="button"
    aria-label="Закрыть меню выравнивания"
    tabindex="-1"
    onclick={() => (alignmentMenu = null)}
  ></button>
  <NodeAlignmentMenu
    x={alignmentMenu.x}
    y={alignmentMenu.y}
    nodeCount={alignmentMenu.nodeIds.length}
    onClose={() => (alignmentMenu = null)}
    onAction={applyNodeAlignment}
  />
{/if}

{#if ctx}
  <button
    class="ctx-backdrop"
    type="button"
    aria-label="Закрыть контекстное меню"
    tabindex="-1"
    onclick={() => (ctx = null)}
  ></button>

  <ContextMenu
    x={ctx.x}
    y={ctx.y}

    worldX={ctx.worldX}
    worldY={ctx.worldY}

    connectionId={ctx.connectionId ?? null}

    onClose={() => {
      ctx = null;
    }}

    onSelectConnected={(connectionId) => {
      const count = selectConnectedNodes(
        connectionId
      );

      assistantStatus =
        `Выбрано связанных узлов: ${count}`;

      ctx = null;
    }}

    onReconnect={(connectionId, endpoint) => {
      pendingWireReconnect = {
        connectionId,
        endpoint
      };

      assistantStatus =
        endpoint === 'source'
          ? 'Выбери новый Output-пин.'
          : 'Выбери новый Input-пин.';

      ctx = null;
    }}

    onDeleteConnection={(connectionId) => {
      const deleted = deleteConnectionById(
        connectionId
      );

      assistantStatus = deleted
        ? 'Соединение удалено.'
        : 'Соединение уже отсутствует.';

      ctx = null;
    }}
  />
{/if}

<style>
  .viewport {
    flex: 1;
    position: relative;
    overflow: hidden;
    background: #0a0c10;
    cursor: default;
    min-height: 0;
  }
  .world {
    position: absolute;
    left: 0;
    top: 0;
    width: 1px;
    height: 1px;
    transform-origin: 0 0;
  }

  .grid {
    position: absolute;

    /* 6144 делится на все доступные размеры сетки. */
    left: -6144px;
    top: -6144px;

    width: 12288px;
    height: 12288px;

    background-image:
      linear-gradient(rgba(255, 122, 47, 0.035) 1px, transparent 1px),
      linear-gradient(90deg, rgba(255, 122, 47, 0.035) 1px, transparent 1px);

    background-size: 24px 24px;

    pointer-events: none;
  }

  .hint {
    position: absolute;
    left: 12px;
    bottom: 10px;
    font-size: 11px;
    color: #5c6573;
    pointer-events: none;
    z-index: 5;
  }
  /* ========================================================================
     PIN SPAWN MENU
     ======================================================================== */

  .spawn-menu-backdrop {
    position: fixed;
    inset: 0;
    z-index: 208;

    background: transparent;
  }

  /* ========================================================================
     PIN CONTEXT MENU
     ======================================================================== */

  .pin-context-backdrop {
    position: fixed;
    inset: 0;
    z-index: 218;

    background: transparent;
  }

  .pin-context-menu {
    position: fixed;
    z-index: 220;

    min-width: 210px;
    max-width: 280px;

    padding: 6px;

    background: #1a202b;

    border: 1px solid #3b4b60;
    border-radius: 8px;

    box-shadow:
      0 12px 36px rgba(0, 0, 0, 0.5);

    color: #e7edf5;
  }

  .pin-context-title {
    padding: 7px 9px;

    color: #c7d7e9;

    font-size: 11px;
    font-weight: 750;
  }

  .pin-context-section {
    padding: 7px 9px 4px;

    color: #8595aa;

    font-size: 9px;
    font-weight: 750;

    text-transform: uppercase;
    letter-spacing: 0.6px;
  }

  .pin-context-action {
    display: flex;
    align-items: center;
    gap: 8px;

    width: 100%;
    min-height: 31px;

    padding: 6px 9px;

    border: 1px solid transparent;
    border-radius: 5px;

    background: transparent;

    color: #d2deed;

    font-size: 11px;
    text-align: left;
  }

  .pin-context-action:hover {
    background: #2a384a;
    border-color: #455e7a;
    color: #ffffff;
  }

  .pin-context-action.danger {
    color: #ef9c9c;
  }

  .pin-context-action.danger:hover {
    background: rgba(220, 65, 65, 0.13);
    border-color: rgba(220, 65, 65, 0.3);
    color: #ffb6b6;
  }

  .pin-context-divider {
    height: 1px;
    margin: 4px 3px;

    background: #344154;
  }

  .format-type {
    width: 9px;
    height: 9px;

    flex-shrink: 0;

    border-radius: 50%;
  }

  .format-type.integer {
    background: #3dd68c;
  }

  .format-type.float {
    background: #3dd6b0;
  }

  .pin-context-empty {
    padding: 8px 9px;

    color: #8998ab;

    font-size: 10px;
    line-height: 1.4;
  }

  .alignment-menu-backdrop {
    position: fixed;
    inset: 0;
    z-index: 229;
    background: transparent;
  }

  .ctx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 199;
  }
  .annotation-toolbar {
    position: absolute; right: 14px; bottom: 14px; z-index: 40;
    display: flex; gap: 7px; padding: 6px;
    border: 1px solid rgba(126, 145, 170, 0.2); border-radius: 9px;
    background: rgba(18, 24, 33, 0.92); box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
  }
  .annotation-toolbar button {
    min-height: 28px; padding: 0 10px; border: 1px solid rgba(142, 160, 185, 0.24);
    border-radius: 6px; background: rgba(255, 255, 255, 0.045); color: #cbd5e1;
    font: inherit; font-size: 11px; cursor: pointer;
  }
  .annotation-toolbar button:hover { border-color: #c69b45; background: rgba(255,255,255,0.09); color: #fff; }
  .graph-annotation {
    position: absolute; z-index: 0; box-sizing: border-box; overflow: hidden; padding: 12px 14px;
    border: 1px solid color-mix(in srgb, var(--annotation-color) 72%, transparent);
    border-radius: 9px; background: color-mix(in srgb, var(--annotation-color) 10%, rgba(19,25,35,0.94));
    box-shadow: inset 3px 0 0 var(--annotation-color); pointer-events: auto;
  }
  .graph-annotation.region {
    border-style: dashed;
    background: color-mix(in srgb, var(--annotation-color) 5%, transparent);
    box-shadow: none;
    pointer-events: none;
  }
  .annotation-header {
    display: flex; align-items: center; gap: 6px;
    min-height: 22px; cursor: grab; touch-action: none;
  }
  .annotation-header:active { cursor: grabbing; }
  .annotation-header,
  .annotation-resize-handle { pointer-events: auto; }
  .annotation-resize-handle {
    position: absolute; right: 2px; bottom: 2px; z-index: 2;
    width: 14px; height: 14px; padding: 0;
    border: 0; border-right: 2px solid var(--annotation-color);
    border-bottom: 2px solid var(--annotation-color); border-radius: 0 0 3px 0;
    background: transparent; cursor: nwse-resize; touch-action: none;
  }
  .annotation-title-input {
    width: 100%; min-width: 0; padding: 2px 0; border: 0; outline: 0;
    background: transparent; color: var(--annotation-color); font: inherit;
    font-size: 12px; font-weight: 800;
  }
  .annotation-delete {
    flex: 0 0 auto; width: 20px; height: 20px; border: 0; border-radius: 4px;
    background: transparent; color: rgba(226,232,240,0.65); cursor: pointer;
  }
  .annotation-delete:hover { background: rgba(220,70,70,0.2); color: #ff9a9a; }
  .annotation-text {
    display: block; width: 100%; height: calc(100% - 28px); min-height: 54px;
    margin-top: 7px; padding: 0; resize: none; border: 0; outline: 0;
    background: transparent; color: rgba(219,228,240,0.78);
    font: inherit; font-size: 11px; line-height: 1.5;
  }

  .nested-breadcrumb {
    position: absolute;
    z-index: 45;
    top: 54px;
    left: 16px;
    display: flex;
    align-items: center;
    gap: 7px;
    max-width: min(72vw, 680px);
    padding: 6px 9px;
    overflow: hidden;
    color: #cbd5e1;
    background: rgba(15, 23, 42, 0.94);
    border: 1px solid rgba(148, 163, 184, 0.24);
    border-radius: 7px;
    box-shadow: 0 5px 18px rgba(0, 0, 0, 0.24);
  }

  .nested-breadcrumb button {
    min-width: 0;
    padding: 3px 5px;
    overflow: hidden;
    color: #aebed1;
    background: transparent;
    border: 0;
    border-radius: 4px;
    font: inherit;
    font-size: 11px;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }

  .nested-breadcrumb button:hover,
  .nested-breadcrumb button.current {
    color: #fff;
    background: rgba(96, 165, 250, 0.15);
  }

  .nested-breadcrumb .breadcrumb-separator {
    color: #64748b;
    font-size: 12px;
  }

  .nested-breadcrumb .breadcrumb-close {
    margin-left: 4px;
    color: #94a3b8;
    font-size: 17px;
  }
</style>
