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
  import {
    project,
    currentView,
    selectedNodeIds,
    camera,
    linking,
    getActiveGraph,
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
  } from './store';
  // addFunctionCall used for sidebar drag-drop
  import { PIN_COLORS, type Pin, type GraphNode as GNode } from './types';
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
  let ctx = $state<{ x: number; y: number; worldX: number; worldY: number } | null>(null);

  let panning = false;
  let panStart = { x: 0, y: 0, camX: 0, camY: 0 };
  let dragging = false;
  let dragStart = { x: 0, y: 0 };

  let dragHistoryActive = false;

  const graph = $derived(getActiveGraph($project, $currentView));
  const cam = $derived($camera);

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
    if (dragging && $selectedNodeIds.size) {
      const dx = (e.clientX - dragStart.x) / cam.zoom;
      const dy = (e.clientY - dragStart.y) / cam.zoom;
      dragStart = { x: e.clientX, y: e.clientY };
      moveNodes($selectedNodeIds, dx, dy);
    }
    if ($linking) {
      linking.update((l) => (l ? { ...l, mouseX: e.clientX, mouseY: e.clientY } : null));
    }
  }

  function onPointerUp() {
    panning = false;
    dragging = false;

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

  function onContextMenu(e: MouseEvent) {
    lastPointerClient = {
      x: e.clientX,
      y: e.clientY
    };

    e.preventDefault();
    if ((e.target as HTMLElement).closest('.node')) return;
    const w = screenToWorld(e.clientX, e.clientY);
    ctx = { x: e.clientX, y: e.clientY, worldX: w.x, worldY: w.y };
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

  function startDrag(e: MouseEvent) {
    if (e.button !== 0) return;

    if (!dragHistoryActive) {
      beginVisualHistoryTransaction();
      dragHistoryActive = true;
    }

    dragging = true;
    dragStart = { x: e.clientX, y: e.clientY };
  }

  function pinDown(e: MouseEvent, node: GNode, pin: Pin) {
    e.preventDefault();
    e.stopPropagation();

    // Alt + LMB on pin = disconnect
    if (e.altKey) {
      disconnectPin(node.id, pin.id);
      return;
    }

    linking.set({
      fromNode: node.id,
      fromPin: pin.id,
      pinType: pin.type,
      direction: pin.direction,
      mouseX: e.clientX,
      mouseY: e.clientY
    });

    const onUp = (ev: MouseEvent) => {
      window.removeEventListener('pointerup', onUp);
      const el = document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null;
      const pinEl = el?.closest?.('[data-pin]') as HTMLElement | null;
      const nodeEl = pinEl?.closest?.('.node') as HTMLElement | null;
      if (pinEl && nodeEl && $linking) {
        tryConnect($linking.fromNode, $linking.fromPin, nodeEl.dataset.nodeId!, pinEl.dataset.pin!);
      }
      linking.set(null);
    };
    window.addEventListener('pointerup', onUp);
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
        linking.set(null);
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
  <div class="world" style="transform: translate({cam.x}px, {cam.y}px) scale({cam.zoom})">
    <div class="grid"></div>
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
        {node}
        selected={$selectedNodeIds.has(node.id)}
        diagnostics={diagnosticsByNode.get(node.id) ?? []}
        onSelect={(e) => selectNode(node, e)}
        onDragStart={startDrag}
        onPinDown={(e, pin) => pinDown(e, node, pin)}
        onOpenFunction={(fnId) => focusFunction(fnId)}
      />
    {/each}
  </div>

  <div class="hint">
      Shift+клик — мультивыбор · Ctrl+A — все · Ctrl+C/V — копировать/вставить · Ctrl+D — дублировать · Delete — удалить · Alt+ЛКМ на пин — отсоединить · ПКМ — меню · СКМ/Alt — перемещение
  </div>
</div>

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
    onClose={() => (ctx = null)}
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
    left: -4000px;
    top: -4000px;
    width: 8000px;
    height: 8000px;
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
    pointer-events: none;
    z-index: 1;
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
  .ctx-backdrop { position: fixed; inset: 0; z-index: 199; }
</style>
