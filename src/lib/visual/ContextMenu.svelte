<script lang="ts">
  import { NODE_LIBRARY, CATEGORY_COLORS, PIN_COLORS } from './types';
  import {
    addNodeFromTemplate,
    addVariableGet,
    addVariableSet,
    addFunctionCall,
    addNativeCall,
    project,
    currentView
  } from './store';
import { includeIndex, type IncIndex } from '$lib/stores/project';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Search from '@lucide/svelte/icons/search';
  import Box from '@lucide/svelte/icons/box';
  import Cpu from '@lucide/svelte/icons/cpu';
  import Variable from '@lucide/svelte/icons/variable';
  import FunctionSquare from '@lucide/svelte/icons/function-square';

  let {
    x, y, worldX, worldY, onClose
  }: {
    x: number; y: number; worldX: number; worldY: number; onClose: () => void;
  } = $props();

  const STORAGE_KEY = 'samp_engine_ctx_cats_v2';

  function loadOpen(): Record<string, boolean> {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (raw) return JSON.parse(raw);
    } catch { /* */ }
    return {};
  }

  let openState = $state<Record<string, boolean>>(loadOpen());
  let query = $state('');
  let searchEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    // focus search when menu opens
    queueMicrotask(() => searchEl?.focus());
  });

  function isOpen(key: string, defaultOpen = true): boolean {
    return openState[key] ?? defaultOpen;
  }

  function toggle(key: string, defaultOpen = true) {
    const cur = isOpen(key, defaultOpen);
    openState = { ...openState, [key]: !cur };
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(openState));
    } catch { /* */ }
  }

  const catIcons: Record<string, typeof Box> = {
    'samp.inc': Box,
    'Samp Engine': Cpu,
    Variables: Variable,
    Functions: FunctionSquare
  };

  const q = $derived(query.trim().toLowerCase());

  type Group = {
    category: string;
    subcategory: string;
    items: typeof NODE_LIBRARY;
  };

  const groups = $derived.by(() => {
    const map = new Map<string, Group>();
    for (const t of NODE_LIBRARY) {
      if (q && !t.title.toLowerCase().includes(q) && !t.kind.toLowerCase().includes(q) && !t.subcategory.toLowerCase().includes(q)) {
        continue;
      }
      const key = `${t.category}::${t.subcategory}`;
      if (!map.has(key)) {
        map.set(key, { category: t.category, subcategory: t.subcategory, items: [] });
      }
      map.get(key)!.items.push(t);
    }
    // order
    const catOrder = ['samp.inc', 'Samp Engine'];
    const subOrder = ['Events', 'Players', 'Debug', 'Flow', 'Math'];
    return [...map.values()].sort((a, b) => {
      const ca = catOrder.indexOf(a.category);
      const cb = catOrder.indexOf(b.category);
      if (ca !== cb) return (ca === -1 ? 99 : ca) - (cb === -1 ? 99 : cb);
      const sa = subOrder.indexOf(a.subcategory);
      const sb = subOrder.indexOf(b.subcategory);
      return (sa === -1 ? 99 : sa) - (sb === -1 ? 99 : sb);
    });
  });

  const byCategory = $derived.by(() => {
    const m = new Map<string, Group[]>();
    for (const g of groups) {
      if (!m.has(g.category)) m.set(g.category, []);
      m.get(g.category)!.push(g);
    }
    return m;
  });

  function place(kind: string) {
    addNodeFromTemplate(kind, worldX, worldY);
    onClose();
  }
  function placeGet(id: string) {
    addVariableGet(id, worldX, worldY);
    onClose();
  }
  function placeSet(id: string) {
    addVariableSet(id, worldX, worldY);
    onClose();
  }
  function placeCall(id: string) {
    addFunctionCall(id, worldX, worldY);
    onClose();
  }

  const filteredVars = $derived(
    $project.globals.filter(
      (v) => !q || v.name.toLowerCase().includes(q) || v.type.includes(q)
    )
  );
  const filteredFns = $derived(
    $project.functions.filter((f) => !q || f.name.toLowerCase().includes(q))
  );
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="menu" style="left: {x}px; top: {y}px" onclick={(e) => e.stopPropagation()}>
  <div class="search">
    <Search size={14} strokeWidth={2} />
    <input
      bind:this={searchEl}
      bind:value={query}
      placeholder="Поиск узлов, событий, функций…"
      onkeydown={(e) => e.stopPropagation()}
    />
  </div>

  {#each [...byCategory.entries()] as [cat, subs]}
    {@const Icon = catIcons[cat] ?? Box}
    {@const col = CATEGORY_COLORS[cat] ?? '#888'}
    {@const catKey = `cat:${cat}`}
    <button class="cat" onclick={() => toggle(catKey)} style="--cc: {col}">
      {#if isOpen(catKey)}
        <ChevronDown size={13} strokeWidth={2} />
      {:else}
        <ChevronRight size={13} strokeWidth={2} />
      {/if}
      <span class="cat-icon"><Icon size={13} strokeWidth={2} /></span>
      <span>{cat}</span>
      <span class="dot" style="background: {col}"></span>
    </button>

    {#if isOpen(catKey)}
      {#each subs as g}
        {@const subKey = `sub:${cat}:${g.subcategory}`}
        <button class="sub" onclick={() => toggle(subKey)}>
          {#if isOpen(subKey)}
            <ChevronDown size={12} strokeWidth={2} />
          {:else}
            <ChevronRight size={12} strokeWidth={2} />
          {/if}
          <span>{g.subcategory}</span>
          <span class="count">{g.items.length}</span>
        </button>
        {#if isOpen(subKey)}
          {#each g.items as t}
            <button class="item" onclick={() => place(t.kind)} style="--ic: {t.color ?? col}">
              <span class="ibar"></span>
              {t.title}
            </button>
          {/each}
        {/if}
      {/each}
    {/if}
  {/each}

  <!-- Variables -->
  
  <!-- Natives from .inc -->
  {#if $includeIndex}
    {@const uniqueInc = (() => {
      const m = new Map<string, IncIndex['files'][number]>();
      for (const f of $includeIndex.files) {
        const k = f.name.toLowerCase();
        const existing = m.get(k);

        if (!existing || f.natives.length > existing.natives.length) {
          m.set(k, f);
        }
      }
      return [...m.values()].sort((a, b) => a.name.localeCompare(b.name));
    })()}
    {#each uniqueInc as file}
      {#if file.natives.length}
        {@const catKey = `inc:${file.name.toLowerCase()}`}
        {#if !q || file.name.toLowerCase().includes(q) || file.natives.some((n) => n.name.toLowerCase().includes(q))}
          <button class="cat" onclick={() => toggle(catKey)} style="--cc: #5b9cff">
            {#if isOpen(catKey, false)}
              <ChevronDown size={13} strokeWidth={2} />
            {:else}
              <ChevronRight size={13} strokeWidth={2} />
            {/if}
            <span class="cat-icon"><Box size={13} strokeWidth={2} /></span>
            <span>{file.name}</span>
            <span class="dot" style="background: #5b9cff"></span>
          </button>
          {#if isOpen(catKey, false)}
            {#each file.natives.filter((n) => !q || n.name.toLowerCase().includes(q)) as n}
              <button
                class="item"
                onclick={() => {
                  addNativeCall(n.name, n.return_type, n.params, worldX, worldY);
                  onClose();
                }}
                style="--ic: #5b9cff"
              >
                <span class="ibar"></span>
                {n.name}
                <span class="type-tag" style="color: #8f96a3">{n.return_type}</span>
              </button>
            {/each}
          {/if}
        {/if}
      {/if}
    {/each}
  {/if}

  <button class="cat" onclick={() => toggle('cat:Variables')} style="--cc: {CATEGORY_COLORS.Variables}">
    {#if isOpen('cat:Variables')}
      <ChevronDown size={13} strokeWidth={2} />
    {:else}
      <ChevronRight size={13} strokeWidth={2} />
    {/if}
    <span class="cat-icon"><Variable size={13} strokeWidth={2} /></span>
    <span>Variables</span>
    <span class="dot" style="background: {CATEGORY_COLORS.Variables}"></span>
  </button>
  {#if isOpen('cat:Variables')}
    {#each filteredVars as v}
      <button class="item" onclick={() => placeGet(v.id)} style="--ic: {PIN_COLORS[v.type]}">
        <span class="ibar"></span>
        Get {v.name}
        <span class="type-tag" style="color: {PIN_COLORS[v.type]}">{v.type}</span>
      </button>
      <button class="item dim" onclick={() => placeSet(v.id)} style="--ic: {PIN_COLORS[v.type]}">
        <span class="ibar"></span>
        Set {v.name}
      </button>
    {/each}
    {#if filteredVars.length === 0}
      <div class="empty">Нет переменных</div>
    {/if}
  {/if}

  <!-- Functions -->
  <button class="cat" onclick={() => toggle('cat:Functions')} style="--cc: {CATEGORY_COLORS.Functions}">
    {#if isOpen('cat:Functions')}
      <ChevronDown size={13} strokeWidth={2} />
    {:else}
      <ChevronRight size={13} strokeWidth={2} />
    {/if}
    <span class="cat-icon"><FunctionSquare size={13} strokeWidth={2} /></span>
    <span>Functions</span>
    <span class="dot" style="background: {CATEGORY_COLORS.Functions}"></span>
  </button>
  {#if isOpen('cat:Functions')}
    {#each filteredFns as f}
      <button class="item" onclick={() => placeCall(f.id)} style="--ic: {CATEGORY_COLORS.Functions}">
        <span class="ibar"></span>
        {f.name}
      </button>
    {/each}
    {#if filteredFns.length === 0}
      <div class="empty">Нет функций</div>
    {/if}
  {/if}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 200;
    min-width: 280px;
    max-width: 320px;
    max-height: 480px;
    overflow: auto;
    background: #1a1e26;
    border: 1px solid #2e3542;
    border-radius: 10px;
    box-shadow: 0 16px 48px rgba(0, 0, 0, 0.55);
    padding: 6px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    margin-bottom: 4px;
    background: #12151a;
    border: 1px solid #2e3542;
    border-radius: 8px;
    color: #8f96a3;
  }
  .search input {
    flex: 1;
    border: none;
    background: transparent;
    color: #e8eaef;
    font-size: 13px;
    outline: none;
    min-width: 0;
  }
  .search input::placeholder { color: #5c6573; }
  .cat {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 7px 10px;
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.4px;
    color: #8f96a3;
    text-align: left;
    border-radius: 6px;
  }
  .cat:hover { background: #222833; color: #e8eaef; }
  .cat-icon { color: var(--cc); display: grid; place-items: center; }
  .dot { width: 6px; height: 6px; border-radius: 50%; margin-left: auto; }
  .sub {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 6px 10px 6px 22px;
    font-size: 11.5px;
    font-weight: 600;
    color: #a0a6b0;
    text-align: left;
    border-radius: 6px;
  }
  .sub:hover { background: #222833; color: #e8eaef; }
  .count {
    margin-left: auto;
    font-size: 10px;
    color: #5c6573;
    background: #12151a;
    padding: 1px 6px;
    border-radius: 8px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 10px 6px 36px;
    font-size: 12.5px;
    color: #e8eaef;
    text-align: left;
    border-radius: 6px;
  }
  .item:hover { background: #ff7a2f; color: #0c0e12; }
  .item:hover .type-tag { color: #0c0e12 !important; opacity: 0.7; }
  .item.dim { color: #8f96a3; }
  .ibar {
    width: 3px;
    height: 14px;
    border-radius: 2px;
    background: var(--ic);
    flex-shrink: 0;
  }
  .type-tag {
    margin-left: auto;
    font-size: 10px;
    font-weight: 600;
    text-transform: uppercase;
  }
  .empty { padding: 6px 10px 6px 36px; font-size: 11.5px; color: #5c6573; }
</style>
