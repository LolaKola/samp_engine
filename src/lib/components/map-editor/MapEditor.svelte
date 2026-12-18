<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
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
    updateSceneObjects,
    translateSceneObjectsWorld,
    rotateSceneObjectsWorld,
    scaleSceneObjectsWorld,
    removeSceneObject,
    toggleSceneObjectVisibility,
    toggleSceneObjectLock,
    setSceneObjectsVisibility,
    setSceneObjectsLock,
    removeSceneObjects,
    setSceneObjectsParent,
    detachSceneObjects,
    setSceneRendererReady,
    canUndoScene,
    canRedoScene,
    undoScene,
    redoScene
  } from '$lib/features/map-editor/state/scene';

  let showTexturePicker = $state(false);
  let pickerTxdName = $state('');

  // $state нужен, чтобы bind:this обновлял ссылку для ResizeObserver и расчёта viewport.
  let host = $state<HTMLDivElement>(null!);
  // Начальные размеры берутся из общих настроек и восстанавливаются после перезапуска.
  let sidebarWidth = $state($appSettings.mapEditorLayout.sidebarWidth);
  let resizingSidebar = $state(false);
  let resizeStartX = 0;
  let resizeStartWidth = 300;
  let sidebarPanels = $state<HTMLDivElement>(null!);
  let assetPanel = $state<HTMLDivElement>(null!);
  let assetPanelHeight = $state($appSettings.mapEditorLayout.assetBrowserHeight);
  let resizingSidebarPanels = $state(false);
  let resizeStartY = 0;
  let resizeStartAssetHeight = 0;
  let sidebarPanelsHeight = $state(0);
  let tool = $state<'select' | 'move' | 'rotate' | 'scale' | 'place'>('select');
  let assets = $state<AssetLists | null>(null);
  let assetErr = $state('');
  let loading = $state(false);
  let filter = $state('');
  let status = $state('Vulkan…');
  let assetTab = $state<'objects' | 'vehicles' | 'peds'>('objects');
  // Иерархия хранит полный набор выделения, а общий store — активный объект Inspector.
  let selectedObjectIds = $state<string[]>([]);
  let placeName = $state('object');
  let placeModelId = $state(0);
  let vkReady = $state(false);

  let txdName = $state('generic');

  const selectedObject = $derived(
    $sceneObjects.find((object) => object.id === $selectedSceneObjectId) ?? null
  );

  // Синхронизируем выделение с внешними действиями: добавлением, удалением и Undo/Redo.
  $effect(() => {
    const existingIds = new Set($sceneObjects.map((object) => object.id));
    const validIds = selectedObjectIds.filter((id) => existingIds.has(id));
    const activeId = $selectedSceneObjectId;

    if (activeId && !validIds.includes(activeId)) {
      selectedObjectIds = [...validIds, activeId];
    } else if (!activeId && validIds.length > 0) {
      selectedObjectIds = [];
    } else if (validIds.length !== selectedObjectIds.length) {
      selectedObjectIds = validIds;
    }
  });

  // Renderer хранит только ID, GPU-ресурсы остаются исключительно на render thread.
  $effect(() => {
    const ids = [...selectedObjectIds];
    const activeId = $selectedSceneObjectId;
    if (!vkReady) return;
    mapEditorClient.setSelection(ids, activeId).catch((error) => {
      console.error('map-editor selection sync', error);
    });
  });

  // Выбранный инструмент синхронизируется с render thread без пересоздания сцены.
  $effect(() => {
    const activeTool = tool;
    if (!vkReady) return;
    const mode = activeTool === 'move' ? 'move' : activeTool === 'rotate' ? 'rotate' : activeTool === 'scale' ? 'scale' : 'hidden';
    mapEditorClient.setGizmoMode(mode).catch((error) => {
      console.error('map-editor gizmo mode sync', error);
    });
  });

  // Блокировки синхронизируются отдельной лёгкой командой, без повторной загрузки DFF.
  $effect(() => {
    const ids = $sceneObjects.filter((object) => object.locked).map((object) => object.id);
    if (!vkReady) return;
    mapEditorClient.setLockedObjects(ids).catch((error) => {
      console.error('map-editor locked objects sync', error);
    });
  });

  /** Начинает изменение ширины левой панели без потери размеров viewport. */
  function startSidebarResize(event: PointerEvent) {
    if (event.button !== 0) return;

    resizingSidebar = true;
    resizeStartX = event.clientX;
    resizeStartWidth = sidebarWidth;
    // currentTarget типизирован как EventTarget, поэтому проверяем DOM-узел перед захватом указателя.
    const splitter = event.currentTarget;
    if (splitter instanceof HTMLElement) {
      splitter.setPointerCapture(event.pointerId);
    }
  }

  /** Ограничивает ширину панели и отдаёт освободившееся место viewport. */
  function moveSidebarResize(event: PointerEvent) {
    if (!resizingSidebar) return;

    sidebarWidth = Math.max(
      220,
      Math.min(420, resizeStartWidth + event.clientX - resizeStartX)
    );
  }

  /** Сохраняет геометрию панелей в общий store настроек приложения. */
  function persistMapEditorLayout() {
    appSettings.update((settings) => ({
      ...settings,
      mapEditorLayout: {
        sidebarWidth,
        assetBrowserHeight: assetPanelHeight
      }
    }));
  }

  function stopSidebarResize() {
    if (!resizingSidebar) return;
    resizingSidebar = false;
    persistMapEditorLayout();
  }

  /** Начинает изменение высоты браузера ассетов внутри левой панели. */
  function startSidebarPanelsResize(event: PointerEvent) {
    if (event.button !== 0 || !sidebarPanels || !assetPanel) return;

    const panelsRect = sidebarPanels.getBoundingClientRect();
    const assetRect = assetPanel.getBoundingClientRect();
    sidebarPanelsHeight = panelsRect.height;
    resizeStartY = event.clientY;
    resizeStartAssetHeight = assetRect.height;
    assetPanelHeight = assetRect.height;
    resizingSidebarPanels = true;

    const splitter = event.currentTarget;
    if (splitter instanceof HTMLElement) {
      splitter.setPointerCapture(event.pointerId);
    }
  }

  /** Ограничивает высоту обеих секций, сохраняя место для каждой из них. */
  function moveSidebarPanelsResize(event: PointerEvent) {
    if (!resizingSidebarPanels) return;

    const minPanelHeight = 110;
    const maxAssetHeight = Math.max(minPanelHeight, sidebarPanelsHeight - minPanelHeight);
    assetPanelHeight = Math.max(
      minPanelHeight,
      Math.min(maxAssetHeight, resizeStartAssetHeight + event.clientY - resizeStartY)
    );
  }

  function stopSidebarPanelsResize() {
    if (!resizingSidebarPanels) return;
    resizingSidebarPanels = false;
    persistMapEditorLayout();
  }

  /** Управляет высотой секций клавиатурой. */
  function handleSidebarPanelsSplitterKeydown(event: KeyboardEvent) {
    if (!sidebarPanels || !assetPanel) return;

    // Считываем актуальные размеры и при первом нажатии клавиши.
    sidebarPanelsHeight = sidebarPanels.getBoundingClientRect().height;
    if (assetPanelHeight <= 0) {
      assetPanelHeight = assetPanel.getBoundingClientRect().height;
    }

    const minPanelHeight = 110;
    const maxAssetHeight = Math.max(minPanelHeight, sidebarPanelsHeight - minPanelHeight);

    if (event.key === 'ArrowUp') {
      event.preventDefault();
      assetPanelHeight = Math.max(minPanelHeight, assetPanelHeight - 12);
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      assetPanelHeight = Math.min(maxAssetHeight, assetPanelHeight + 12);
    } else if (event.key === 'Home') {
      event.preventDefault();
      assetPanelHeight = minPanelHeight;
    } else if (event.key === 'End') {
      event.preventDefault();
      assetPanelHeight = maxAssetHeight;
    } else {
      return;
    }

    // Клавиатурное изменение сохраняется сразу после применения.
    persistMapEditorLayout();
  }

  /** Обрабатывает Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z и Ctrl/Cmd+Y вне текстовых полей. */
  function handleHistoryKeydown(event: KeyboardEvent) {
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return;

    const target = event.target;
    if (
      target instanceof HTMLElement &&
      (target.isContentEditable ||
        target.closest('input, textarea, select, [contenteditable="true"]'))
    ) {
      return;
    }

    const key = event.key.toLowerCase();
    if (key === 'z') {
      event.preventDefault();
      if (event.shiftKey) {
        redoScene();
      } else {
        undoScene();
      }
    } else if (key === 'y' && !event.shiftKey) {
      event.preventDefault();
      redoScene();
    }
  }

  /** Поддерживает изменение ширины разделителя с клавиатуры. */
  function handleSidebarSplitterKeydown(event: KeyboardEvent) {
    if (event.key === 'ArrowLeft') {
      event.preventDefault();
      sidebarWidth = Math.max(220, sidebarWidth - 12);
    } else if (event.key === 'ArrowRight') {
      event.preventDefault();
      sidebarWidth = Math.min(420, sidebarWidth + 12);
    } else if (event.key === 'Home') {
      event.preventDefault();
      sidebarWidth = 220;
    } else if (event.key === 'End') {
      event.preventDefault();
      sidebarWidth = 420;
    } else {
      return;
    }

    // Не записываем настройки на каждое движение указателя — только по завершении действия.
    persistMapEditorLayout();
  }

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

    const objectId = addSceneObject({
      name: n,
      modelId: mid,
      gtaRoot: root,
      position: [x, y, 0],
      rotationDeg: [0, 0, 0],
      scale: 1
    });

    // Новый объект становится единственным выделенным, не наследуя старую группу.
    selectedObjectIds = [objectId];
    status = `Добавлен объект: ${n}`;
  }

  /** Возвращает ID группы или активного объекта для изменения трансформации. */
  function getTransformTargetIds(): string[] {
    return selectedObjectIds.length > 1
      ? selectedObjectIds
      : selectedObject
        ? [selectedObject.id]
        : [];
  }

  function updateSelectedAxis(
    field: 'position' | 'rotationDeg',
    axis: 0 | 1 | 2,
    value: number
  ) {
    if (!selectedObject || !Number.isFinite(value)) return;

    const next: [number, number, number] = [
      ...(field === 'position' ? selectedObject.position : selectedObject.rotationDeg)
    ];
    next[axis] = value;

    if (field === 'position') {
      // Перемещение применяется ко всей ветви выбранных корневых объектов.
      translateSceneObjectsWorld(getTransformTargetIds(), selectedObject.id, next);
    } else {
      updateSceneObjects(getTransformTargetIds(), { rotationDeg: next });
    }
  }

  function updateSelectedScale(value: number) {
    if (!selectedObject || !Number.isFinite(value) || value <= 0 || value > 1000) return;
    updateSceneObjects(getTransformTargetIds(), { scale: value });
  }

  /** Сбрасывает выбранную группу трансформации одной операцией истории. */
  function resetSelectedTransform(field: 'position' | 'rotationDeg' | 'scale') {
    if (!selectedObject) return;

    if (field === 'position') {
      translateSceneObjectsWorld(getTransformTargetIds(), selectedObject.id, [0, 0, 0]);
    } else if (field === 'rotationDeg') {
      updateSceneObjects(getTransformTargetIds(), { rotationDeg: [0, 0, 0] });
    } else {
      updateSceneObjects(getTransformTargetIds(), { scale: 1 });
    }
  }

  /** Сбрасывает всю трансформацию выбранной группы одной операцией истории. */
  function resetSelectedAllTransforms() {
    if (!selectedObject) return;

    updateSceneObjects(getTransformTargetIds(), {
      position: [0, 0, 0],
      rotationDeg: [0, 0, 0],
      scale: 1
    });
  }

  $effect(() => {
    void $appSettings.gta_sa_path;
    if ($appSettings.gta_sa_path && !assets && !loading) loadAssets();
  });

  onMount(() => {
    let ro: ResizeObserver | null = null;
    let alive = true;
    let unlistenPicked: (() => void) | null = null;
    let unlistenGizmo: (() => void) | null = null;
    let unlistenGizmoRotate: (() => void) | null = null;
    let unlistenGizmoScale: (() => void) | null = null;

    // Выбор приходит из Win32/Vulkan viewport, а не из DOM WebView.
    listen<{ objectId: string | null; additive: boolean }>('map-editor-object-picked', (event) => {
      if (!alive) return;
      const { objectId, additive } = event.payload;

      if (!objectId) {
        if (!additive) {
          selectedObjectIds = [];
          selectSceneObject(null);
        }
        return;
      }

      if (!additive) {
        selectedObjectIds = [objectId];
        selectSceneObject(objectId);
        return;
      }

      const alreadySelected = selectedObjectIds.includes(objectId);
      const nextIds = alreadySelected
        ? selectedObjectIds.filter((id) => id !== objectId)
        : [...selectedObjectIds, objectId];

      selectedObjectIds = nextIds;
      selectSceneObject(alreadySelected
        ? (nextIds[nextIds.length - 1] ?? null)
        : objectId);
    }).then((unlisten) => {
      if (alive) unlistenPicked = unlisten;
      else unlisten();
    }).catch((error) => {
      console.error('map-editor-object-picked listener', error);
    });

    listen<{ objectId: string; delta: [number, number, number] }>(
      'map-editor-gizmo-translated',
      (event) => {
        if (!alive) return;
        const { objectId, delta } = event.payload;
        const active = $sceneObjects.find((object) => object.id === objectId);
        if (!active || active.locked || !delta.every(Number.isFinite)) return;

        // Применяем итоговое смещение один раз: весь drag становится одной записью Undo.
        translateSceneObjectsWorld(getTransformTargetIds(), objectId, [
          active.position[0] + delta[0],
          active.position[1] + delta[1],
          active.position[2] + delta[2]
        ]);
      }
    ).then((unlisten) => {
      if (alive) unlistenGizmo = unlisten;
      else unlisten();
    }).catch((error) => {
      console.error('map-editor-gizmo-translated listener', error);
    });

    listen<{
      objectId: string;
      axis: [number, number, number];
      angleRadians: number;
    }>('map-editor-gizmo-rotated', (event) => {
      if (!alive) return;
      const { objectId, axis, angleRadians } = event.payload;
      const active = $sceneObjects.find((object) => object.id === objectId);
      if (
        !active ||
        active.locked ||
        !axis.every(Number.isFinite) ||
        !Number.isFinite(angleRadians)
      ) return;

      // Итоговый угол применяется один раз, поэтому весь drag — одна Undo-запись.
      rotateSceneObjectsWorld(
        getTransformTargetIds(),
        objectId,
        axis,
        angleRadians
      );
    }).then((unlisten) => {
      if (alive) unlistenGizmoRotate = unlisten;
      else unlisten();
    }).catch((error) => {
      console.error('map-editor-gizmo-rotated listener', error);
    });

    listen<{ objectId: string; factor: number }>(
      'map-editor-gizmo-scaled',
      (event) => {
        if (!alive) return;
        const { objectId, factor } = event.payload;
        const active = $sceneObjects.find((object) => object.id === objectId);
        if (!active || active.locked || !Number.isFinite(factor) || factor <= 0) return;

        // Фиксируем итоговый uniform factor одной записью истории после завершения drag.
        scaleSceneObjectsWorld(getTransformTargetIds(), objectId, factor);
      }
    ).then((unlisten) => {
      if (alive) unlistenGizmoScale = unlisten;
      else unlisten();
    }).catch((error) => {
      console.error('map-editor-gizmo-scaled listener', error);
    });

    // Горячие клавиши истории активны только вне полей ввода.
    window.addEventListener('keydown', handleHistoryKeydown);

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
      unlistenPicked?.();
      unlistenGizmo?.();
      unlistenGizmoRotate?.();
      unlistenGizmoScale?.();
      window.removeEventListener('keydown', handleHistoryKeydown);
      ro?.disconnect();
      setSceneRendererReady(false);
      mapEditorClient.stopViewport().catch(() => {});
    };
  });
