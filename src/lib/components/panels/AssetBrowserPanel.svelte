<script lang="ts">
  import { onMount } from 'svelte';
  import { get } from 'svelte/store';
  import { invoke } from '@tauri-apps/api/core';
  import { open } from '@tauri-apps/plugin-dialog';
  import { appSettings } from '$lib/stores/app';
  import { projectInfo } from '$lib/stores/project';

  type AssetKind =
    | 'model'
    | 'texture_dictionary'
    | 'collision'
    | 'ipl'
    | 'ide'
    | 'image'
    | 'pawn_script'
    | 'include'
    | 'audio';

  type AssetSource =
    | {
        type: 'file';
        relative_path: string;
      }
    | {
        type: 'img';
        archive_path: string;
        entry_name: string;
        offset: number;
        size: number;
      };

  type AssetEntry = {
    id: string;
    source_id: number;
    name: string;
    format: string;
    kind: AssetKind;
    source: AssetSource;
    size_bytes: number | null;
    modified_unix_ms: number | null;
    model_id: number | null;
    txd_name: string | null;
    category: string | null;
  };

  type AssetCatalogRoot = {
    id: number;
    label: string;
    path: string;
    asset_count: number;
  };

  type AssetCatalog = {
    root: string;
    roots: AssetCatalogRoot[];
    assets: AssetEntry[];
    scanned_files: number;
    scanned_archives: number;
    truncated: boolean;
    warnings: string[];
  };

  type KindFilter = 'all' | AssetKind;

  const PAGE_SIZE = 100;

  const kindOptions: { value: KindFilter; label: string }[] = [
    { value: 'all', label: 'Все ресурсы' },
    { value: 'model', label: '3D-модели' },
    { value: 'texture_dictionary', label: 'TXD-текстуры' },
    { value: 'collision', label: 'COL-коллизии' },
    { value: 'ipl', label: 'IPL-карты' },
    { value: 'ide', label: 'IDE-данные' },
    { value: 'image', label: 'Изображения' },
    { value: 'pawn_script', label: 'Pawn-скрипты' },
    { value: 'include', label: 'Includes' },
    { value: 'audio', label: 'Аудио' }
  ];

  let root = $state(get(appSettings).gta_sa_path);
  let catalog = $state.raw<AssetCatalog | null>(null);
  let selectedAssetId = $state<string | null>(null);

  let search = $state('');
  let activeKind = $state<KindFilter>('all');

  let currentPage = $state(0);

  let isScanning = $state(false);
  let error = $state('');

  // Не даём результату старого сканирования перезаписать новый.
  let scanRequest = 0;

  let filteredAssets = $derived.by(() => {
    const term = search.trim().toLowerCase();

    return (catalog?.assets ?? []).filter((asset) => {
      if (activeKind !== 'all' && asset.kind !== activeKind) {
        return false;
      }

      if (!term) return true;

      const sourcePath =
        asset.source.type === 'file'
          ? asset.source.relative_path
          : `${asset.source.archive_path} ${asset.source.entry_name}`;

      const searchable = [
        asset.name,
        asset.format,
        asset.model_id === null ? '' : String(asset.model_id),
        asset.txd_name ?? '',
        asset.category ?? '',
        sourcePath,
        catalog?.roots.find((source) => source.id === asset.source_id)?.label ?? '',
      ]
        .join(' ')
        .toLowerCase();

      return searchable.includes(term);
    });
  });

  let totalPages = $derived(
    Math.max(1, Math.ceil(filteredAssets.length / PAGE_SIZE))
  );

  let visibleAssets = $derived(
    filteredAssets.slice(
      currentPage * PAGE_SIZE,
      (currentPage + 1) * PAGE_SIZE
    )
  );

  let visibleStart = $derived(
    filteredAssets.length === 0 ? 0 : currentPage * PAGE_SIZE + 1
  );

  let visibleEnd = $derived(
    Math.min((currentPage + 1) * PAGE_SIZE, filteredAssets.length)
  );

  let selectedAsset = $derived(
    filteredAssets.find((asset) => asset.id === selectedAssetId) ?? null
  );

  function setSearch(value: string) {
    search = value;
    currentPage = 0;
  }

  function setKindFilter(kind: KindFilter) {
    activeKind = kind;
    currentPage = 0;
  }

  function previousPage() {
    currentPage = Math.max(0, currentPage - 1);
  }

  function nextPage() {
    currentPage = Math.min(totalPages - 1, currentPage + 1);
  }

  function kindLabel(kind: AssetKind): string {
    return kindOptions.find((option) => option.value === kind)?.label ?? kind;
  }

  function sourceLabel(source: AssetSource, sourceId: number): string {
    const root = catalog?.roots.find((item) => item.id === sourceId);

    const location =
      source.type === 'file'
        ? source.relative_path
        : `${source.archive_path} → ${source.entry_name}`;

    return `${root?.label ?? 'Источник'} → ${location}`;
  }

  function formatBytes(bytes: number | null): string {
    if (bytes === null) return 'Неизвестно';

    const units = ['Б', 'КБ', 'МБ', 'ГБ'];
    let value = bytes;
    let unit = 0;

    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit++;
    }

    return `${value.toFixed(unit === 0 ? 0 : 1)} ${units[unit]}`;
  }

  function formatDate(timestamp: number | null): string {
    if (timestamp === null) return '—';

    return new Date(timestamp).toLocaleString();
  }

  async function scanAssets(targetRoot = root) {
    const normalizedRoot = targetRoot.trim();

    if (!normalizedRoot) {
      error = 'Сначала выбери папку GTA San Andreas.';
      return;
    }

    const request = ++scanRequest;

    isScanning = true;
    error = '';

    if (catalog?.root !== normalizedRoot) {
      catalog = null;
      selectedAssetId = null;
    }

    try {
      const activeProject = get(projectInfo);

      const result = await invoke<AssetCatalog>('scan_asset_catalog', {
        gtaRoot: normalizedRoot,
        projectRoot: activeProject?.root ?? null
      });

      if (request !== scanRequest) return;

      catalog = result;

      currentPage = 0;

      const previousSelectionExists = result.assets.some(
        (asset) => asset.id === selectedAssetId
      );

      if (!previousSelectionExists) {
        selectedAssetId = result.assets[0]?.id ?? null;
      }
    } catch (reason) {
      if (request !== scanRequest) return;

      catalog = null;
      selectedAssetId = null;
      error = String(reason);
    } finally {
      if (request === scanRequest) {
        isScanning = false;
      }
    }
  }

  async function chooseRoot() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Выбери папку GTA San Andreas'
      });

      if (typeof selected !== 'string') return;

      root = selected;

      appSettings.update((settings) => ({
        ...settings,
        gta_sa_path: selected
      }));

      await scanAssets(selected);
    } catch (reason) {
      error = String(reason);
    }
  }

  onMount(() => {
    if (root.trim()) {
      void scanAssets(root);
    }
  });
