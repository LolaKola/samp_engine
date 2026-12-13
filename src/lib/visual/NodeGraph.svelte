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
  import { onMount } from 'svelte';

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

  function onWheel(e: WheelEvent) {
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

  function pinCenter(node: GNode, pin: Pin): { x: number; y: number } {
    if (node.kind === 'var_get') {
      return { x: node.x + 150, y: node.y + 22 };
    }
    const inputs = node.pins.filter((p) => p.direction === 'input');
    const outputs = node.pins.filter((p) => p.direction === 'output');
    const isIn = pin.direction === 'input';
    const list = isIn ? inputs : outputs;
    const idx = Math.max(0, list.findIndex((p) => p.id === pin.id));
    const headerH = 32;
    const rowH = 26;
    const y = node.y + headerH + 10 + idx * rowH + 11;
    const w = Math.max(180, 24 + node.title.length * 8);
    return { x: isIn ? node.x + 2 : node.x + w - 2, y };
  }

  function wirePath(x1: number, y1: number, x2: number, y2: number): string {
    const dx = Math.max(Math.abs(x2 - x1) * 0.45, 40);
    return `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`;
  }

  function getPin(nodeId: string, pinId: string): Pin | undefined {
    return graph.nodes.find((n) => n.id === nodeId)?.pins.find((p) => p.id === pinId);
  }

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;

      // Не перехватываем команды, пока пользователь редактирует поле.
      const editingText = Boolean(
        target?.closest(
          'input, textarea, select, [contenteditable="true"]'
        )
      );

      if (editingText) {
        return;
      }

      const shortcut = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();

      // ----------------------------------------------------------------------
      // COPY: Ctrl+C / Cmd+C
      // ----------------------------------------------------------------------

      if (shortcut && key === 'c') {
        const copied = copySelectedVisualNodes();

        if (copied > 0) {
          e.preventDefault();
        }

        return;
      }

      // ----------------------------------------------------------------------
      // PASTE: Ctrl+V / Cmd+V
      // ----------------------------------------------------------------------

      if (shortcut && key === 'v') {
        const pasted = pasteVisualNodes();

        if (pasted > 0) {
          e.preventDefault();
        }

        return;
      }

      // ----------------------------------------------------------------------
      // DUPLICATE: Ctrl+D / Cmd+D
      // ----------------------------------------------------------------------

      if (shortcut && key === 'd') {
        const duplicated = duplicateSelectedVisualNodes();

        if (duplicated > 0) {
          e.preventDefault();
        }

        return;
      }

      // ----------------------------------------------------------------------
      // DELETE SELECTED NODES
      // ----------------------------------------------------------------------

      if (e.key === 'Delete' || e.key === 'Backspace') {
        e.preventDefault();
        deleteSelected();
        return;
      }

      // ----------------------------------------------------------------------
      // CANCEL CURRENT ACTION
      // ----------------------------------------------------------------------

      if (e.key === 'Escape') {
        ctx = null;
        linking.set(null);
        selectNodes(new Set());
        return;
      }

      // ----------------------------------------------------------------------
      // SELECT ALL
      // ----------------------------------------------------------------------

      if (shortcut && key === 'a') {
        e.preventDefault();

        selectNodes(
          new Set(graph.nodes.map((node) => node.id))
        );
      }
    };

    window.addEventListener('keydown', onKey);

    return () => {
      window.removeEventListener('keydown', onKey);
    };
  });

  const linkPreview = $derived.by(() => {
    const l = $linking;
    if (!l || !viewport) return null;
    const fromNode = graph.nodes.find((n) => n.id === l.fromNode);
    if (!fromNode) return null;
    const pin = fromNode.pins.find((p) => p.id === l.fromPin);
    if (!pin) return null;
    const a = pinCenter(fromNode, pin);
    const rect = viewport.getBoundingClientRect();
    const bx = (l.mouseX - rect.left - cam.x) / cam.zoom;
    const by = (l.mouseY - rect.top - cam.y) / cam.zoom;
    return { a, b: { x: bx, y: by }, color: PIN_COLORS[l.pinType] };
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
  onpointerleave={onPointerUp}
  oncontextmenu={onContextMenu}
  ondragover={onDragOver}
  ondrop={onDrop}
>
  <div class="world" style="transform: translate({cam.x}px, {cam.y}px) scale({cam.zoom})">
    <div class="grid"></div>
    <svg class="wires">
      {#each graph.connections as c (c.id)}
        {@const from = graph.nodes.find((n) => n.id === c.fromNode)}
        {@const to = graph.nodes.find((n) => n.id === c.toNode)}
        {@const fp = from && getPin(c.fromNode, c.fromPin)}
        {@const tp = to && getPin(c.toNode, c.toPin)}
        {#if from && to && fp && tp}
          {@const a = pinCenter(from, fp)}
          {@const b = pinCenter(to, tp)}
          <path
            d={wirePath(a.x, a.y, b.x, b.y)}
            stroke={PIN_COLORS[fp.type]}
            stroke-width={fp.type === 'exec' ? 2.5 : 2}
            fill="none"
            opacity="0.9"
          />
        {/if}
      {/each}
      {#if linkPreview}
        <path
          d={wirePath(linkPreview.a.x, linkPreview.a.y, linkPreview.b.x, linkPreview.b.y)}
          stroke={linkPreview.color}
          stroke-width="2"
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
