<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { appSettings } from '$lib/stores/app';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Move from '@lucide/svelte/icons/move';
  import Box from '@lucide/svelte/icons/box';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Trash2 from '@lucide/svelte/icons/trash-2';

  type AssetLists = {
    objects: string[];
    vehicles: string[];
    peds: string[];
  };

  type MapObj = {
    id: number;
    name: string;
    modelId: number;
    x: number;
    y: number;
    z: number;
  };

  let host: HTMLDivElement;
  let tool = $state<'select' | 'place'>('select');
  let assets = $state<AssetLists | null>(null);
  let assetErr = $state('');
  let loading = $state(false);
  let filter = $state('');
  let status = $state('Vulkan…');
  let assetTab = $state<'objects' | 'vehicles' | 'peds'>('objects');
  let objects = $state<MapObj[]>([]);
  let selected = $state<number | null>(null);
  let placeName = $state('object');
  let placeModelId = $state(0);
  let nextId = 1;
  let dragOver = $state(false);
  let vkReady = $state(false);

  function parseAssetLabel(label: string) {
    const m = label.match(/^(.*?)\s*\((\d+)\)\s*$/);
    if (m) return { name: m[1].trim(), id: Number(m[2]) };
    return { name: label.replace(/\.dff$/i, ''), id: 0 };
  }

  /** Client coords relative to the OS window (not DPR-scaled). */
  async function panelRect() {
    const r = host.getBoundingClientRect();
    // In WebView, getBoundingClientRect is relative to the web content viewport,
    // which for Tauri frameless is typically the full client area.
    return {
      x: Math.round(r.left),
      y: Math.round(r.top),
      w: Math.max(1, Math.round(r.width)),
      h: Math.max(1, Math.round(r.height))
    };
  }

  async function loadAssets() {
    assetErr = '';
    const root = $appSettings.gta_sa_path;
    if (!root) {
      assetErr = 'Укажи путь GTA SA в Настройках';
      return;
    }
    loading = true;
    try {
      assets = await invoke<AssetLists>('gta_asset_lists', { gtaRoot: root, imgPath: null });
      if (vkReady) {
        status = `IDE: obj ${assets.objects.length} · veh ${assets.vehicles.length} · ped ${assets.peds.length}`;
      }
    } catch (e) {
      assetErr = String(e);
    } finally {
      loading = false;
    }
  }

  function place(name?: string, modelId?: number) {
    const n = name ?? placeName;
    const mid = modelId ?? placeModelId;
    const obj: MapObj = {
      id: nextId++,
      name: n,
      modelId: mid,
      x: 0,
      y: 0,
      z: 0
    };
    objects = [...objects, obj];
    selected = obj.id;
    status = `Queued ${n} (mesh→Vulkan next)`;
  }

  const list = $derived.by(() => {
    if (!assets) return [] as string[];
    const src =
      assetTab === 'vehicles' ? assets.vehicles : assetTab === 'peds' ? assets.peds : assets.objects;
    const q = filter.toLowerCase();
    return (q ? src.filter((n) => n.toLowerCase().includes(q)) : src).slice(0, 1000);
  });

  $effect(() => {
    void $appSettings.gta_sa_path;
    if ($appSettings.gta_sa_path && !assets && !loading) loadAssets();
  });

  onMount(() => {
    let ro: ResizeObserver | null = null;
    let alive = true;

    (async () => {
      await new Promise((r) => requestAnimationFrame(() => r(null)));
      await new Promise((r) => setTimeout(r, 100));
      if (!alive || !host) return;
      try {
        const rect = await panelRect();
        status = `init ${rect.w}x${rect.h}…`;
        status = await invoke<string>('init_vulkan', rect);
        vkReady = true;
      } catch (e) {
        status = `Vulkan error: ${e}`;
        vkReady = false;
        console.error('init_vulkan', e);
      }
      ro = new ResizeObserver(() => {
        panelRect()
          .then((rect) => invoke('resize_vulkan', rect))
          .catch(() => {});
      });
      ro.observe(host);
      if ($appSettings.gta_sa_path) loadAssets();
    })();

    return () => {
      alive = false;
      ro?.disconnect();
      invoke('stop_vulkan').catch(() => {});
    };
  });

  onDestroy(() => {
    invoke('stop_vulkan').catch(() => {});
  });
</script>

