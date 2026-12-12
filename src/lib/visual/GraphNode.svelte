<script lang="ts">
  import { get } from 'svelte/store';
  import type { GraphNode, Pin } from './types';
  import type { VisualNodeDiagnostic } from './diagnostics';
  import { PIN_COLORS, defaultValueFor } from './types';
  import {
    setPinValue,
    project,
    currentView,
    getActiveGraph
  } from './store';

  let {
    node,
    selected = false,
    diagnostics = [],
    onSelect,
    onDragStart,
    onPinDown,
    onOpenFunction
  }: {
    node: GraphNode;
    selected?: boolean;
    diagnostics?: VisualNodeDiagnostic[];

    onSelect: (e: MouseEvent) => void;
    onDragStart: (e: MouseEvent) => void;
    onPinDown: (e: MouseEvent, pin: Pin) => void;
    onOpenFunction?: (fnId: string) => void;
  } = $props();

  // re-read connections when project changes
  const connectedPinIds = $derived.by(() => {
    void $project;
    void $currentView;
    const graph = getActiveGraph(get(project), get(currentView));
    const set = new Set<string>();
    for (const c of graph.connections) {
      if (c.toNode === node.id) set.add(c.toPin);
    }
    return set;
  });

  const inputs = $derived(node.pins.filter((p) => p.direction === 'input'));
  const outputs = $derived(node.pins.filter((p) => p.direction === 'output'));
  const isGet = $derived(node.kind === 'var_get');
  const isPure = $derived(
    isGet ||
      /add|sub|mul|div|eq|neq|lt|gt|break_|make_|get_name/.test(node.kind)
  );

  const diagnosticSummary = $derived(
    diagnostics
      .map((diagnostic) => {
        return `[${diagnostic.code}] ${diagnostic.message}`;
      })
      .join('\n')
  );

  function headerColor(kind: string): string {
    if (kind.startsWith('event')) return '#a33a3a';
    if (kind === 'entry') return '#3d7a4a';
    if (kind === 'return') return '#7a3d3d';
    if (kind === 'var_get' || kind === 'var_set') return '#6b4a8a';
    if (kind === 'branch' || kind === 'sequence' || kind === 'delay') return '#5a5a6e';
    if (kind === 'call') return '#3d5a8a';
    if (/add|sub|mul|div|eq|neq|lt|gt|break|make/.test(kind)) return '#2a5a55';
    return '#3a4555';
  }

  function pinVal(pin: Pin): string {
    return node.pinValues?.[pin.id] ?? defaultValueFor(pin.type);
  }

  function onVal(pin: Pin, value: string) {
    setPinValue(node.id, pin.id, value);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="node"
  class:selected
  class:pure={isPure}
  class:get={isGet}
  class:has-diagnostic={diagnostics.length > 0}
  title={diagnosticSummary || undefined}
  data-node-id={node.id}
  style="left: {node.x}px; top: {node.y}px; --head: {headerColor(node.kind)}"
  onmousedown={(e) => {
    if ((e.target as HTMLElement).closest('.pin, input, select')) return;
    onSelect(e);
    onDragStart(e);
  }}
  ondblclick={(e) => {
    if (node.kind === 'call' && node.functionId && onOpenFunction) {
      e.stopPropagation();
      onOpenFunction(node.functionId);
    }
  }}
  >

  {#if diagnostics.length > 0}
    <span
      class="diagnostic-marker"
      aria-label={`Количество диагностик: ${diagnostics.length}`}
      title={diagnosticSummary}
    >
      {diagnostics.length > 1 ? diagnostics.length : '!'}
    </span>
  {/if}

  {#if isGet}
    <div class="get-body">
      <div class="get-label">
        <span class="get-title">Get</span>
        <span class="get-sub">{node.subtitle}</span>
      </div>
      {#each outputs as pin (pin.id)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="get-pin-row"
          onmousedown={(e) => {
            e.stopPropagation();
            onPinDown(e, pin);
          }}
        >
          <span class="pname">{pin.name}</span>
          <span class="pin" data-pin={pin.id} style="--pc: {PIN_COLORS[pin.type]}"></span>
        </div>
      {/each}
    </div>
  {:else}
    <div class="head">
      <span class="title">{node.title}</span>
      {#if node.subtitle}
        <span class="sub">{node.subtitle}</span>
      {/if}
    </div>
    <div class="body">
      <div class="col in">
        {#each inputs as pin (pin.id)}
          <div class="row">
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <span
              class="pin"
              class:exec={pin.type === 'exec'}
              data-pin={pin.id}
              style="--pc: {PIN_COLORS[pin.type]}"
              onmousedown={(e) => {
                e.stopPropagation();
                onPinDown(e, pin);
              }}
            ></span>
            <span class="pname">{pin.name}</span>
            {#if pin.type !== 'exec' && !connectedPinIds.has(pin.id)}
              {#if pin.type === 'boolean'}
                <input
                  type="checkbox"
                  class="pin-edit bool"
                  checked={pinVal(pin) === 'true' || pinVal(pin) === '1'}
                  onchange={(e) =>
                    onVal(pin, (e.currentTarget as HTMLInputElement).checked ? 'true' : 'false')}
                  onmousedown={(e) => e.stopPropagation()}
                />
              {:else if pin.type === 'integer'}
                <input
                  type="number"
                  step="1"
                  class="pin-edit"
                  value={pinVal(pin)}
                  oninput={(e) => onVal(pin, (e.currentTarget as HTMLInputElement).value)}
                  onmousedown={(e) => e.stopPropagation()}
                />
              {:else if pin.type === 'float'}
                <input
                  type="number"
                  step="any"
                  class="pin-edit"
                  value={pinVal(pin)}
                  oninput={(e) => onVal(pin, (e.currentTarget as HTMLInputElement).value)}
                  onmousedown={(e) => e.stopPropagation()}
                />
              {:else}
                <input
                  type="text"
                  class="pin-edit wide"
                  value={pinVal(pin)}
                  placeholder={pin.type === 'vector' ? 'x,y,z' : pin.type === 'vector2d' ? 'x,y' : ''}
                  oninput={(e) => onVal(pin, (e.currentTarget as HTMLInputElement).value)}
                  onmousedown={(e) => e.stopPropagation()}
                />
              {/if}
            {/if}
          </div>
        {/each}
      </div>
      <div class="col out">
        {#each outputs as pin (pin.id)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="row out"
            onmousedown={(e) => {
              e.stopPropagation();
              onPinDown(e, pin);
            }}
          >
            <span class="pname">{pin.name}</span>
            <span
              class="pin"
              class:exec={pin.type === 'exec'}
              data-pin={pin.id}
              style="--pc: {PIN_COLORS[pin.type]}"
            ></span>
          </div>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .node {
    position: absolute;
    min-width: 180px;
    background: #1a1e26;
    border: 1px solid #2e3542;
    border-radius: 8px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.45);
    user-select: none;
    z-index: 2;
  }
  .node.selected {
    border-color: #ff7a2f;
    box-shadow: 0 0 0 1px #ff7a2f, 0 8px 28px rgba(255, 122, 47, 0.25);
  }

  .node.has-diagnostic {
    border-color: #e5484d;
    box-shadow:
      0 0 0 1px rgba(229, 72, 77, 0.75),
      0 0 18px rgba(229, 72, 77, 0.22),
      0 6px 20px rgba(0, 0, 0, 0.45);
  }

  .node.has-diagnostic.selected {
    border-color: #ff7a2f;
    box-shadow:
      0 0 0 1px #ff7a2f,
      0 0 0 3px rgba(229, 72, 77, 0.45),
      0 8px 28px rgba(255, 122, 47, 0.25);
  }

  .diagnostic-marker {
    position: absolute;
    top: -8px;
    right: -8px;
    z-index: 6;

    min-width: 20px;
    height: 20px;
    padding: 0 5px;

    display: grid;
    place-items: center;

    border-radius: 999px;
    border: 2px solid #1a1e26;

    background: #e5484d;
    color: #fff;

    font-size: 11px;
    font-weight: 800;
    line-height: 1;

    box-shadow: 0 2px 8px rgba(0, 0, 0, 0.45);
    pointer-events: auto;
    cursor: help;
  }

  .node.pure { border-radius: 6px; }
  .node.get {
    min-width: 0;
    border-radius: 6px;
    overflow: hidden;
    background: linear-gradient(180deg, #5a3a78 0%, #4a3068 100%);
    border-color: #7a5a9a;
  }
  .node.get.selected { border-color: #ff7a2f; }
  .get-body {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px 8px 12px;
  }
  .get-label { display: flex; flex-direction: column; gap: 1px; }
  .get-title { font-size: 11px; font-weight: 700; color: rgba(255, 255, 255, 0.85); }
  .get-sub { font-size: 12px; font-weight: 600; color: #fff; }
  .get-pin-row { display: flex; align-items: center; gap: 6px; margin-left: auto; }
  .head {
    padding: 7px 12px 6px;
    background: var(--head);
    border-radius: 7px 7px 0 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .title { font-size: 12px; font-weight: 650; color: #fff; }
  .sub { font-size: 10px; color: rgba(255, 255, 255, 0.65); }
  .body {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 0;
    min-height: 8px;
  }
  .col { display: flex; flex-direction: column; gap: 4px; }
  .col.in { align-items: flex-start; }
  .col.out { align-items: flex-end; margin-left: auto; }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 10px;
    min-height: 24px;
  }
  .pname { font-size: 11px; color: #b0b6c0; white-space: nowrap; }
  .node.get .pname { color: rgba(255, 255, 255, 0.75); font-size: 10px; }
  .pin {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--pc);
    border: 2px solid #1a1e26;
    box-shadow: 0 0 0 1px var(--pc);
    cursor: crosshair;
    flex-shrink: 0;
  }
  .node.get .pin { border-color: #4a3068; }
  .pin:hover { transform: scale(1.2); }
  .pin.exec {
    border-radius: 2px;
    width: 11px;
    height: 11px;
    clip-path: polygon(0 0, 70% 0, 100% 50%, 70% 100%, 0 100%);
    border: none;
    box-shadow: none;
  }
  .pin-edit {
    width: 56px;
    padding: 2px 5px;
    font-size: 11px;
    background: #12151a;
    border: 1px solid #2e3542;
    border-radius: 4px;
    color: #e8eaef;
  }
  .pin-edit.wide { width: 88px; }
  .pin-edit.bool { width: auto; accent-color: #ff7a2f; }
  .pin-edit:focus { border-color: #ff7a2f; outline: none; }
</style>
