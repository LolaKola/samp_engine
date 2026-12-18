<script lang="ts">
  import { onMount } from 'svelte';
  import { appSettings } from '$lib/stores/app';
  import TexturePickerModal from '$lib/components/map-editor/asset-browser/TexturePickerModal.svelte';
  import EditorToolbar from '$lib/components/map-editor/toolbar/EditorToolbar.svelte';
  import EditorStatusBar from '$lib/components/map-editor/status-bar/EditorStatusBar.svelte';
  import AssetBrowser from '$lib/components/map-editor/asset-browser/AssetBrowser.svelte';
  import SceneHierarchy from '$lib/components/map-editor/hierarchy/SceneHierarchy.svelte';
  import Inspector from '$lib/components/map-editor/inspector/Inspector.svelte';
  import ViewportHost from '$lib/components/map-editor/viewport/ViewportHost.svelte';
  import type { SceneObject } from '$lib/features/map-editor/state/scene';
  import { mapEditorClient, type AssetLists } from '$lib/features/map-editor';

  import {
    sceneObjects,
    selectedSceneObjectId,
    sceneSyncError,
    addSceneObject,
    selectSceneObject,
    updateSceneObject,
    removeSceneObject,
    setSceneRendererReady
  } from '$lib/features/map-editor/state/scene';

  let showTexturePicker = $state(false);
  let pickerTxdName = $state('');

  let host: HTMLDivElement;
  let tool = $state<'select' | 'place'>('select');
  let assets = $state<AssetLists | null>(null);
  let assetErr = $state('');
  let loading = $state(false);
  let filter = $state('');
  let status = $state('Vulkan…');
  let assetTab = $state<'objects' | 'vehicles' | 'peds'>('objects');
  let placeName = $state('object');
  let placeModelId = $state(0);
  let vkReady = $state(false);

  let txdName = $state('generic');

  const selectedObject = $derived(
    $sceneObjects.find((object) => object.id === $selectedSceneObjectId) ?? null
  );

  // Загрузка текстуры из TXD в Vulkan-рендерер
  async function loadTxd() {
    const root = $appSettings.gta_sa_path;
    if (!root) { status = 'Укажи путь GTA SA в Настройках'; return; }
    pickerTxdName = txdName.trim() || 'generic';
    // Прячем нативный HWND, чтобы модалка была видна поверх WebView
    mapEditorClient.setViewportVisible(false).catch(() => {});
    showTexturePicker = true;
  }

  function handleApplyTexture(rasterName: string) {
    // Возвращаем нативный вьюпорт на место
    mapEditorClient.setViewportVisible(true).catch(() => {});

    showTexturePicker = false;
    const root = $appSettings.gta_sa_path;
    if (!root) return;
    mapEditorClient.applyTexture(root, pickerTxdName, rasterName).then(() => {
      status = `Текстура «${rasterName}» из ${pickerTxdName} применена`;
    }).catch(e => {
      status = `Ошибка: ${e}`;
    });
  }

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
      assets = await mapEditorClient.getAssetLists(root);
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
    const root = $appSettings.gta_sa_path.trim();

    if (!root) {
      status = 'Укажи путь GTA SA в Настройках';
      return;
    }

    const n = name ?? placeName;
    const mid = modelId ?? placeModelId;

    // Расставляем новые модели по спирали.
    const index = $sceneObjects.length;
    const x = Math.cos(index * 0.7) * (2 + index * 0.4);
    const y = Math.sin(index * 0.7) * (2 + index * 0.4);

    addSceneObject({
      name: n,
      modelId: mid,
      gtaRoot: root,
      position: [x, y, 0],
      rotationDeg: [0, 0, 0],
      scale: 1
    });

    status = `Добавлен объект: ${n}`;
  }

  function updateSelectedAxis(
    field: 'position' | 'rotationDeg',
    axis: 0 | 1 | 2,
    value: number
  ) {
    if (!selectedObject || !Number.isFinite(value)) return;

    const next: [number, number, number] = [
      ...(field === 'position'
        ? selectedObject.position
        : selectedObject.rotationDeg)
    ];

    next[axis] = value;

    if (field === 'position') {
      updateSceneObject(selectedObject.id, { position: next });
    } else {
      updateSceneObject(selectedObject.id, { rotationDeg: next });
    }
  }

  function updateSelectedScale(value: number) {
    if (!selectedObject || !Number.isFinite(value) || value <= 0) return;

    updateSceneObject(selectedObject.id, { scale: value });
  }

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
        status = await mapEditorClient.initViewport(rect);
        if (!alive) {
          // Если компонент закрыли во время инициализации, сразу останавливаем HWND.
          mapEditorClient.stopViewport().catch(() => {});
          return;
        }
        vkReady = true;

        setSceneRendererReady(true);

        // Автозагрузка тестовой текстуры
        if ($appSettings.gta_sa_path) {
          mapEditorClient.loadTexture($appSettings.gta_sa_path, 'generic').catch(() => {});
        }
      } catch (e) {
        if (!alive) return;
        status = `Vulkan error: ${e}`;
        vkReady = false;
        setSceneRendererReady(false);
        console.error('init_vulkan', e);
      }
      ro = new ResizeObserver(() => {
        panelRect()
          .then((rect) => mapEditorClient.resizeViewport(rect))
          .catch(() => {});
      });
      ro.observe(host);
      if ($appSettings.gta_sa_path) loadAssets();
    })();

    return () => {
      alive = false;
      ro?.disconnect();
      setSceneRendererReady(false);
      mapEditorClient.stopViewport().catch(() => {});
    };
  });
