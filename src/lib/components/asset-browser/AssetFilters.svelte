<script lang="ts">
  import {
    ASSET_KIND_OPTIONS,
    type KindFilter
  } from './types';

  let {
    search,
    activeKind,
    onSearchChange,
    onKindChange
  }: {
    search: string;
    activeKind: KindFilter;
    onSearchChange: (value: string) => void;
    onKindChange: (kind: KindFilter) => void;
  } = $props();
</script>

<aside class="filter-panel" aria-label="Фильтры ресурсов">
  <div class="panel-heading">Поиск</div>

  <input
    id="asset-search"
    class="search-input"
    type="search"
    value={search}
    oninput={(event) => onSearchChange(event.currentTarget.value)}
    placeholder="Название, Model ID..."
    aria-label="Поиск ресурсов"
  />

  <div class="panel-heading filter-heading">Тип ресурса</div>

  <div class="filter-list">
    {#each ASSET_KIND_OPTIONS as option (option.value)}
      <button
        type="button"
        class:active={activeKind === option.value}
        aria-pressed={activeKind === option.value}
        onclick={() => onKindChange(option.value)}
      >
        {option.label}
      </button>
    {/each}
  </div>
</aside>

<style>
  .filter-panel {
    min-width: 0;
    padding: 13px;
    overflow: auto;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }

  .panel-heading {
    display: block;
    margin-bottom: 11px;
    color: var(--text-dim);
    font-size: 11px;
    font-weight: 700;
  }

  .search-input {
    width: 100%;
    padding: 9px 10px;
    font-size: 11px;
  }

  .filter-heading {
    margin-top: 22px;
  }

  .filter-list {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .filter-list button {
    padding: 7px 9px;
    border-radius: 6px;
    color: var(--text-dim);
    font-size: 11px;
    text-align: left;
  }

  .filter-list button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .filter-list button.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  @media (max-width: 700px) {
    .filter-panel {
      max-height: 190px;
    }

    .filter-list {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>