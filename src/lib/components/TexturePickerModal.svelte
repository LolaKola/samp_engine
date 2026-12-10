<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import X from '@lucide/svelte/icons/x';
  import Search from '@lucide/svelte/icons/search';

  // Svelte 5: props через $props()
  let { gtaRoot, txdName, onApply, onClose }: {
    gtaRoot: string;
    txdName: string;
    onApply: (rasterName: string) => void;
    onClose: () => void;
  } = $props();

  let rasters = $state<Array<{name: string, width: number, height: number}>>([]);
  let loading = $state(true);
  let error = $state('');
  let filter = $state('');
  let selected = $state<string | null>(null);

  onMount(async () => {
    try {
      const list = await invoke<Array<{name: string, width: number, height: number}>>('vk_list_txd_rasters', {
        gtaRoot,
        txd: txdName
      });
      rasters = list;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  const filtered = $derived.by(() => {
    const q = filter.toLowerCase();
    return q ? rasters.filter(r => r.name.toLowerCase().includes(q)) : rasters;
  });

  function handleApply() {
    if (selected) {
      onApply(selected);
    }
  }

  function handleDoubleClick(name: string) {
    onApply(name);
  }
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === 'Escape') onClose();
}} />

<div class="modal-backdrop">
  <button
    class="modal-dismiss"
    type="button"
    aria-label="Закрыть окно выбора текстуры"
    tabindex="-1"
    onclick={onClose}
  ></button>

  <div
    class="modal"
    role="dialog"
    aria-modal="true"
    aria-labelledby="texture-picker-title"
  >
    <header class="modal-header">
      <h2 id="texture-picker-title">Выбор текстуры из {txdName}</h2>
      <button class="close-btn" onclick={onClose}>
        <X size={18} />
      </button>
    </header>

    {#if loading}
      <div class="loading">Загрузка растеров...</div>
    {:else if error}
      <div class="error">Ошибка: {error}</div>
    {:else}
      <div class="search-box">
        <Search size={16} />
        <input type="text" bind:value={filter} placeholder="Поиск по имени..." />
      </div>

      <div class="raster-list">
        {#each filtered as raster}
          <button
            class="raster-item"
            class:selected={selected === raster.name}
            onclick={() => selected = raster.name}
            ondblclick={() => handleDoubleClick(raster.name)}
          >
            <div class="raster-info">
              <span class="raster-name">{raster.name}</span>
              <span class="raster-size">{raster.width}×{raster.height}</span>
            </div>
          </button>
        {/each}
        {#if filtered.length === 0}
          <div class="empty">Растры не найдены</div>
        {/if}
      </div>

      <footer class="modal-footer">
        <button class="btn secondary" onclick={onClose}>Отмена</button>
        <button class="btn primary" onclick={handleApply} disabled={!selected}>
          Применить
        </button>
      </footer>
    {/if}
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.7);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1000;
  }

  .modal-dismiss {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
    cursor: default;
  }

  .modal-dismiss:hover {
    background: transparent;
  }

  .modal {
    position: relative;
    z-index: 1;
  }

  .modal {
    background: var(--bg-panel);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    width: 90%;
    max-width: 600px;
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    box-shadow: var(--shadow);
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 16px 20px;
    border-bottom: 1px solid var(--border-soft);
  }

  .modal-header h2 {
    font-size: 16px;
    font-weight: 600;
    margin: 0;
  }

  .close-btn {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    border-radius: var(--radius);
    color: var(--text-dim);
  }

  .close-btn:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .loading, .error, .empty {
    padding: 40px 20px;
    text-align: center;
    color: var(--text-muted);
  }

  .error {
    color: #ffb4b0;
  }

  .search-box {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 20px;
    border-bottom: 1px solid var(--border-soft);
  }

  .search-box input {
    flex: 1;
    padding: 8px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-input);
    color: var(--text);
  }

  .raster-list {
    flex: 1;
    overflow-y: auto;
    padding: 8px;
  }

  .raster-item {
    width: 100%;
    padding: 10px 14px;
    border-radius: var(--radius);
    text-align: left;
    margin-bottom: 4px;
  }

  .raster-item:hover {
    background: var(--bg-hover);
  }

  .raster-item.selected {
    background: var(--accent-soft);
    border: 1px solid var(--accent);
  }

  .raster-info {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  .raster-name {
    font-size: 13px;
    font-weight: 500;
  }

  .raster-size {
    font-size: 11px;
    color: var(--text-muted);
  }

  .modal-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 16px 20px;
    border-top: 1px solid var(--border-soft);
  }

  .btn {
    padding: 8px 16px;
    border-radius: var(--radius);
    font-size: 13px;
    font-weight: 500;
  }

  .btn.secondary {
    background: var(--bg-elevated);
    border: 1px solid var(--border);
  }

  .btn.primary {
    background: var(--gradient-accent);
    border: none;
    color: #14100c;
  }

  .btn:disabled {
    opacity: 0.5;
    pointer-events: none;
  }
</style>