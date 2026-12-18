<script lang="ts">
  import type { AssetLists } from '$lib/features/map-editor';

  type AssetTab = 'objects' | 'vehicles' | 'peds';

  let {
    assets,
    assetErr,
    loading,
    filter,
    assetTab,
    onReload,
    onFilterChange,
    onTabChange,
    onAssetDragStart,
    onAssetPlace
  }: {
    assets: AssetLists | null;
    assetErr: string;
    loading: boolean;
    filter: string;
    assetTab: AssetTab;
    onReload: () => void;
    onFilterChange: (value: string) => void;
    onTabChange: (tab: AssetTab) => void;
    onAssetDragStart: (name: string) => void;
    onAssetPlace: (name: string) => void;
  } = $props();

  const sourceAssets = $derived(
    !assets ? [] : assetTab === 'vehicles' ? assets.vehicles : assetTab === 'peds' ? assets.peds : assets.objects
  );
  // Сначала считаем все совпадения, чтобы интерфейс не скрывал действие лимита.
  const matchingAssets = $derived.by(() => {
    const query = filter.trim().toLocaleLowerCase();
    return query
      ? sourceAssets.filter((name) => name.toLocaleLowerCase().includes(query))
      : sourceAssets;
  });
  // Ограничиваем только отображаемый список, не теряя общее число совпадений.
  const filteredAssets = $derived(matchingAssets.slice(0, 1000));

  /** Переключает категории стрелками, Home и End по стандарту ARIA tablist. */
  function handleTabKeydown(event: KeyboardEvent, currentIndex: number) {
    const tabKeys = ['ArrowLeft', 'ArrowRight', 'Home', 'End'];
    if (!tabKeys.includes(event.key)) return;

    event.preventDefault();
    const tabs = event.currentTarget instanceof HTMLElement
      ? Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]'))
      : [];
    if (tabs.length === 0) return;

    let nextIndex = currentIndex;
    if (event.key === 'ArrowLeft') {
      nextIndex = (currentIndex - 1 + tabs.length) % tabs.length;
    } else if (event.key === 'ArrowRight') {
      nextIndex = (currentIndex + 1) % tabs.length;
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = tabs.length - 1;
    }

    tabs[nextIndex]?.focus();
    onTabChange((['objects', 'vehicles', 'peds'] as const)[nextIndex]);
  }
</script>

