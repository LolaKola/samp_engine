<script lang="ts">
  import type {
    AssetEntry,
    AssetKind,
    AssetGridState
  } from './types';

  let {
    state,
    assets,
    totalAssets,
    selectedAssetId,
    currentPage,
    totalPages,
    visibleStart,
    visibleEnd,
    kindLabel,
    onSelect,
    onPreviousPage,
    onNextPage
  }: {
    state: AssetGridState;
    assets: AssetEntry[];
    totalAssets: number;
    selectedAssetId: string | null;
    currentPage: number;
    totalPages: number;
    visibleStart: number;
    visibleEnd: number;
    kindLabel: (kind: AssetKind) => string;
    onSelect: (assetId: string) => void;
    onPreviousPage: () => void;
    onNextPage: () => void;
  } = $props();
</script>

<div class="results-panel">
  {#if state === 'loading'}
    <div class="empty-state">
      <div class="empty-title">Индексация ресурсов</div>
      <p>Сканируем файлы и IMG-архивы...</p>
    </div>

  {:else if state === 'unavailable'}
    <div class="empty-state">
      <div class="empty-title">Каталог не загружен</div>
      <p>Выбери папку GTA San Andreas, чтобы начать индексацию.</p>
    </div>

  {:else if state === 'empty'}
    <div class="empty-state">
      <div class="empty-title">Ресурсы не найдены</div>
      <p>Измени поисковый запрос или фильтр.</p>
    </div>

  {:else}
    <div class="results-heading">
      <span>Ресурсы</span>
      <span>{totalAssets.toLocaleString('ru-RU')} найдено</span>
    </div>

    <div class="asset-grid">
      {#each assets as asset (asset.id)}
        <button
          type="button"
          class="asset-card"
          class:selected={selectedAssetId === asset.id}
          aria-pressed={selectedAssetId === asset.id}
          title={asset.name}
          onclick={() => onSelect(asset.id)}
          draggable="true"
          ondragstart={(event) => {
            const transfer = event.dataTransfer;

            if (!transfer) return;

            transfer.setData('application/x-samp-asset-id', asset.id);
            transfer.effectAllowed = 'copy';
          }}
        >
          <span class="asset-format">
            {asset.format.toUpperCase()}
          </span>

          <span class="asset-name">
            {asset.name}
          </span>

          {#if asset.model_id !== null}
            <span class="asset-model-id">
              Model ID: {asset.model_id}
            </span>
          {/if}

          <span class="asset-kind">
            {kindLabel(asset.kind)}
          </span>
        </button>
      {/each}
    </div>

    {#if totalPages > 1}
      <div class="pagination">
        <span>
          Показано {visibleStart}–{visibleEnd}
          из {totalAssets.toLocaleString('ru-RU')}
        </span>

        <div class="page-controls">
          <button
            type="button"
            onclick={onPreviousPage}
            disabled={currentPage === 0}
          >
            Назад
          </button>

          <span>
            {currentPage + 1} / {totalPages}
          </span>

          <button
            type="button"
            onclick={onNextPage}
            disabled={currentPage >= totalPages - 1}
          >
            Далее
          </button>
        </div>
      </div>
    {/if}
  {/if}
</div>

<style>
  .results-panel {
    min-width: 0;
    min-height: 0;
    padding: 13px;
    overflow: auto;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }

  .results-heading {
    display: flex;
    justify-content: space-between;
    margin-bottom: 12px;
    color: var(--text-dim);
    font-size: 11px;
    font-weight: 600;
  }

  .results-heading span:last-child {
    color: var(--text-muted);
    font-weight: 400;
  }

  .asset-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(145px, 1fr));
    gap: 9px;
  }

  .asset-card {
    display: flex;
    min-width: 0;
    flex-direction: column;
    align-items: flex-start;
    gap: 7px;
    padding: 11px;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    background: var(--bg);
    text-align: left;
  }

  .asset-card:hover {
    border-color: var(--border);
    background: var(--bg-hover);
  }

  .asset-card.selected {
    border-color: var(--accent-dim);
    background: var(--accent-soft);
  }

  .asset-format {
    display: inline-flex;
    padding: 3px 6px;
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--accent);
    font-size: 9px;
    font-weight: 800;
    letter-spacing: 0.5px;
  }

  .asset-name {
    width: 100%;
    overflow: hidden;
    color: var(--text);
    font-size: 11px;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .asset-model-id,
  .asset-kind {
    color: var(--text-muted);
    font-size: 10px;
  }

  .pagination {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--border-soft);
    color: var(--text-muted);
    font-size: 10px;
  }

  .page-controls {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .page-controls button {
    padding: 5px 9px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font-size: 10px;
  }

  .page-controls button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .page-controls button:disabled {
    cursor: not-allowed;
    opacity: 0.4;
  }

  .empty-state {
    display: flex;
    height: 100%;
    min-height: 180px;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 7px;
    text-align: center;
  }

  .empty-title {
    color: var(--text);
    font-size: 13px;
    font-weight: 600;
  }

  .empty-state p {
    max-width: 300px;
    color: var(--text-muted);
    font-size: 11px;
  }
</style>