</script>

<div class="map">
  <!-- Левая панель: только ассеты -->
  <aside class="side">
    <AssetBrowser
      {assets}
      {assetErr}
      {loading}
      {filter}
      {assetTab}
      onReload={loadAssets}
      onFilterChange={(value) => (filter = value)}
      onTabChange={(value) => (assetTab = value)}
      onAssetDragStart={(name) => {
        const parsed = parseAssetLabel(name);
        placeName = parsed.name;
        placeModelId = parsed.id;
      }}
      onAssetPlace={(name) => {
        const parsed = parseAssetLabel(name);
        place(parsed.name, parsed.id);
      }}
    />

    <SceneHierarchy
      objects={$sceneObjects}
      selectedId={$selectedSceneObjectId}
      onSelect={selectSceneObject}
    />

    <Inspector
      selectedObject={selectedObject}
      onUpdateAxis={updateSelectedAxis}
      onUpdateScale={updateSelectedScale}
    />

    {#if showTexturePicker}
      <TexturePickerModal
        gtaRoot={$appSettings.gta_sa_path}
        txdName={pickerTxdName}
        onApply={handleApplyTexture}
        onClose={() => {
          showTexturePicker = false;
          // Закрыли без выбора — тоже возвращаем вьюпорт
          mapEditorClient.setViewportVisible(true).catch(() => {});
        }}
      />
    {/if}
  </aside>

  <!-- Правая колонка: тулбар + вьюпорт + статус-бар -->
  <div class="viewport-col">
    <EditorToolbar
      {tool}
      onToolChange={(nextTool) => (tool = nextTool)}
      onReconnect={() => panelRect().then((rect) => mapEditorClient.resizeViewport(rect))}
      onResetCamera={() =>
        mapEditorClient.resetCamera()
          .then(() => (status = 'Камера сброшена'))
          .catch((error) => (status = `Ошибка камеры: ${error}`))}
      onDeleteSelected={() => {
        if ($selectedSceneObjectId) removeSceneObject($selectedSceneObjectId);
      }}
      canDelete={Boolean($selectedSceneObjectId)}
      {txdName}
      onTxdNameChange={(value) => (txdName = value)}
      onLoadTexture={loadTxd}
      objectCount={$sceneObjects.length}
      {vkReady}
    />

    <ViewportHost
      bind:element={host}
      {vkReady}
      onDropAsset={(raw) => {
        const parsed = parseAssetLabel(raw);
        place(parsed.name, parsed.id);
      }}
    />

    <EditorStatusBar
      syncError={$sceneSyncError}
      {loading}
      {status}
    />    
  </div>

</div>

<style>
  .map {
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--bg-app);
  }

  .side {
    display: flex;
    flex: 0 0 300px;
    flex-direction: column;
    width: 300px;
    min-width: 260px;
    max-width: 380px;
    min-height: 0;
    overflow: hidden;
    border-right: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }

  .viewport-col {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--bg-app);
  }

  @media (max-width: 820px) {
    .side {
      flex-basis: 260px;
      width: 260px;
      min-width: 220px;
    }
  }
</style>
