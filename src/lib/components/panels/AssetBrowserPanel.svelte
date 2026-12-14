<script lang="ts">
  import { onMount } from 'svelte';
  import { get } from 'svelte/store';
  import { backgroundJobClient, backgroundJobs } from '$lib/features/background-jobs';
  import { open } from '@tauri-apps/plugin-dialog';
  import { appSettings } from '$lib/stores/app';
  import { projectInfo } from '$lib/stores/project';
  import AssetFilters from '../asset-browser/AssetFilters.svelte';
  import AssetGrid from '../asset-browser/AssetGrid.svelte';
  import AssetDetails from '../asset-browser/AssetDetails.svelte';
  import AssetPreview from '../asset-browser/AssetPreview.svelte';

  import {
    ASSET_KIND_OPTIONS,
    type AssetCatalog,
    type AssetGridState,
    type AssetKind,
    type AssetSource,
    type KindFilter
  } from '../asset-browser/types';

  const PAGE_SIZE = 100;

  let root = $state(get(appSettings).gta_sa_path);
  let catalog = $state.raw<AssetCatalog | null>(null);
  let selectedAssetId = $state<string | null>(null);

  let search = $state('');
  let activeKind = $state<KindFilter>('all');

  let currentPage = $state(0);

  let isScanning = $state(false);
  let error = $state('');

  let inspectorWidth = $state(280);

  let inspectorResizeStartX = 0;
  let inspectorResizeStartWidth = 280;
  let resizingInspector = false;

  function startInspectorResize(event: PointerEvent) {
    if (event.button !== 0) return;

    event.preventDefault();

    resizingInspector = true;
    inspectorResizeStartX = event.clientX;
    inspectorResizeStartWidth = inspectorWidth;

    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function moveInspectorResize(event: PointerEvent) {
    if (!resizingInspector) return;

    inspectorWidth = Math.max(
      220,
      Math.min(
        480,
        inspectorResizeStartWidth + inspectorResizeStartX - event.clientX
      )
    );
  }

  function endInspectorResize() {
    resizingInspector = false;
  }

  function onInspectorResizeKeydown(event: KeyboardEvent) {
    const step = event.shiftKey ? 40 : 10;

    if (event.key === 'ArrowLeft') {
      inspectorWidth = Math.min(480, inspectorWidth + step);
    } else if (event.key === 'ArrowRight') {
      inspectorWidth = Math.max(220, inspectorWidth - step);
    } else {
      return;
    }

    event.preventDefault();
  }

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

  let previewRoot = $derived(
    selectedAsset
      ? (catalog?.roots.find(
          (source) => source.id === selectedAsset.source_id
        )?.path ?? root)
      : root
  );

  let resultsState = $derived.by((): AssetGridState => {
    if (isScanning && !catalog) return 'loading';

    if (!catalog) return 'unavailable';

    if (filteredAssets.length === 0) return 'empty';

    return 'ready';
  });

  function setSearch(value: string) {
    search = value;
    currentPage = 0;
  }

  function setKindFilter(kind: KindFilter) {
    activeKind = kind;
    currentPage = 0;
  }

  function selectAsset(assetId: string) {
    selectedAssetId = assetId;
  }

  function previousPage() {
    currentPage = Math.max(0, currentPage - 1);
  }

  function nextPage() {
    currentPage = Math.min(totalPages - 1, currentPage + 1);
  }

  function kindLabel(kind: AssetKind): string {
    return ASSET_KIND_OPTIONS.find(
      (option) => option.value === kind
    )?.label ?? kind;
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

      const jobId = await backgroundJobClient.startAssetCatalogScan(
        normalizedRoot,
        activeProject?.root ?? null
      );

      const job = await backgroundJobs.waitFor<AssetCatalog>(jobId);

      if (request !== scanRequest) return;

      if (!job.result) {
        throw new Error('Asset Browser завершил сканирование без каталога');
      }

      const result = job.result;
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

  <div
    class="browser-content"
    style={`--inspector-width: ${inspectorWidth}px;`}
  >
    <AssetFilters
      search={search}
      activeKind={activeKind}
      onSearchChange={setSearch}
      onKindChange={setKindFilter}
    />

    <AssetGrid
      state={resultsState}
      assets={visibleAssets}
      totalAssets={filteredAssets.length}
      selectedAssetId={selectedAssetId}
      currentPage={currentPage}
      totalPages={totalPages}
      visibleStart={visibleStart}
      visibleEnd={visibleEnd}
      kindLabel={kindLabel}
      onSelect={selectAsset}
      onPreviousPage={previousPage}
      onNextPage={nextPage}
    />

    <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (фокусируемый separator реализует управляемый с клавиатуры resize-разделитель) -->
    <div
      class="inspector-resizer"
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      aria-label="Изменить ширину правой панели"
      aria-valuemin={220}
      aria-valuemax={480}
      aria-valuenow={inspectorWidth}
      title="Перетащи, чтобы изменить ширину правой панели"
      onpointerdown={startInspectorResize}
      onpointermove={moveInspectorResize}
      onpointerup={endInspectorResize}
      onpointercancel={endInspectorResize}
      onkeydown={onInspectorResizeKeydown}
    ></div>

    <div class="asset-inspector">
      <AssetPreview
        asset={selectedAsset}
        root={previewRoot}
        onAssetDrop={selectAsset}
      />

      <AssetDetails
        asset={selectedAsset}
        kindLabel={kindLabel}
        formatBytes={formatBytes}
        formatDate={formatDate}
        sourceLabel={sourceLabel}
      />
    </div>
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
    grid-template-columns:
      205px
      minmax(0, 1fr)
      8px
      minmax(220px, var(--inspector-width));
    gap: 12px;
    min-height: 0;
  }

  .asset-inspector {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex-direction: column;
    gap: 12px;
    overflow: hidden;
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

    .asset-inspector {
      display: none;
    }

    .inspector-resizer {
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
  }

  .inspector-resizer {
    position: relative;
    display: grid;
    width: 8px;
    min-width: 8px;
    min-height: 0;
    place-items: stretch center;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    cursor: col-resize;
    touch-action: none;
    appearance: none;
    border: 0;
    padding: 0;
    font: inherit;
    color: inherit;
  }

  .inspector-resizer::before {
    width: 2px;
    height: 100%;
    border-radius: 4px;
    background: var(--border-soft);
    content: '';
    transition: background 0.15s ease;
  }

  .inspector-resizer:hover::before,
  .inspector-resizer:focus-visible::before {
    background: var(--accent);
  }
</style>