<div class="map">
  <aside class="side">
    <div class="tools">
      <button class:active={tool === 'select'} onclick={() => (tool = 'select')} title="Select"
        ><Move size={14} /></button
      >
      <button class:active={tool === 'place'} onclick={() => (tool = 'place')} title="Place"
        ><Box size={14} /></button
      >
      <button
        onclick={() => panelRect().then((r) => invoke('resize_vulkan', r))}
        title="Reposition VK"><RotateCcw size={14} /></button
      >
      <button
        onclick={() => {
          objects = objects.filter((o) => o.id !== selected);
          selected = null;
        }}
        title="Delete"><Trash2 size={14} /></button
      >
    </div>

    <div class="list-head">
      <span>{loading ? '…' : status}</span>
      <button class="mini" onclick={loadAssets}>Reload</button>
    </div>
    {#if assetErr}<div class="err">{assetErr}</div>{/if}
    <div class="badge" class:ok={vkReady}>{vkReady ? 'Vulkan ON' : 'Vulkan OFF'}</div>

    <div class="tabs">
      <button class:active={assetTab === 'objects'} onclick={() => (assetTab = 'objects')}>Obj</button>
      <button class:active={assetTab === 'vehicles'} onclick={() => (assetTab = 'vehicles')}>Veh</button>
      <button class:active={assetTab === 'peds'} onclick={() => (assetTab = 'peds')}>NPC</button>
    </div>
    <input placeholder="Поиск…" bind:value={filter} />

    <div class="list">
      {#each list as name}
        <div
          class="row"
          draggable="true"
          role="listitem"
          ondragstart={(e) => {
            e.dataTransfer?.setData('text/plain', name);
            const p = parseAssetLabel(name);
            placeName = p.name;
            placeModelId = p.id;
          }}
          ondblclick={() => {
            const p = parseAssetLabel(name);
            place(p.name, p.id);
          }}
        >
          {name}
        </div>
      {/each}
    </div>

    <div class="placed">
      <div class="placed-head">На сцене ({objects.length})</div>
      <div class="placed-list">
        {#each objects as o}
          <button class="prow" class:on={selected === o.id} onclick={() => (selected = o.id)}>
            <span>{o.name}</span>
            <small>#{o.modelId}</small>
          </button>
        {/each}
      </div>
    </div>
  </aside>

  <!-- Host is a layout hole: native VK child HWND paints over this rectangle -->
  <div
    class="viewport"
    class:drag={dragOver}
    bind:this={host}
    ondragover={(e) => {
      e.preventDefault();
      dragOver = true;
    }}
    ondragleave={() => (dragOver = false)}
    ondrop={(e) => {
      e.preventDefault();
      dragOver = false;
      const raw = e.dataTransfer?.getData('text/plain') || '';
      if (!raw) return;
      const p = parseAssetLabel(raw);
      place(p.name, p.id);
    }}
  >
    {#if !vkReady}
      <div class="ph">Ожидание Vulkan…</div>
    {/if}
  </div>
</div>

<style>
  .map {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .side {
    width: 300px;
    border-right: 1px solid var(--border);
    background: var(--bg-panel);
    display: flex;
    flex-direction: column;
    min-height: 0;
    z-index: 2;
  }
  .tools {
    display: flex;
    gap: 3px;
    padding: 8px;
    border-bottom: 1px solid var(--border);
  }
  .tools button {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 7px;
    border-radius: 6px;
    color: var(--text-dim);
  }
  .tools button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .list-head {
    display: flex;
    justify-content: space-between;
    padding: 8px 10px;
    font-size: 11px;
    color: var(--text-muted);
    gap: 6px;
  }
  .mini {
    font-size: 11px;
    padding: 2px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
  }
  .badge {
    margin: 0 10px 8px;
    padding: 4px 8px;
    border-radius: 6px;
    font-size: 11px;
    background: #3a2020;
    color: #ffb4b0;
  }
  .badge.ok {
    background: #1a3328;
    color: #8dffb0;
  }
  .tabs {
    display: flex;
    gap: 4px;
    padding: 0 8px 6px;
  }
  .tabs button {
    flex: 1;
    padding: 4px;
    font-size: 11px;
    border-radius: 6px;
    color: var(--text-dim);
  }
  .tabs button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }
  input {
    margin: 0 8px 8px;
    padding: 6px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--text);
  }
  .list {
    flex: 1;
    overflow: auto;
    min-height: 40px;
    max-height: 35%;
  }
  .row {
    display: block;
    width: 100%;
    text-align: left;
    padding: 6px 12px;
    font-size: 12px;
    color: var(--text-dim);
    cursor: grab;
    user-select: none;
  }
  .row:hover {
    background: var(--bg-elevated);
    color: var(--text);
  }
  .placed {
    border-top: 1px solid var(--border);
    max-height: 28%;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .placed-head {
    padding: 6px 10px;
    font-size: 11px;
    color: var(--text-muted);
    font-weight: 600;
  }
  .placed-list {
    overflow: auto;
    flex: 1;
  }
  .prow {
    display: flex;
    justify-content: space-between;
    width: 100%;
    padding: 5px 12px;
    font-size: 12px;
    color: var(--text-dim);
    text-align: left;
  }
  .prow.on,
  .prow:hover {
    background: var(--accent-soft);
    color: var(--text);
  }
  .err {
    padding: 4px 10px;
    font-size: 11px;
    color: #ffb4b0;
  }
  .viewport {
    flex: 1;
    min-width: 0;
    position: relative;
    background: transparent;
  }
  .viewport.drag {
    outline: 2px dashed var(--accent);
    outline-offset: -8px;
  }
  .ph {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--text-muted);
    font-size: 14px;
    pointer-events: none;
  }
</style>
