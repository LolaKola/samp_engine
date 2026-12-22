<script lang="ts">
  import modelCategoryCatalog from '$lib/features/map-editor/data/gta-sa-model-categories.json';

  type AssetTab = 'objects' | 'vehicles' | 'peds';
  type ViewMode = 'grid' | 'list';
  type CategoryDefinition = { id: string; name: string; parentId: string | null };
  type AssetGroup = { id: string; name: string; items: string[]; children: AssetGroup[] };

  const categoryDefinitions = modelCategoryCatalog.categories as CategoryDefinition[];
  const modelCategories = modelCategoryCatalog.modelCategories as Record<string, string>;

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
    assets: import('$lib/features/map-editor').AssetLists | null;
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

  // Режим отображения локальный: переключение не меняет данные и не сбрасывает поиск.
  let viewMode = $state<ViewMode>('grid');
  let expandedCategories = $state<Record<string, boolean>>({
    buildings: true,
    unclassified: true
  });

  // Ограничиваем количество DOM-карточек в каждой категории: большие каталоги
  // не должны создавать тысячи кнопок при первом открытии Asset Browser.
  const ASSET_PAGE_SIZE = 120;
  let visibleAssetCounts = $state<Record<string, number>>({});

  $effect(() => {
    // Новый поиск или вкладка начинают выдачу с первой страницы.
    filter;
    assetTab;
    visibleAssetCounts = {};
  });

  function showMoreAssets(categoryId: string, total: number) {
    const current = visibleAssetCounts[categoryId] ?? ASSET_PAGE_SIZE;
    visibleAssetCounts[categoryId] = Math.min(total, current + ASSET_PAGE_SIZE);
  }

  const sourceAssets = $derived(
    !assets ? [] : assetTab === 'vehicles' ? assets.vehicles : assetTab === 'peds' ? assets.peds : assets.objects
  );

  // ID берём из штатного суффикса названия модели: «Название (1234)».
  function getModelId(label: string): string | null {
    return label.match(/\((\d+)\)\s*$/)?.[1] ?? null;
  }

  function getCategoryId(label: string): string {
    if (assetTab === 'vehicles') return 'vehicles';
    if (assetTab === 'peds') return 'peds';
    const modelId = getModelId(label);
    return modelId ? modelCategories[modelId] ?? 'unclassified' : 'unclassified';
  }

  const matchingAssets = $derived.by(() => {
    const query = filter.trim().toLocaleLowerCase();
    return query ? sourceAssets.filter((name) => name.toLocaleLowerCase().includes(query)) : sourceAssets;
  });

  const categoryTree = $derived.by(() => {
    const grouped = new Map<string, string[]>();
    for (const name of matchingAssets) {
      const id = getCategoryId(name);
      const current = grouped.get(id) ?? [];
      current.push(name);
      grouped.set(id, current);
    }

    if (assetTab !== 'objects') {
      const id = assetTab;
      return grouped.has(id)
        ? [{ id, name: id === 'vehicles' ? 'Транспорт' : 'Персонажи', items: grouped.get(id) ?? [], children: [] }]
        : [];
    }

    const definitions = [...categoryDefinitions];
    if (!definitions.some((item) => item.id === 'unclassified')) {
      definitions.push({ id: 'unclassified', name: 'Без категории', parentId: null });
    }

    const groups = new Map<string, AssetGroup>();
    for (const definition of definitions) {
      groups.set(definition.id, {
        id: definition.id,
        name: definition.name,
        items: grouped.get(definition.id) ?? [],
        children: []
      });
    }

    const roots: AssetGroup[] = [];
    for (const definition of definitions) {
      const group = groups.get(definition.id);
      if (!group) continue;
      const parent = definition.parentId ? groups.get(definition.parentId) : undefined;
      if (parent && parent.id !== group.id) parent.children.push(group);
      else roots.push(group);
    }

    const hasItems = (group: AssetGroup): boolean =>
      group.items.length > 0 || group.children.some(hasItems);

    return roots.filter(hasItems);
  });

  function countGroupItems(group: AssetGroup): number {
    return group.items.length + group.children.reduce((sum, child) => sum + countGroupItems(child), 0);
  }

  function toggleCategory(id: string) {
    expandedCategories[id] = !(expandedCategories[id] ?? false);
  }

  function handleTabKeydown(event: KeyboardEvent, currentIndex: number) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    const tabs = event.currentTarget instanceof HTMLElement
      ? Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]'))
      : [];
    if (tabs.length === 0) return;
    const nextIndex = event.key === 'ArrowLeft'
      ? (currentIndex - 1 + tabs.length) % tabs.length
      : event.key === 'ArrowRight'
        ? (currentIndex + 1) % tabs.length
        : event.key === 'Home' ? 0 : tabs.length - 1;
    tabs[nextIndex]?.focus();
    onTabChange((['objects', 'vehicles', 'peds'] as const)[nextIndex]);
  }

  function handleAssetDragStart(event: DragEvent, name: string) {
    event.dataTransfer?.setData('text/plain', name);
    if (event.dataTransfer) event.dataTransfer.effectAllowed = 'copy';
    onAssetDragStart(name);
  }