</script>

<div class="map">
  <!-- Левая панель: только ассеты -->
  <aside class="side" style:width={`${sidebarWidth}px`} style:flex-basis={`${sidebarWidth}px`}>
    <div class="sidebar-panels" bind:this={sidebarPanels}>
      <div
        class="asset-panel"
        bind:this={assetPanel}
        style:flex-basis={assetPanelHeight > 0 ? `${assetPanelHeight}px` : '50%'}
      >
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
      </div>

      <!-- Разделитель управляет высотой браузера ассетов и иерархии. -->
      <div
        class="sidebar-panel-splitter"
        class:active={resizingSidebarPanels}
        role="separator"
        aria-label="Изменить высоту браузера ассетов"
        aria-orientation="horizontal"
        aria-valuemin={110}
        aria-valuemax={Math.max(110, sidebarPanelsHeight - 110)}
        aria-valuenow={assetPanelHeight || Math.round(sidebarPanelsHeight / 2)}
        tabindex="0"
        onpointerdown={startSidebarPanelsResize}
        onpointermove={moveSidebarPanelsResize}
        onpointerup={stopSidebarPanelsResize}
        onpointercancel={stopSidebarPanelsResize}
        onlostpointercapture={stopSidebarPanelsResize}
        onkeydown={handleSidebarPanelsSplitterKeydown}
      ></div>

      <div class="hierarchy-panel">
        <SceneHierarchy
          objects={$sceneObjects}
          selectedId={$selectedSceneObjectId}
          selectedIds={selectedObjectIds}
          onSelect={selectSceneObject}
          onSelectionChange={(ids) => (selectedObjectIds = ids)}
          onToggleVisibility={toggleSceneObjectVisibility}
          onToggleLock={toggleSceneObjectLock}
          onDelete={removeSceneObject}
          onSetVisibility={setSceneObjectsVisibility}
          onSetLock={setSceneObjectsLock}
          onDeleteMany={removeSceneObjects}
          onSetParent={setSceneObjectsParent}
          onDetach={detachSceneObjects}
        />
      </div>
    </div>

    <Inspector
      selectedObject={selectedObject}
      selectedCount={selectedObjectIds.length || (selectedObject ? 1 : 0)}
      canEditSelection={selectedObjectIds.length > 0
        ? $sceneObjects.some((object) => selectedObjectIds.includes(object.id) && !object.locked)
        : Boolean(selectedObject && !selectedObject.locked)}
      onUpdateAxis={updateSelectedAxis}
      onUpdateScale={updateSelectedScale}
      onResetTransform={resetSelectedTransform}
      onResetAllTransforms={resetSelectedAllTransforms}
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

  <div
    class="panel-splitter"
    class:active={resizingSidebar}
    role="separator"
    aria-label="Изменить ширину панели ассетов"
    aria-orientation="vertical"
    aria-valuemin="220"
    aria-valuemax="420"
    aria-valuenow={sidebarWidth}
    tabindex="0"
    onpointerdown={startSidebarResize}
    onpointermove={moveSidebarResize}
    onpointerup={stopSidebarResize}
    onpointercancel={stopSidebarResize}
    onlostpointercapture={stopSidebarResize}
    onkeydown={handleSidebarSplitterKeydown}
  ></div>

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
      canDelete={Boolean(selectedObject && !selectedObject.locked)}
      canUndo={$canUndoScene}
      canRedo={$canRedoScene}
      onUndo={undoScene}
      onRedo={redoScene}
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
    min-width: 220px;
    max-width: 420px;
    min-height: 0;
    overflow: hidden;
    border-right: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }

  .sidebar-panels {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-height: 220px;
    overflow: hidden;
  }

  .asset-panel,
  .hierarchy-panel {
    display: flex;
    flex: 1 1 0;
    flex-direction: column;
    min-height: 110px;
    overflow: hidden;
  }

  /* Браузер ассетов использует сохранённую высоту, иерархия занимает остаток. */
  .asset-panel {
    flex: 0 1 auto;
  }

  .hierarchy-panel {
    flex: 1 1 0;
  }

  .sidebar-panel-splitter {
    appearance: none;
    padding: 0;
    border: 0;
    position: relative;
    z-index: 2;
    flex: 0 0 5px;
    height: 5px;
    margin-top: -2px;
    cursor: row-resize;
    touch-action: none;
    background: transparent;
    transition: background 120ms ease;
  }

  .sidebar-panel-splitter::after {
    position: absolute;
    top: 2px;
    right: 0;
    left: 0;
    height: 1px;
    background: var(--border-soft);
    content: '';
  }

  .sidebar-panel-splitter:hover,
  .sidebar-panel-splitter.active,
  .sidebar-panel-splitter:focus-visible {
    outline: 0;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }

  .sidebar-panel-splitter:hover::after,
  .sidebar-panel-splitter.active::after,
  .sidebar-panel-splitter:focus-visible::after {
    background: var(--accent);
  }

  .panel-splitter {
    appearance: none;
    padding: 0;
    border: 0;
    position: relative;
    z-index: 2;
    flex: 0 0 5px;
    width: 5px;
    margin-left: -2px;
    cursor: col-resize;
    touch-action: none;
    background: transparent;
    transition: background 120ms ease;
  }

  .panel-splitter::after {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 2px;
    width: 1px;
    background: var(--border-soft);
    content: '';
  }

  .panel-splitter:hover,
  .panel-splitter.active,
  .panel-splitter:focus-visible {
    outline: 0;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }

  .panel-splitter:hover::after,
  .panel-splitter.active::after,
  .panel-splitter:focus-visible::after {
    background: var(--accent);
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
    .side { min-width: 220px; }
  }
</style>
