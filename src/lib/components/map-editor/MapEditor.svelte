<script lang="ts">
  import { onMount } from 'svelte';
  import { appSettings, type MapEditorSnapSettings } from '$lib/stores/app';
  import TexturePickerModal from '$lib/components/map-editor/asset-browser/TexturePickerModal.svelte';
  import EditorToolbar from '$lib/components/map-editor/toolbar/EditorToolbar.svelte';
  import EditorStatusBar from '$lib/components/map-editor/status-bar/EditorStatusBar.svelte';
  import AssetBrowser from '$lib/components/map-editor/asset-browser/AssetBrowser.svelte';
  import SceneHierarchy from '$lib/components/map-editor/hierarchy/SceneHierarchy.svelte';
  import Inspector from '$lib/components/map-editor/inspector/Inspector.svelte';
  import ViewportHost from '$lib/components/map-editor/viewport/ViewportHost.svelte';
  import type { SceneObject } from '$lib/features/map-editor/state/scene';
  import { mapEditorClient, bindMapEditorNativeEvents, type AssetLists } from '$lib/features/map-editor';

  import {
    sceneObjects,
    gizmoPreview,
    selectedSceneObjectId,
    selectedSceneObjectIds,
    sceneSyncError,
    addSceneObject,
    selectSceneObject,
    setSceneObjectSelection,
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
    setSceneObjectsLocally,
    createRendererSceneSpecs,
    canUndoScene,
    canRedoScene,
    undoScene,
    redoScene
  } from '$lib/features/map-editor/state/scene';

  // Размер append-пакета ограничен native command validation.
  const WORLD_APPEND_BATCH_SIZE = 256;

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
  let placeName = $state('object');
  let placeModelId = $state(0);
  let vkReady = $state(false);

  let txdName = $state('generic');

  const selectedObject = $derived(
    $sceneObjects.find((object) => object.id === $selectedSceneObjectId) ?? null
  );

  // Inspector и StatusBar читают один временный snapshot из Vulkan, не меняя history.
  const displayedSelectedObject = $derived.by(() => {
    if (!selectedObject || $gizmoPreview?.objectId !== selectedObject.id) return selectedObject;
    return {
      ...selectedObject,
      position: $gizmoPreview.position,
      rotationDeg: $gizmoPreview.rotationDeg,
      scale: $gizmoPreview.scale
    };
  });

  // При смене выделения старый preview не должен отображаться для другого объекта.
  $effect(() => {
    if ($gizmoPreview && $gizmoPreview.objectId !== $selectedSceneObjectId) {
      gizmoPreview.set(null);
    }
  });

  // Синхронизируем выделение с внешними действиями: добавлением, удалением и Undo/Redo.
  $effect(() => {
    const existingIds = new Set($sceneObjects.map((object) => object.id));
    const validIds = $selectedSceneObjectIds.filter((id) => existingIds.has(id));
    const activeId = $selectedSceneObjectId;

    if (activeId && !validIds.includes(activeId)) {
      setSceneObjectSelection([...validIds, activeId], activeId);
    } else if (!activeId && validIds.length > 0) {
      setSceneObjectSelection([], null);
    } else if (validIds.length !== $selectedSceneObjectIds.length) {
      setSceneObjectSelection(validIds, activeId);
    }
  });

  // Renderer хранит только ID, GPU-ресурсы остаются исключительно на render thread.
  $effect(() => {
    const ids = [...$selectedSceneObjectIds];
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

  // Настройки привязки передаются в Renderer при запуске и после каждого изменения.
  $effect(() => {
    const settings = { ...$appSettings.mapEditorSnap };
    if (!vkReady) return;
    mapEditorClient.setGizmoSnapSettings(settings).catch((error) => {
      console.error('map-editor gizmo snap settings sync', error);
    });
  });

  /** Сохраняет параметры Shift-привязки в настройках приложения. */
  function updateMapEditorSnapSettings(
    patch: Partial<MapEditorSnapSettings>
  ) {
    appSettings.update((settings) => ({
      ...settings,
      mapEditorSnap: {
        ...settings.mapEditorSnap,
        ...patch
      }
    }));
  }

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

  /** Переводит quaternion GTA (Y-up) в Euler для Vulkan (Z-up). */
  function gtaQuaternionToVulkanEuler(rotation: [number, number, number, number]): [number, number, number] {
    const multiply = (
      a: [number, number, number, number],
      b: [number, number, number, number]
    ): [number, number, number, number] => [
      a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
      a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
      a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
      a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2]
    ];

    const halfRoot = Math.SQRT1_2;
    const basis: [number, number, number, number] = [halfRoot, 0, 0, halfRoot];
    const inverseBasis: [number, number, number, number] = [-halfRoot, 0, 0, halfRoot];
    const q = multiply(multiply(basis, rotation), inverseBasis);
    const [x, y, z, w] = q;

    // Матрица соответствует Rz * Ry * Rx, принятой в SceneObject.local_matrix().
    const r00 = 1 - 2 * (y * y + z * z);
    const r10 = 2 * (x * y + z * w);
    const r20 = 2 * (x * z - y * w);
    const r21 = 2 * (y * z + x * w);
    const r22 = 1 - 2 * (x * x + y * y);
    const angleY = Math.asin(Math.max(-1, Math.min(1, -r20)));
    const cosineY = Math.cos(angleY);
    const angleX = Math.abs(cosineY) > 1e-6 ? Math.atan2(r21, r22) : 0;
    const angleZ = Math.abs(cosineY) > 1e-6
      ? Math.atan2(r10, r00)
      : Math.atan2(2 * (x * y - z * w), 1 - 2 * (y * y + z * z));

    return [angleX, angleY, angleZ].map((value) => value * 180 / Math.PI) as [number, number, number];
  }

  /** Загружает размещения IPL в редактор и запускает штатную incremental GPU queue. */
  async function loadWorld() {
    const root = $appSettings.gta_sa_path.trim();
    if (!root) {
      status = 'Укажи путь GTA SA в Настройках';
      return;
    }
    if (!vkReady) {
      status = 'Vulkan viewport ещё не запущен';
      return;
    }

    loading = true;
    status = 'Чтение GTA World: IMG / IDE / IPL…';
    try {
      const snapshot = await mapEditorClient.loadWorld(root);
      const definitions = new Map(snapshot.models.map((model) => [model.modelId, model]));
      const lodTargetIds = new Set(
        snapshot.instances
          .map((instance) => instance.lodTargetInstanceId)
          .filter((id): id is string => Boolean(id))
      );

      // Оставляем только внешние размещения с IDE-описанием и не загружаем
      // LOD-цели одновременно с их high-detail экземплярами.
      const candidates = snapshot.instances
        .filter((instance) =>
          instance.interior === 0 &&
          !lodTargetIds.has(instance.instanceId) &&
          definitions.has(instance.modelId)
        )
        .map((instance) => ({
          instance,
          definition: definitions.get(instance.modelId)!
        }));

      if (candidates.length === 0) {
        throw new Error(
          'IPL прочитаны, но не найдено размещений с IDE-моделями. ' +
          'instances=' + snapshot.stats.instances +
          ', models=' + snapshot.stats.modelDefinitions +
          ', unresolved=' + snapshot.stats.unresolvedModelIds
        );
      }

      // Центр (0, 0) не является надёжной стартовой точкой GTA SA.
      // Находим самый плотный квадрат 512x512 по горизонтальным координатам X/Y.
      const sectorSize = 512;
      const sectors = new Map<string, {
        count: number;
        sumX: number;
        sumY: number;
      }>();

      for (const candidate of candidates) {
        const x = candidate.instance.position[0];
        const y = candidate.instance.position[1];
        const sectorX = Math.floor(x / sectorSize);
        const sectorY = Math.floor(y / sectorSize);
        const key = sectorX + ':' + sectorY;
        const sector = sectors.get(key) ?? { count: 0, sumX: 0, sumY: 0 };
        sector.count += 1;
        sector.sumX += x;
        sector.sumY += y;
        sectors.set(key, sector);
      }

      const densestSector = [...sectors.entries()].sort((left, right) =>
        right[1].count - left[1].count ||
        left[0].localeCompare(right[0])
      )[0];

      if (!densestSector) {
        throw new Error('Не удалось определить стартовый сектор GTA World');
      }

      // Центрируем загрузку по среднему положению объектов плотнейшего сектора.
      const startupCenter: [number, number] = [
        densestSector[1].sumX / densestSector[1].count,
        densestSector[1].sumY / densestSector[1].count
      ];

      // Берём ближайшие объекты к найденной застройке, а не к мировому нулю.
      const startupCandidates = candidates
        .map((candidate) => ({
          ...candidate,
          distanceSquared:
            (candidate.instance.position[0] - startupCenter[0]) ** 2 +
            (candidate.instance.position[1] - startupCenter[1]) ** 2
        }))
        .sort((left, right) => left.distanceSquared - right.distanceSquared);

      const worldObjects: SceneObject[] = startupCandidates.map(
        ({ instance, definition }, index) => ({
          id: 'gta-world-' + index + '-' + instance.instanceId,
          name: definition.modelName,
          modelId: definition.modelId,
          txdName: definition.txdName,
          gtaRoot: root,
          // GTA X/Y/Z -> Vulkan X/-Z/Y. Мировой режим сохраняет абсолютный origin.
          position: [
            instance.position[0],
            -instance.position[2],
            instance.position[1]
          ] as [number, number, number],
          rotationDeg: gtaQuaternionToVulkanEuler(instance.rotation),
          scale: 1,
          parentId: null,
          visible: true,
          locked: false,
          worldGeometry: true
        })
      );

      // Рассчитываем границы выбранной области для корректной дистанции камеры.
      const cameraObjects = worldObjects.slice(0, Math.min(worldObjects.length, WORLD_APPEND_BATCH_SIZE));
      const bounds = cameraObjects.reduce(
        (result, object) => ({
          min: result.min.map((value, axis) =>
            Math.min(value, object.position[axis])
          ) as [number, number, number],
          max: result.max.map((value, axis) =>
            Math.max(value, object.position[axis])
          ) as [number, number, number]
        }),
        {
          min: [...cameraObjects[0].position] as [number, number, number],
          max: [...cameraObjects[0].position] as [number, number, number]
        }
      );

      const target = bounds.min.map(
        (value, axis) => (value + bounds.max[axis]) * 0.5
      ) as [number, number, number];
      const span = Math.max(
        bounds.max[0] - bounds.min[0],
        bounds.max[1] - bounds.min[1],
        bounds.max[2] - bounds.min[2]
      );
      const cameraDistance = Math.max(80, Math.min(3000, span * 0.9));

      // Ожидаем подтверждения постановки FocusCamera в очередь Renderer.
      await mapEditorClient.focusCamera(target, cameraDistance);

      // Outliner получает полный список сразу, GPU — отдельные потоковые пакеты.
      // Это исключает ReplaceScene всего мира и позволяет показывать готовые модели по мере загрузки.
      setSceneObjectsLocally(worldObjects);
      setSceneObjectSelection([], null);

      let queuedObjects = 0;
      for (let offset = 0; offset < worldObjects.length; offset += WORLD_APPEND_BATCH_SIZE) {
        const batch = worldObjects.slice(offset, offset + WORLD_APPEND_BATCH_SIZE);
        await mapEditorClient.appendEditorScene(createRendererSceneSpecs(batch), offset === 0);
        queuedObjects += batch.length;
        status = 'Пакеты приняты Vulkan: ' + queuedObjects + '/' + worldObjects.length +
          ' · пакет ' + Math.floor(offset / WORLD_APPEND_BATCH_SIZE + 1);
      }

      console.info('[gta-world] startup area selected', {
        center: startupCenter,
        sectorObjects: densestSector[1].count,
        candidates: candidates.length,
        queuedObjects,
        totalCandidates: candidates.length,
        bounds,
        cameraDistance
      });

      status = 'Пакеты приняты. Загрузка геометрии в GPU…';

      // Ожидаем публикации объектов в Editor Scene, а не только принятия IPC-команд.
      // Queue.pending учитывает пакеты, которые render thread ещё не начал обрабатывать.
      let lastPublished = -1;
      let lastSkipped = -1;
      while (true) {
        const runtime = await mapEditorClient.getRendererRuntimeSnapshot();
        if (!runtime) {
          status = 'Пакеты переданы, но Vulkan Renderer недоступен для проверки';
          break;
        }
        const stream = runtime.sceneStreaming;
        const processed = stream.published + stream.skipped;
        if (stream.published !== lastPublished || stream.skipped !== lastSkipped) {
          lastPublished = stream.published;
          lastSkipped = stream.skipped;
          status = 'Загрузка карты в GPU: ' + stream.published + '/' + worldObjects.length +
            ' · CPU ' + stream.cpuPrepared +
            ' · GPU ' + stream.gpuUploaded +
            ' · пропущено ' + stream.skipped;
        }
        if (processed >= worldObjects.length) break;
        if (runtime.status === 'failed') {
          status = 'Vulkan Renderer завершился с ошибкой: ' + (runtime.lastError ?? 'неизвестная ошибка');
          break;
        }
        if (!stream.active && runtime.commandQueue.pending === 0 && processed < worldObjects.length) {
          status = 'Загрузка остановилась: опубликовано ' + stream.published +
            ', пропущено ' + stream.skipped + ' из ' + worldObjects.length +
            '. Проверьте логи [vulkan].';
          break;
        }
        await new Promise((resolve) => setTimeout(resolve, 250));
      }

      console.info('[gta-world] renderer streaming completed', {
        total: worldObjects.length,
        lastPublished,
        lastSkipped
      });

      if (lastPublished >= 0) {
        status += ' · IMG ' + snapshot.stats.imgArchives +
          ' · IDE ' + snapshot.stats.modelDefinitions +
          ' · IPL ' + snapshot.stats.iplFiles +
          ' · LOD ' + snapshot.stats.resolvedLodLinks;
      }
    } catch (error) {
      status = 'Ошибка загрузки карты: ' + error;
      console.error('[map-editor] GTA World load failed', error);
    } finally {
      loading = false;
    }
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
    // Asset Browser передаёт IDE label «model (ID)»: извлекаем ID автоматически.
    const parsedModelId = n.match(/\((\d+)\)\s*$/)?.[1];
    const mid = modelId ?? (parsedModelId ? Number(parsedModelId) : placeModelId);

    // Расставляем новые модели по спирали.
    const index = $sceneObjects.length;
    const x = Math.cos(index * 0.7) * (2 + index * 0.4);
    const y = Math.sin(index * 0.7) * (2 + index * 0.4);

    // IDE связывает числовой model ID с TXD, где лежат diffuse-текстуры модели.
    const cleanModelName = n.replace(/\s*\(\d+\)\s*$/, '').replace(/\.dff$/i, '').trim().toLocaleLowerCase();
    const ideObject = assets?.ide_objects?.find((item) =>
      (mid > 0 && item.id === mid) || item.model.toLocaleLowerCase() === cleanModelName
    );
    const objectId = addSceneObject({
      name: n,
      modelId: mid,
      txdName: ideObject?.txd ?? null,
      gtaRoot: root,
      position: [x, y, 0],
      rotationDeg: [0, 0, 0],
      scale: 1
    });

    // Новый объект становится единственным выделенным, не наследуя старую группу.
    setSceneObjectSelection([objectId], objectId);
    status = `Добавлен объект: ${n}`;
  }

  /** Возвращает ID группы или активного объекта для изменения трансформации. */
  function getTransformTargetIds(): string[] {
    return $selectedSceneObjectIds.length > 1
      ? $selectedSceneObjectIds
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
    let unlistenNativeEvents: (() => void) | null = null;

    // Единый адаптер принимает native picking и завершение gizmo drag из Vulkan.
    bindMapEditorNativeEvents().then((unlisten) => {
      if (alive) unlistenNativeEvents = unlisten;
      else void unlisten();
    }).catch((error) => {
      console.error('map-editor native events', error);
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
      unlistenNativeEvents?.();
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
          selectedIds={$selectedSceneObjectIds}
          onSelect={selectSceneObject}
          onSelectionChange={(ids) => setSceneObjectSelection(ids, ids[ids.length - 1] ?? null)}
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
      selectedObject={displayedSelectedObject}
      selectedCount={$selectedSceneObjectIds.length || (selectedObject ? 1 : 0)}
      canEditSelection={$selectedSceneObjectIds.length > 0
        ? $sceneObjects.some((object) => $selectedSceneObjectIds.includes(object.id) && !object.locked)
        : Boolean(selectedObject && !selectedObject.locked)}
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
      onLoadWorld={loadWorld}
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
      snapSettings={$appSettings.mapEditorSnap}
      onSnapSettingsChange={updateMapEditorSnapSettings}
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
      selectedObject={displayedSelectedObject}
      canEditSelection={$selectedSceneObjectIds.length > 0
        ? $sceneObjects.some((object) => $selectedSceneObjectIds.includes(object.id) && !object.locked)
        : Boolean(selectedObject && !selectedObject.locked)}
      onUpdateAxis={updateSelectedAxis}
      onUpdateScale={updateSelectedScale}
      onResetTransform={resetSelectedTransform}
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