</script>

{#snippet assetCard(name: string)}
  {@const modelId = getModelId(name)}
  <button
    type="button"
    class="asset-card"
    class:list-mode={viewMode === 'list'}
    draggable="true"
    onclick={() => onAssetPlace(name)}
    ondragstart={(event) => handleAssetDragStart(event, name)}
    title="Нажмите, чтобы добавить объект, или перетащите его на сцену"
  >
    <span class="asset-preview" aria-hidden="true">
      <span class="preview-grid"></span>
      <span class="preview-symbol">{assetTab === 'vehicles' ? '▰' : assetTab === 'peds' ? '♙' : '◇'}</span>
    </span>
    <span class="asset-card-info">
      <span class="asset-name">{name}</span>
      <span class="asset-meta">
        <span class="asset-kind">{assetTab === 'vehicles' ? 'ТРАНСПОРТ' : assetTab === 'peds' ? 'ПЕРСОНАЖ' : 'GTA MODEL'}</span>
        {#if modelId}<span class="asset-id">ID {modelId}</span>{/if}
      </span>
    </span>
    <span class="asset-add" aria-hidden="true">+</span>
  </button>
{/snippet}

{#snippet categoryGroup(group: AssetGroup, depth: number)}
  <section class="category-group" style="--category-depth: {depth}">
    <button
      type="button"
      class="category-heading"
      class:root-category={depth === 0}
      aria-expanded={expandedCategories[group.id] ?? false}
      onclick={() => toggleCategory(group.id)}
    >
      <span class="chevron" class:expanded={expandedCategories[group.id] ?? false}>›</span>
      <span class="category-name">{group.name}</span>
      <span class="category-count">{countGroupItems(group)}</span>
    </button>
    {#if expandedCategories[group.id] ?? false}
      {#if group.items.length > 0}
        {@const visibleCount = visibleAssetCounts[group.id] ?? ASSET_PAGE_SIZE}
        <div class="asset-items" class:asset-grid={viewMode === 'grid'} class:asset-list-mode={viewMode === 'list'}>
          {#each group.items.slice(0, visibleCount) as name (name)}
            {@render assetCard(name)}
          {/each}
        </div>
        {#if group.items.length > visibleCount}
          <button type="button" class="load-more-assets" onclick={() => showMoreAssets(group.id, group.items.length)}>
            Показать ещё {Math.min(ASSET_PAGE_SIZE, group.items.length - visibleCount)} из {group.items.length - visibleCount}
          </button>
        {/if}
      {/if}
      {#each group.children as child (child.id)}
        {@render categoryGroup(child, depth + 1)}
      {/each}
    {/if}
  </section>
{/snippet}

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

  <div class="tabs" role="tablist" aria-label="Тип ассетов">
    <button type="button" class:active={assetTab === 'objects'} role="tab" aria-selected={assetTab === 'objects'} aria-controls="asset-browser-panel" tabindex={assetTab === 'objects' ? 0 : -1} onclick={() => onTabChange('objects')} onkeydown={(event) => handleTabKeydown(event, 0)}>
      Объекты <span>{assets?.objects.length ?? 0}</span>
    </button>
    <button type="button" class:active={assetTab === 'vehicles'} role="tab" aria-selected={assetTab === 'vehicles'} aria-controls="asset-browser-panel" tabindex={assetTab === 'vehicles' ? 0 : -1} onclick={() => onTabChange('vehicles')} onkeydown={(event) => handleTabKeydown(event, 1)}>
      Транспорт <span>{assets?.vehicles.length ?? 0}</span>
    </button>
    <button type="button" class:active={assetTab === 'peds'} role="tab" aria-selected={assetTab === 'peds'} aria-controls="asset-browser-panel" tabindex={assetTab === 'peds' ? 0 : -1} onclick={() => onTabChange('peds')} onkeydown={(event) => handleTabKeydown(event, 2)}>
      Персонажи <span>{assets?.peds.length ?? 0}</span>
    </button>
  </div>

  <div class="browser-tools">
    <label class="search">
      <span class="search-icon" aria-hidden="true">⌕</span>
      <input value={filter} oninput={(event) => onFilterChange(event.currentTarget.value)} placeholder="Поиск по названию или ID…" spellcheck="false" aria-label="Поиск ассетов" />
      {#if filter}
        <button type="button" class="clear-search" onclick={() => onFilterChange('')} aria-label="Очистить поиск">×</button>
      {/if}
    </label>
    <div class="view-switch" role="group" aria-label="Режим отображения ассетов">
      <button type="button" class:active={viewMode === 'grid'} aria-pressed={viewMode === 'grid'} onclick={() => viewMode = 'grid'} title="Карточки" aria-label="Показать карточки">▦</button>
      <button type="button" class:active={viewMode === 'list'} aria-pressed={viewMode === 'list'} onclick={() => viewMode = 'list'} title="Список" aria-label="Показать списком">☷</button>
    </div>
  </div>

  <div id="asset-browser-panel" class="asset-list" role="tabpanel" aria-label={assetTab === 'objects' ? 'Категории объектов' : assetTab === 'vehicles' ? 'Транспорт' : 'Персонажи'} tabindex="0">
    {#if loading && !assets}
      <div class="empty-state"><span class="spinner"></span>Загружаем библиотеку…</div>
    {:else if categoryTree.length === 0}
      <div class="empty-state">{filter ? 'Ничего не найдено. Измените запрос.' : 'Нет доступных ассетов. Проверьте путь GTA SA.'}</div>
    {:else}
      {#each categoryTree as group (group.id)}
        {@render categoryGroup(group, 0)}
      {/each}
    {/if}
  </div>

  <footer class="browser-footer">
    <span>{matchingAssets.length} объектов в результатах</span>
    <span>{viewMode === 'grid' ? 'Карточки' : 'Компактный список'} · нажмите или перетащите на сцену</span>
  </footer>
</section>

<style>
  .asset-browser{display:flex;flex:1;flex-direction:column;min-height:0;overflow:hidden;background:var(--bg-panel)}
  .browser-header{display:flex;align-items:center;justify-content:space-between;gap:8px;padding:14px 13px 12px}
  .heading{display:flex;flex-direction:column;gap:3px;min-width:0}
  .eyebrow{color:var(--text-muted);font-size:9px;font-weight:700;letter-spacing:.9px;text-transform:uppercase}
  .title{color:var(--text);font-size:13px;font-weight:750}
  .reload-button{padding:6px 9px;border:1px solid var(--border);border-radius:7px;color:var(--text-dim);background:var(--bg-elevated);font-size:10px;white-space:nowrap;cursor:pointer}
  .reload-button:hover:not(:disabled){color:var(--accent);border-color:var(--accent)}
  .reload-button:disabled{opacity:.55;cursor:wait}
  .error-state{margin:0 11px 9px;padding:8px 9px;border:1px solid color-mix(in srgb,var(--danger) 30%,transparent);border-radius:7px;background:color-mix(in srgb,var(--danger) 8%,transparent);color:#ffaaa6;font-size:10.5px;overflow-wrap:anywhere}
  .tabs{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:5px;padding:0 10px 10px}
  .tabs button{display:flex;flex-direction:column;align-items:flex-start;gap:4px;min-width:0;padding:8px 9px;border:1px solid var(--border-soft);border-radius:8px;color:var(--text-muted);background:var(--bg-elevated);font-size:10px;text-align:left;cursor:pointer;transition:border-color 120ms ease,background 120ms ease,color 120ms ease}
  .tabs button span{color:var(--text-dim);font-size:9px;font-variant-numeric:tabular-nums}
  .tabs button.active{border-color:color-mix(in srgb,var(--accent) 48%,var(--border));background:var(--accent-soft);color:var(--accent)}
  .browser-tools{display:flex;align-items:center;gap:6px;padding:0 10px 9px}
  .search{display:flex;flex:1;align-items:center;gap:7px;min-width:0;padding:0 9px;border:1px solid var(--border);border-radius:8px;background:var(--bg-input)}
  .search:focus-within{border-color:var(--accent);box-shadow:0 0 0 2px var(--accent-soft)}
  .search-icon{color:var(--text-muted);font-size:17px;line-height:1}
  .search input{width:100%;min-width:0;height:32px;margin:0;padding:0;border:0;outline:0;background:transparent;color:var(--text);font-size:11px}
  .clear-search{color:var(--text-muted);font-size:16px;cursor:pointer}
  .view-switch{display:flex;flex-shrink:0;gap:2px;padding:3px;border:1px solid var(--border);border-radius:8px;background:var(--bg-elevated)}
  .view-switch button{display:grid;width:27px;height:26px;place-items:center;border:0;border-radius:5px;background:transparent;color:var(--text-muted);font-size:16px;cursor:pointer}
  .view-switch button:hover{color:var(--text)}
  .view-switch button.active{background:var(--accent-soft);color:var(--accent)}
  .asset-list{flex:1;min-height:0;overflow:auto;padding:2px 7px 10px;scrollbar-gutter:stable}
  .category-group{min-width:0;margin:0 0 5px}
  .category-heading{width:100%;display:flex;align-items:center;gap:7px;min-height:30px;padding:6px 8px 6px calc(8px + var(--category-depth,0)*10px);border:1px solid transparent;border-radius:7px;background:transparent;color:var(--text-dim);text-align:left;cursor:pointer;transition:background 120ms ease,border-color 120ms ease}
  .category-heading.root-category{border-color:var(--border-soft);background:var(--bg-elevated);color:var(--text)}
  .category-heading:hover{border-color:var(--border);background:var(--bg-hover)}
  .chevron{display:inline-block;color:var(--text-muted);font-size:17px;line-height:12px;transition:transform 120ms ease}
  .chevron.expanded{transform:rotate(90deg)}
  .category-name{flex:1;min-width:0;font-size:10px;font-weight:700}
  .category-count{min-width:22px;padding:2px 5px;border-radius:10px;background:var(--bg-input);color:var(--text-muted);font-size:9px;font-variant-numeric:tabular-nums;text-align:center}
  .asset-items{display:grid;gap:6px;padding:7px 2px 8px 10px}
  .load-more-assets{display:block;width:calc(100% - 12px);margin:0 0 8px 10px;padding:7px 9px;border:1px solid var(--border-soft);border-radius:7px;background:var(--bg-elevated);color:var(--text-muted);font-size:9px;cursor:pointer;transition:border-color 120ms ease,color 120ms ease,background 120ms ease}
  .load-more-assets:hover{border-color:var(--accent);background:var(--accent-soft);color:var(--accent)}
  .asset-items.asset-grid{grid-template-columns:repeat(auto-fill,minmax(112px,1fr))}
  .asset-items.asset-list-mode{grid-template-columns:minmax(0,1fr);gap:3px;padding-left:9px}
  .asset-card{position:relative;display:flex;min-width:0;flex-direction:column;overflow:hidden;padding:0;border:1px solid var(--border-soft);border-radius:9px;background:var(--bg-elevated);color:var(--text);text-align:left;cursor:grab;user-select:none;transition:transform 130ms ease,border-color 130ms ease,background 130ms ease,box-shadow 130ms ease}
  .asset-card:hover,.asset-card:focus-visible{z-index:1;transform:translateY(-1px);border-color:color-mix(in srgb,var(--accent) 55%,var(--border));outline:0;background:var(--bg-hover);box-shadow:0 5px 16px #00000020}
  .asset-card:active{cursor:grabbing;transform:scale(.985)}
  .asset-preview{position:relative;display:grid;min-height:67px;place-items:center;overflow:hidden;border-bottom:1px solid var(--border-soft);background:radial-gradient(ellipse at 50% 65%,color-mix(in srgb,var(--accent) 15%,var(--bg-elevated)),var(--bg-input) 72%)}
  .preview-grid{position:absolute;inset:0;background-image:linear-gradient(color-mix(in srgb,var(--border) 35%,transparent) 1px,transparent 1px),linear-gradient(90deg,color-mix(in srgb,var(--border) 35%,transparent) 1px,transparent 1px);background-size:14px 14px;mask-image:linear-gradient(to bottom,transparent,#000)}
  .preview-symbol{position:relative;color:var(--accent);font-size:31px;font-weight:300;line-height:1;text-shadow:0 4px 16px color-mix(in srgb,var(--accent) 25%,transparent)}
  .asset-card-info{display:flex;min-width:0;flex-direction:column;gap:7px;padding:8px}
  .asset-name{display:-webkit-box;overflow:hidden;color:var(--text);font-size:10px;font-weight:650;line-height:1.35;-webkit-box-orient:vertical;-webkit-line-clamp:2;line-clamp:2;overflow-wrap:anywhere}
  .asset-meta{display:flex;align-items:center;justify-content:space-between;gap:4px;min-width:0}
  .asset-kind{overflow:hidden;color:var(--text-muted);font-size:7px;font-weight:750;letter-spacing:.55px;text-overflow:ellipsis;white-space:nowrap}
  .asset-id{flex-shrink:0;padding:2px 4px;border:1px solid var(--border-soft);border-radius:4px;color:var(--text-dim);font-family:var(--font-mono,monospace);font-size:8px;font-variant-numeric:tabular-nums}
  .asset-add{position:absolute;top:6px;right:6px;display:grid;width:20px;height:20px;place-items:center;border:1px solid var(--border);border-radius:6px;background:var(--bg-panel);color:var(--accent);font-size:15px;opacity:0;transform:translateY(2px);transition:opacity 120ms ease,transform 120ms ease}
  .asset-card:hover .asset-add,.asset-card:focus-visible .asset-add{opacity:1;transform:translateY(0)}
  .asset-card.list-mode{flex-direction:row;align-items:center;gap:8px;min-height:43px;padding:5px 8px}
  .asset-card.list-mode .asset-preview{width:34px;min-width:34px;min-height:30px;height:30px;border:1px solid var(--border-soft);border-radius:6px}
  .asset-card.list-mode .preview-symbol{font-size:17px}
  .asset-card.list-mode .preview-grid{background-size:9px 9px}
  .asset-card.list-mode .asset-card-info{flex:1;flex-direction:row;align-items:center;justify-content:space-between;gap:8px;padding:0}
  .asset-card.list-mode .asset-name{display:block;flex:1;min-width:0;text-overflow:ellipsis;white-space:nowrap}
  .asset-card.list-mode .asset-meta{justify-content:flex-end}
  .asset-card.list-mode .asset-add{position:static;opacity:1;transform:none}
  .empty-state{display:flex;min-height:100px;align-items:center;justify-content:center;gap:8px;padding:18px;color:var(--text-muted);font-size:10.5px;text-align:center}
  .spinner{width:12px;height:12px;border:1.5px solid var(--border);border-top-color:var(--accent);border-radius:50%;animation:spin 800ms linear infinite}
  @keyframes spin{to{transform:rotate(360deg)}}
  .browser-footer{display:flex;flex-direction:column;gap:3px;padding:8px 12px;border-top:1px solid var(--border-soft);color:var(--text-muted);font-size:9px}
</style>