<section class="asset-browser" aria-label="Браузер ассетов GTA San Andreas">
  <header class="browser-header">
    <div class="heading">
      <span class="eyebrow">Библиотека проекта</span>
      <span class="title">Ассеты GTA SA</span>
    </div>
    <button class="reload-button" onclick={onReload} disabled={loading} title="Обновить список ассетов">
      {loading ? 'Загрузка…' : 'Обновить'}
    </button>
  </header>

  {#if assetErr}
    <div class="error-state" role="alert">{assetErr}</div>
  {/if}

  <div class="tabs" role="tablist" aria-label="Категории ассетов">
    <button
      type="button"
      class:active={assetTab === 'objects'}
      role="tab"
      aria-selected={assetTab === 'objects'}
      aria-controls="asset-browser-panel"
      tabindex={assetTab === 'objects' ? 0 : -1}
      onclick={() => onTabChange('objects')}
      onkeydown={(event) => handleTabKeydown(event, 0)}
    >
      Объекты <span>{assets?.objects.length ?? 0}</span>
    </button>
    <button
      type="button"
      class:active={assetTab === 'vehicles'}
      role="tab"
      aria-selected={assetTab === 'vehicles'}
      aria-controls="asset-browser-panel"
      tabindex={assetTab === 'vehicles' ? 0 : -1}
      onclick={() => onTabChange('vehicles')}
      onkeydown={(event) => handleTabKeydown(event, 1)}
    >
      Транспорт <span>{assets?.vehicles.length ?? 0}</span>
    </button>
    <button
      type="button"
      class:active={assetTab === 'peds'}
      role="tab"
      aria-selected={assetTab === 'peds'}
      aria-controls="asset-browser-panel"
      tabindex={assetTab === 'peds' ? 0 : -1}
      onclick={() => onTabChange('peds')}
      onkeydown={(event) => handleTabKeydown(event, 2)}
    >
      Персонажи <span>{assets?.peds.length ?? 0}</span>
    </button>
  </div>

  <label class="search">
    <span class="search-icon" aria-hidden="true">⌕</span>
    <input
      value={filter}
      oninput={(event) => onFilterChange(event.currentTarget.value)}
      placeholder="Поиск по названию…"
      spellcheck="false"
      aria-label="Поиск ассетов"
    />
    {#if filter}
      <button class="clear-search" onclick={() => onFilterChange('')} aria-label="Очистить поиск">×</button>
    {/if}
  </label>

  <div
    id="asset-browser-panel"
    class="asset-list"
    role="tabpanel"
    aria-label={assetTab === 'objects' ? 'Объекты' : assetTab === 'vehicles' ? 'Транспорт' : 'Персонажи'}
    tabindex="0"
  >
    {#if loading && !assets}
      <div class="empty-state"><span class="spinner"></span>Загружаем библиотеку…</div>
    {:else if filteredAssets.length === 0}
      <div class="empty-state">
        {filter ? 'Ничего не найдено. Измените запрос.' : 'Нет доступных ассетов. Проверьте путь GTA SA.'}
      </div>
    {:else}
      {#each filteredAssets as name}
        <button
          type="button"
          class="asset-row"
          draggable="true"
          onclick={() => onAssetPlace(name)}
          ondragstart={(event) => {
            event.dataTransfer?.setData('text/plain', name);
            onAssetDragStart(name);
          }}
          title="Нажмите или перетащите на сцену"
        >
          <span class="asset-glyph" aria-hidden="true">◇</span>
          <span class="asset-name">{name}</span>
          <span class="asset-action" aria-hidden="true">+</span>
        </button>
      {/each}
    {/if}
  </div>

  {#if matchingAssets.length > filteredAssets.length}
    <p class="result-limit-notice" role="status" aria-live="polite">
      Показаны первые 1000 результатов из {matchingAssets.length}. Уточните поиск, чтобы увидеть остальные.
    </p>
  {/if}

  <footer class="browser-footer">
    <span>{filteredAssets.length} из {matchingAssets.length} совпадений</span>
    <span>Нажмите или перетащите на сцену</span>
  </footer>
</section>

<style>
  .asset-browser {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
  }

  .browser-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 14px 13px 12px;
  }

  .heading { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  .eyebrow {
    color: var(--text-muted);
    font-size: 9px;
    font-weight: 700;
    letter-spacing: 0.9px;
    text-transform: uppercase;
  }
  .title { color: var(--text); font-size: 13px; font-weight: 700; }

  .reload-button {
    padding: 6px 9px;
    border: 1px solid var(--border);
    border-radius: 7px;
    color: var(--text-dim);
    background: var(--bg-elevated);
    font-size: 10px;
    white-space: nowrap;
  }
  .reload-button:hover:not(:disabled) { color: var(--accent); border-color: var(--accent); }
  .reload-button:disabled { opacity: 0.55; cursor: wait; }

  .error-state {
    margin: 0 11px 9px;
    padding: 8px 9px;
    border: 1px solid color-mix(in srgb, var(--danger) 30%, transparent);
    border-radius: 7px;
    background: color-mix(in srgb, var(--danger) 8%, transparent);
    color: #ffaaa6;
    font-size: 10.5px;
    overflow-wrap: anywhere;
  }

  .tabs { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 4px; padding: 0 10px 10px; }
  .tabs button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    min-width: 0;
    padding: 7px 8px;
    border: 1px solid var(--border-soft);
    border-radius: 7px;
    color: var(--text-muted);
    background: var(--bg-elevated);
    font-size: 10px;
    text-align: left;
  }
  .tabs button span { color: var(--text-dim); font-size: 9px; font-variant-numeric: tabular-nums; }
  .tabs button:hover { border-color: var(--border); color: var(--text); }
  .tabs button.active {
    border-color: color-mix(in srgb, var(--accent) 45%, var(--border));
    background: var(--accent-soft);
    color: var(--accent);
  }
  .tabs button.active span { color: var(--accent); opacity: 0.8; }

  .search {
    display: flex;
    align-items: center;
    gap: 7px;
    margin: 0 10px 9px;
    padding: 0 9px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-input);
  }
  .search:focus-within { border-color: var(--accent); box-shadow: 0 0 0 2px var(--accent-soft); }
  .search-icon { color: var(--text-muted); font-size: 17px; line-height: 1; }
  .search input {
    width: 100%;
    min-width: 0;
    height: 32px;
    margin: 0;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--text);
    font-size: 11px;
  }
  .search input:focus { outline: 0; }
  .clear-search { color: var(--text-muted); font-size: 16px; }
  .clear-search:hover { color: var(--text); }

  .asset-list { flex: 1; min-height: 0; overflow: auto; padding: 2px 6px 8px; }
  .asset-row {
    width: 100%;
    border: 1px solid transparent;
    background: transparent;
    text-align: left;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 31px;
    padding: 5px 8px;
    border-radius: 6px;
    color: var(--text-dim);
    cursor: grab;
    user-select: none;
    font-size: 11px;
  }
  .asset-row:hover, .asset-row:focus-visible {
    border-color: var(--border-soft);
    outline: 0;
    background: var(--bg-hover);
    color: var(--text);
  }
  .asset-glyph { color: var(--accent); font-size: 14px; }
  .asset-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .asset-action { color: var(--text-muted); font-size: 15px; opacity: 0; }
  .asset-row:hover .asset-action, .asset-row:focus-visible .asset-action { opacity: 1; color: var(--accent); }

  .empty-state {
    display: flex;
    min-height: 100px;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 18px;
    color: var(--text-muted);
    font-size: 10.5px;
    text-align: center;
  }
  .spinner {
    width: 12px;
    height: 12px;
    border: 1.5px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 800ms linear infinite;
  }
  @keyframes spin { to { transform: rotate(360deg); } }

  .result-limit-notice {
    margin: 0 10px 7px;
    padding: 7px 8px;
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--border));
    border-radius: 6px;
    background: var(--accent-soft);
    color: var(--text-dim);
    font-size: 9px;
    line-height: 1.4;
  }

  .browser-footer {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 12px;
    border-top: 1px solid var(--border-soft);
    color: var(--text-muted);
    font-size: 9px;
  }
</style>