</script>

<section class="asset-browser">
  <header class="toolbar">
    <div>
      <div class="eyebrow">ASSET MANAGEMENT</div>
      <h1>Библиотека ресурсов</h1>
      <p class="subtitle">Ресурсы GTA San Andreas и SA-MP проекта</p>
    </div>

    <div class="toolbar-actions">
      <button class="secondary-button" onclick={chooseRoot}>
        Выбрать папку
      </button>

      <button
        class="primary-button"
        onclick={() => scanAssets()}
        disabled={!root.trim() || isScanning}
      >
        {isScanning ? 'Сканирование...' : 'Сканировать'}
      </button>
    </div>
  </header>

  <div class="root-bar">
    <span class="root-label">GTA SA:</span>
    <span class="root-path" title={root}>
      {root || 'Папка не выбрана'}
    </span>
  </div>

  {#if error}
    <div class="error-message" role="alert">
      {error}
    </div>
  {/if}

  {#if catalog}
    <div class="summary">
      <div>
        <strong>{catalog.assets.length.toLocaleString('ru-RU')}</strong>
        <span>ресурсов</span>
      </div>

      <div>
        <strong>{catalog.scanned_files.toLocaleString('ru-RU')}</strong>
        <span>файлов</span>
      </div>

      <div>
        <strong>{catalog.scanned_archives}</strong>
        <span>IMG-архивов</span>
      </div>

      <div>
        <strong>{catalog.roots.length}</strong>
        <span>источника</span>
      </div>

      {#if catalog.truncated}
        <span class="warning">Сканирование ограничено лимитами</span>
      {/if}
    </div>
  {/if}

  <div class="browser-content">
    <aside class="filter-panel">
      <div class="panel-heading">Поиск</div>

      <input
        class="search-input"
        type="search"
        value={search}
        oninput={(event) => setSearch(event.currentTarget.value)}
        placeholder="Название, Model ID..."
        aria-label="Поиск ресурсов"
      />

      <div class="panel-heading filter-heading">Тип ресурса</div>

      <div class="filter-list">
        {#each kindOptions as option (option.value)}
          <button
            class:active={activeKind === option.value}
            aria-pressed={activeKind === option.value}
            onclick={() => setKindFilter(option.value)}
          >
            {option.label}
          </button>
        {/each}
      </div>
    </aside>

    <div class="results-panel">
      {#if isScanning && !catalog}
        <div class="empty-state">
          <div class="empty-title">Индексация ресурсов</div>
          <p>Сканируем файлы и IMG-архивы...</p>
        </div>
      {:else if !catalog}
        <div class="empty-state">
          <div class="empty-title">Каталог не загружен</div>
          <p>Выбери папку GTA San Andreas, чтобы начать индексацию.</p>
        </div>
      {:else if filteredAssets.length === 0}
        <div class="empty-state">
          <div class="empty-title">Ресурсы не найдены</div>
          <p>Измени поисковый запрос или фильтр.</p>
        </div>
      {:else}
        <div class="results-heading">
          <span>Ресурсы</span>
          <span>{filteredAssets.length.toLocaleString('ru-RU')} найдено</span>
        </div>

        <div class="asset-grid">
          {#each visibleAssets as asset (asset.id)}
            <button
              class="asset-card"
              class:selected={selectedAssetId === asset.id}
              aria-pressed={selectedAssetId === asset.id}
              title={asset.name}
              onclick={() => (selectedAssetId = asset.id)}
            >
              <span class="asset-format">{asset.format.toUpperCase()}</span>
              <span class="asset-name">{asset.name}</span>

              {#if asset.model_id !== null}
                <span class="asset-model-id">Model ID: {asset.model_id}</span>
              {/if}

              <span class="asset-kind">{kindLabel(asset.kind)}</span>
            </button>
          {/each}
        </div>

        {#if totalPages > 1}
          <div class="pagination">
            <span>
              Показано {visibleStart}–{visibleEnd}
              из {filteredAssets.length.toLocaleString('ru-RU')}
            </span>

            <div class="page-controls">
              <button
                onclick={previousPage}
                disabled={currentPage === 0}
              >
                Назад
              </button>

              <span>
                {currentPage + 1} / {totalPages}
              </span>

              <button
                onclick={nextPage}
                disabled={currentPage >= totalPages - 1}
              >
                Далее
              </button>
            </div>
          </div>
        {/if}
      {/if}
    </div>

    <aside class="details-panel">
      <div class="panel-heading">Свойства ресурса</div>

      {#if selectedAsset}
        <div class="detail-format">
          {selectedAsset.format.toUpperCase()}
        </div>

        <h2 class="detail-name">{selectedAsset.name}</h2>

        <dl class="properties">
          <dt>Тип</dt>
          <dd>{kindLabel(selectedAsset.kind)}</dd>

          <dt>Размер</dt>
          <dd>{formatBytes(selectedAsset.size_bytes)}</dd>

          <dt>Model ID</dt>
          <dd>{selectedAsset.model_id ?? '—'}</dd>

          <dt>TXD</dt>
          <dd>{selectedAsset.txd_name ?? '—'}</dd>

          <dt>Категория</dt>
          <dd>{selectedAsset.category ?? '—'}</dd>

          <dt>Изменён</dt>
          <dd>{formatDate(selectedAsset.modified_unix_ms)}</dd>

          <dt>Источник</dt>
          <dd class="source-value">
            {sourceLabel(selectedAsset.source, selectedAsset.source_id)}
          </dd>
        </dl>
      {:else}
        <div class="details-empty">
          Выбери ресурс, чтобы посмотреть его свойства.
        </div>
      {/if}
    </aside>
  </div>

  {#if catalog && catalog.warnings.length > 0}
    <details class="warnings">
      <summary>Предупреждения сканера ({catalog.warnings.length})</summary>

      {#each catalog.warnings as warning, index}
        <p>{index + 1}. {warning}</p>
      {/each}
    </details>
  {/if}
</section>

<style>
  .asset-browser {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
    min-height: 0;
    padding: 22px;
    overflow: hidden;
    background: var(--bg);
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }

  .eyebrow {
    margin-bottom: 4px;
    color: var(--accent);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 1.2px;
  }

  h1 {
    font-size: 21px;
    font-weight: 650;
  }

  .subtitle {
    margin-top: 3px;
    color: var(--text-muted);
    font-size: 12px;
  }

  .toolbar-actions {
    display: flex;
    gap: 8px;
  }

  .primary-button,
  .secondary-button {
    padding: 8px 13px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    font-size: 12px;
    font-weight: 600;
  }

  .primary-button {
    border-color: transparent;
    background: var(--gradient-accent);
    color: #14100c;
  }

  .primary-button:disabled {
    cursor: not-allowed;
    opacity: 0.5;
  }

  .secondary-button {
    background: var(--bg-elevated);
    color: var(--text);
  }

  .secondary-button:hover {
    background: var(--bg-hover);
  }

  .root-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 9px 12px;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    background: var(--bg-panel);
  }

  .root-label {
    flex-shrink: 0;
    color: var(--text-muted);
    font-size: 11px;
  }

  .root-path {
    overflow: hidden;
    color: var(--text-dim);
    font-family: Consolas, monospace;
    font-size: 11px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .summary {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 22px;
    padding: 2px 3px;
  }

  .summary div {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }

  .summary strong {
    color: var(--text);
    font-size: 13px;
  }

  .summary span {
    color: var(--text-muted);
    font-size: 11px;
  }

  .summary .warning {
    color: var(--warning);
  }

  .error-message {
    padding: 10px 12px;
    border: 1px solid rgba(229, 72, 77, 0.3);
    border-radius: var(--radius);
    background: rgba(229, 72, 77, 0.08);
    color: var(--danger);
    font-size: 12px;
  }

  .browser-content {
    display: grid;
    flex: 1;
    grid-template-columns: 205px minmax(0, 1fr) 250px;
    gap: 12px;
    min-height: 0;
  }

  .filter-panel,
  .details-panel {
    min-width: 0;
    padding: 13px;
    overflow: auto;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }

  .panel-heading {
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

  .asset-format,
  .detail-format {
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

  .empty-state p,
  .details-empty {
    max-width: 300px;
    color: var(--text-muted);
    font-size: 11px;
  }

  .detail-format {
    margin-bottom: 10px;
  }

  .detail-name {
    overflow-wrap: anywhere;
    color: var(--text);
    font-size: 14px;
    font-weight: 650;
  }

  .properties {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-top: 18px;
  }

  .properties dt {
    margin-top: 7px;
    color: var(--text-muted);
    font-size: 10px;
  }

  .properties dd {
    color: var(--text);
    font-size: 11px;
  }

  .properties dd.source-value {
    overflow-wrap: anywhere;
    color: var(--text-dim);
    font-family: Consolas, monospace;
    font-size: 10px;
  }

  .details-empty {
    margin-top: 18px;
  }

  .warnings {
    flex-shrink: 0;
    color: var(--text-muted);
    font-size: 11px;
  }

  .warnings summary {
    cursor: pointer;
  }

  .warnings p {
    margin-top: 5px;
    overflow-wrap: anywhere;
  }

  @media (max-width: 1100px) {
    .browser-content {
      grid-template-columns: 185px minmax(0, 1fr);
    }

    .details-panel {
      display: none;
    }
  }

  @media (max-width: 700px) {
    .asset-browser {
      padding: 12px;
    }

    .toolbar {
      align-items: flex-start;
      flex-direction: column;
    }

    .browser-content {
      grid-template-columns: 1fr;
    }

    .filter-panel {
      max-height: 190px;
    }

    .filter-list {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>