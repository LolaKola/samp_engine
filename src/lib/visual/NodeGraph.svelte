<script lang="ts">
  import GraphNode from './GraphNode.svelte';

  import {
    visualNodeDiagnostics,
    type VisualNodeDiagnostic
  } from './diagnostics';

  import {
    pendingVisualNodeFocus,
    clearPendingVisualNodeFocus
  } from './editor-state';

  import ContextMenu from './ContextMenu.svelte';
  import SpawnNodeMenu from './SpawnNodeMenu.svelte';

  import {
    project,
    currentView,
    selectedNodeIds,
    camera,
    linking,
    getActiveGraph,
    applyActiveGraphLayout,
    moveNodes,
    deleteSelected,
    copySelectedVisualNodes,
    pasteVisualNodes,
    duplicateSelectedVisualNodes,
    tryConnect,
    selectNodes,
    disconnectPin,
    addFunctionCall,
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

  import LayoutGrid from '@lucide/svelte/icons/layout-grid';

  import { appSettings } from '$lib/stores/app';
  import { onMount } from 'svelte';

  // ============================================================================
  // BLUEPRINT WIRES
  // ============================================================================

  type WirePoint = {
    x: number;
    y: number;
  };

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

  const graph = $derived(getActiveGraph($project, $currentView));
  const cam = $derived($camera);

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

    const result = new Map<string, VisualNodeDiagnostic[]>();

    for (const diagnostic of $visualNodeDiagnostics) {
      if (
        diagnostic.graph_id !== activeGraphId ||
        !diagnostic.node_id
      ) {
        continue;
      }

      const current = result.get(diagnostic.node_id) ?? [];

      current.push(diagnostic);

      result.set(diagnostic.node_id, current);
    }

    return result;
  });

  function screenToWorld(sx: number, sy: number) {
    const rect = viewport!.getBoundingClientRect();
    return {
      x: (sx - rect.left - cam.x) / cam.zoom,
      y: (sy - rect.top - cam.y) / cam.zoom
    };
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
    const next = Math.min(2.5, Math.max(0.25, cam.zoom * delta));
    const wx = (mx - cam.x) / cam.zoom;
    const wy = (my - cam.y) / cam.zoom;
    camera.set({ zoom: next, x: mx - wx * next, y: my - wy * next });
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

  function onContextMenu(e: MouseEvent): void {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    e.preventDefault();

    pinSpawnCtx = null;
    pinContextMenu = null;

    const target = e.target instanceof Element
      ? e.target
      : null;

    // Не открываем меню Canvas поверх Node.
    if (target?.closest('.node')) {
      return;
    }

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

    const origin: PinDragOrigin = {
      nodeId: node.id,
      pinId: pin.id,
      pinType: pin.type,
      direction: pin.direction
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

    const elements = viewport.querySelectorAll<HTMLElement>(
      '[data-pin]'
    );

    for (const element of elements) {
      if (element.dataset.pin !== pinId) {
        continue;
      }

      const owner = element.closest<HTMLElement>(
        '[data-node-id]'
      );

      if (owner?.dataset.nodeId !== nodeId) {
        continue;
      }

      const rect = element.getBoundingClientRect();

      const screenCenterX =
        rect.left + rect.width / 2;

      const screenCenterY =
        rect.top + rect.height / 2;

      return screenToWorld(
        screenCenterX,
        screenCenterY
      );
    }

    return null;
  }

  /**
   * Создаёт SVG Path для последовательности точек
   * с настройкой скругления углов.
   */
  function roundedPolyline(
    points: WirePoint[],
    radius: number
  ): string {
    if (points.length < 2) {
      return '';
    }

    // Убираем повторяющиеся точки, чтобы не создавать
    // нулевые сегменты и некорректные SVG-команды.
    const compact = points.filter(
      (point, index) => {
        if (index === 0) {
          return true;
        }

        const previous = points[index - 1];

        return (
          Math.hypot(
            point.x - previous.x,
            point.y - previous.y
          ) > 0.001
        );
      }
    );

    if (compact.length < 2) {
      return `M ${compact[0].x} ${compact[0].y}`;
    }

    let path = `M ${compact[0].x} ${compact[0].y}`;

    for (
      let index = 1;
      index < compact.length - 1;
      index++
    ) {
      const previous = compact[index - 1];
      const current = compact[index];
      const next = compact[index + 1];

      const incomingLength = Math.hypot(
        current.x - previous.x,
        current.y - previous.y
      );

      const outgoingLength = Math.hypot(
        next.x - current.x,
        next.y - current.y
      );

      if (
        incomingLength < 0.001 ||
        outgoingLength < 0.001
      ) {
        path += ` L ${current.x} ${current.y}`;
        continue;
      }

      const corner = Math.min(
        radius,
        incomingLength / 2,
        outgoingLength / 2
      );

      if (corner <= 0.001) {
        path += ` L ${current.x} ${current.y}`;
        continue;
      }

      const incomingX =
        (current.x - previous.x) / incomingLength;

      const incomingY =
        (current.y - previous.y) / incomingLength;

      const outgoingX =
        (next.x - current.x) / outgoingLength;

      const outgoingY =
        (next.y - current.y) / outgoingLength;

      const before = {
        x: current.x - incomingX * corner,
        y: current.y - incomingY * corner
      };

      const after = {
        x: current.x + outgoingX * corner,
        y: current.y + outgoingY * corner
      };

      path +=
        ` L ${before.x} ${before.y}` +
        ` Q ${current.x} ${current.y}` +
        ` ${after.x} ${after.y}`;
    }

    const last = compact[compact.length - 1];

    path += ` L ${last.x} ${last.y}`;

    return path;
  }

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
    const settings = $appSettings.blueprintWires;

    const zoom = Math.max(cam.zoom, 0.25);

    // Переводим экранные настройки в координаты World.
    // Это сохраняет визуальный размер параметров при Zoom.
    const lead = settings.leadLength / zoom;

    const deltaX = end.x - start.x;
    const deltaY = end.y - start.y;

    const directionX = deltaX >= 0 ? 1 : -1;

    // ------------------------------------------------------------------------
    // BEZIER
    // ------------------------------------------------------------------------

    if (settings.style === 'bezier') {
      const control = Math.max(
        lead,
        Math.abs(deltaX) * 0.45
      );

      const controlStartX =
        start.x + directionX * control;

      const controlEndX =
        end.x - directionX * control;

      return [
        `M ${start.x} ${start.y}`,

        `C ${controlStartX} ${start.y}`,

        `${controlEndX} ${end.y}`,

        `${end.x} ${end.y}`
      ].join(' ');
    }

    // ------------------------------------------------------------------------
    // MANHATTAN — 90°
    // ------------------------------------------------------------------------

    if (settings.style === 'manhattan') {
      const leadDistance = Math.min(
        lead,
        Math.abs(deltaX) * 0.45
      );

      const sourceLeadX =
        start.x + directionX * leadDistance;

      const targetLeadX =
        end.x - directionX * leadDistance;

      const middleX =
        (sourceLeadX + targetLeadX) / 2;

      const points: WirePoint[] = [
        start,

        {
          x: sourceLeadX,
          y: start.y
        },

        {
          x: middleX,
          y: start.y
        },

        {
          x: middleX,
          y: end.y
        },

        {
          x: targetLeadX,
          y: end.y
        },

        end
      ];

      return roundedPolyline(
        points,
        settings.cornerRadius / zoom
      );
    }

    // ------------------------------------------------------------------------
    // SUBWAY — 45°
    // ------------------------------------------------------------------------

    const directionY = deltaY >= 0 ? 1 : -1;

    // Диагональ строго 45°:
    // горизонтальная и вертикальная составляющие равны.
    const diagonal = Math.min(
      lead,
      Math.abs(deltaX) / 3,
      Math.abs(deltaY) / 2
    );

    const sourceDiagonal: WirePoint = {
      x: start.x + directionX * diagonal,
      y: start.y + directionY * diagonal
    };

    const targetDiagonal: WirePoint = {
      x: end.x - directionX * diagonal,
      y: end.y - directionY * diagonal
    };

    const middleX = (
      sourceDiagonal.x + targetDiagonal.x
    ) / 2;

    const points: WirePoint[] = [
      start,

      sourceDiagonal,

      {
        x: middleX,
        y: sourceDiagonal.y
      },

      {
        x: middleX,
        y: targetDiagonal.y
      },

      targetDiagonal,

      end
    ];

    return roundedPolyline(
      points,
      settings.cornerRadius / zoom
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

  function getPin(nodeId: string, pinId: string): Pin | undefined {
    return graph.nodes.find((n) => n.id === nodeId)?.pins.find((p) => p.id === pinId);
  }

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

  <div class="graph-toolbar">
    <button
      type="button"
      class="layout-action"
      onpointerdown={(event) => event.stopPropagation()}
      onclick={autoArrangeGraph}
      disabled={graph.nodes.length < 2}
      title="Автоматически упорядочить узлы — Ctrl+Shift+L"
    >
      <LayoutGrid
        size={14}
        strokeWidth={1.9}
      />

      <span>Авто-раскладка</span>
    </button>

    <button
      type="button"
      class="layout-density"
      class:active={compactLayout}
      onpointerdown={(event) => event.stopPropagation()}
      aria-pressed={compactLayout}
      onclick={() => {
        compactLayout = !compactLayout;
      }}
      title="Переключить компактные интервалы"
    >
      Компактно
    </button>

    <button
      type="button"
      class="assistant-action"
      onpointerdown={(event) => event.stopPropagation()}
      onclick={duplicateSelectedConnectionsAction}
      disabled={$selectedNodeIds.size < 2}
      title="Копировать входящие связи первого выделенного узла на остальные однотипные узлы"
    >
      Копировать связи
    </button>

    {#if pendingWireReconnect}
      <div class="assistant-mode">
        <span>
          Выбери
          {pendingWireReconnect.endpoint === 'source'
            ? 'Output'
            : 'Input'}
          pin
        </span>

        <button
          type="button"
          class="assistant-cancel"
          onpointerdown={(event) => event.stopPropagation()}
          onclick={() => {
            pendingWireReconnect = null;
            assistantStatus = '';
          }}
        >
          Отмена
        </button>
      </div>

    {:else if assistantStatus}
      <span
        class="assistant-status"
        aria-live="polite"
      >
        {assistantStatus}
      </span>
    {/if}
  </div>

  <div class="world" style="transform: translate({cam.x}px, {cam.y}px) scale({cam.zoom})">

    <!-- Размер визуальной сетки соответствует настройке Blueprint Canvas. -->
    <div
      class="grid"
      style={`background-size: ${$appSettings.blueprintCanvas.gridSize}px ${$appSettings.blueprintCanvas.gridSize}px;`}
    ></div>

    <svg class="wires">
      {#each graph.connections as connection (connection.id)}
        {@const from = graph.nodes.find(
          (node) => node.id === connection.fromNode
        )}

        {@const to = graph.nodes.find(
          (node) => node.id === connection.toNode
        )}

        {@const fromPin = from && getPin(
          connection.fromNode,
          connection.fromPin
        )}

        {@const toPin = to && getPin(
          connection.toNode,
          connection.toPin
        )}

        {@const path = wirePaths[connection.id]}

        {#if from && to && fromPin && toPin && path}
          <path
            data-connection-id={connection.id}
            d={path}
            stroke={PIN_COLORS[fromPin.type]}
            stroke-width={
              (
                $appSettings.blueprintWires.thickness +
                (fromPin.type === 'exec' ? 0.5 : 0)
              ) / Math.max(cam.zoom, 0.25)
            }
            stroke-linecap="round"
            stroke-linejoin="round"
            fill="none"
            opacity={$appSettings.blueprintWires.opacity}
          />
        {/if}
      {/each}

      {#if linkPreview}
        <path
          d={buildWirePath(
            linkPreview.a,
            linkPreview.b
          )}
          stroke={linkPreview.color}
          stroke-width={
            $appSettings.blueprintWires.thickness /
            Math.max(cam.zoom, 0.25)
          }
          stroke-linecap="round"
          stroke-linejoin="round"
          fill="none"
          stroke-dasharray="6 4"
          opacity="0.85"
        />
      {/if}
    </svg>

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
        diagnostics={diagnosticsByNode.get(node.id) ?? []}
        onSelect={(e) => selectNode(node, e)}
        onDragStart={(event) => startDrag(event, node)}
        onPinDown={(e, pin) => pinDown(e, node, pin)}
        onOpenFunction={(fnId) => focusFunction(fnId)}
      />
    {/each}
  </div>

  <div class="hint">
    Shift+клик — мультивыбор · Ctrl+A — все ·
    Ctrl+C/V — копировать/вставить · Ctrl+D — дублировать ·
    Ctrl+Shift+L — авто-раскладка ·
    Delete — удалить · Alt+ЛКМ на пин — отсоединить ·
    ПКМ на проводе — Wire Assistant ·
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

  .wires {
    position: absolute;

    left: 0;
    top: 0;

    width: 1px;
    height: 1px;

    overflow: visible;

    /*
     * SVG должен принимать pointer events,
     * чтобы контекстное меню могло определить Wire.
     */
    pointer-events: auto;

    z-index: 1;
  }

  /*
   * Реагируем только на видимую линию соединения.
   * Пустое пространство SVG не блокирует Canvas.
   */
  .wires path[data-connection-id] {
    pointer-events: stroke;
    cursor: context-menu;
  }

  .wires path[data-connection-id]:hover {
    filter:
      drop-shadow(
        0 0 3px rgba(255, 255, 255, 0.45)
      );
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
     AUTOMATIC NODE FORMATTING TOOLBAR
     ======================================================================== */

  .graph-toolbar {
    position: absolute;

    top: 12px;
    right: 12px;

    z-index: 8;

    display: flex;
    align-items: center;
    gap: 5px;

    padding: 5px;

    background: rgba(20, 25, 34, 0.94);

    border: 1px solid #303b4b;
    border-radius: 9px;

    box-shadow:
      0 5px 18px rgba(0, 0, 0, 0.28);

    backdrop-filter: blur(10px);
  }

  .graph-toolbar button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;

    min-height: 29px;

    padding: 0 10px;

    border: 1px solid transparent;
    border-radius: 6px;

    font-size: 11px;
    font-weight: 650;

    white-space: nowrap;

    color: #aab6c8;

    transition:
      background 0.12s ease,
      color 0.12s ease,
      border-color 0.12s ease;
  }

  .graph-toolbar button:hover:not(:disabled) {
    background: #293344;
    color: #f0f3f8;
  }

  .graph-toolbar button:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .graph-toolbar .layout-action {
    background: #293746;
    border-color: #3c526a;
    color: #d7e8fb;
  }

  .graph-toolbar .layout-action:hover:not(:disabled) {
    background: #344a60;
    border-color: #5b7898;
    color: #ffffff;
  }

  .graph-toolbar .layout-density {
    background: transparent;
    border-color: #303b4b;
    color: #8793a5;
  }

  .graph-toolbar .layout-density.active {
    background: rgba(255, 139, 69, 0.14);
    border-color: rgba(255, 139, 69, 0.42);
    color: #ffb27f;
  }

  /* ========================================================================
     NODE GRAPH ASSISTANT
     ======================================================================== */

  .graph-toolbar {
    flex-wrap: wrap;
    max-width: calc(100% - 24px);
  }

  .graph-toolbar .assistant-action {
    background: rgba(87, 118, 157, 0.16);
    border-color: rgba(112, 148, 191, 0.32);
    color: #b6d2f2;
  }

  .graph-toolbar .assistant-action:hover:not(:disabled) {
    background: rgba(87, 118, 157, 0.3);
    border-color: rgba(133, 171, 215, 0.55);
    color: #ffffff;
  }

  .assistant-mode {
    display: inline-flex;
    align-items: center;
    gap: 7px;

    padding: 3px 5px 3px 9px;

    border: 1px solid rgba(255, 158, 89, 0.4);
    border-radius: 6px;

    background: rgba(255, 139, 69, 0.12);

    color: #ffc08e;

    font-size: 10.5px;
    font-weight: 650;
  }

  .assistant-cancel {
    min-height: 24px !important;
    padding: 0 7px !important;

    border-color: rgba(255, 158, 89, 0.3) !important;

    background: rgba(255, 139, 69, 0.12) !important;

    color: #ffd1ac !important;
  }

  .assistant-cancel:hover {
    background: rgba(255, 139, 69, 0.24) !important;
  }

  .assistant-status {
    display: inline-block;

    max-width: 190px;

    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    padding: 0 6px;

    color: #91b9d8;

    font-size: 10px;
    font-weight: 550;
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

  .ctx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 199;
  }
</style>
