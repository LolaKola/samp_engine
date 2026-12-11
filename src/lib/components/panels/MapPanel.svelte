<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { appSettings } from '$lib/stores/app';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Move from '@lucide/svelte/icons/move';
  import Box from '@lucide/svelte/icons/box';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Focus from '@lucide/svelte/icons/focus';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import ImageUp from '@lucide/svelte/icons/image-up';
  import TexturePickerModal from '$lib/components/TexturePickerModal.svelte';

  import {
    sceneObjects,
    selectedSceneObjectId,
    sceneSyncError,
    addSceneObject,
    selectSceneObject,
    updateSceneObject,
    removeSceneObject,
    setSceneRendererReady
  } from '$lib/stores/scene';

  let showTexturePicker = $state(false);
  let pickerTxdName = $state('');

  type AssetLists = {
    objects: string[];
    vehicles: string[];
    peds: string[];
  };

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
  let dragOver = $state(false);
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
    invoke('vk_set_visible', { visible: false }).catch(() => {});
    showTexturePicker = true;
  }

  function handleApplyTexture(rasterName: string) {
    // Возвращаем нативный вьюпорт на место
    invoke('vk_set_visible', { visible: true }).catch(() => {});

    showTexturePicker = false;
    const root = $appSettings.gta_sa_path;
    if (!root) return;
    invoke('vk_apply_texture', { 
      gtaRoot: root, 
      txd: pickerTxdName,
      rasterName 
    }).then(() => {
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
      assets = await invoke<AssetLists>('gta_asset_lists', { gtaRoot: root, imgPath: null });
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

  const list = $derived.by(() => {
    if (!assets) return [] as string[];
    const src =
      assetTab === 'vehicles' ? assets.vehicles : assetTab === 'peds' ? assets.peds : assets.objects;
    const q = filter.toLowerCase();
    return (q ? src.filter((n) => n.toLowerCase().includes(q)) : src).slice(0, 1000);
  });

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
        status = await invoke<string>('init_vulkan', rect);
        vkReady = true;

        setSceneRendererReady(true);

        // Автозагрузка тестовой текстуры
        if ($appSettings.gta_sa_path) {
          invoke('vk_load_texture', { gtaRoot: $appSettings.gta_sa_path, txd: 'generic' }).catch(() => {});
        }
      } catch (e) {
        status = `Vulkan error: ${e}`;
        vkReady = false;
        setSceneRendererReady(false);
        console.error('init_vulkan', e);
      }
      ro = new ResizeObserver(() => {
        panelRect()
          .then((rect) => invoke('resize_vulkan', rect))
          .catch(() => {});
      });
      ro.observe(host);
      if ($appSettings.gta_sa_path) loadAssets();
    })();

    return () => {
      alive = false;
      ro?.disconnect();
      invoke('stop_vulkan').catch(() => {});
    };
  });

  onDestroy(() => {
    invoke('stop_vulkan').catch(() => {});
    setSceneRendererReady(false)
  });
</script>

<div class="map">
  <!-- Левая панель: только ассеты -->
  <aside class="side">
    <div class="list-head">
      <span class="side-title">Ассеты GTA SA</span>
      <button class="mini" onclick={loadAssets}>Reload</button>
    </div>
    {#if assetErr}<div class="err">{assetErr}</div>{/if}

    <div class="tabs">
      <button class:active={assetTab === 'objects'} onclick={() => (assetTab = 'objects')}>Obj</button>
      <button class:active={assetTab === 'vehicles'} onclick={() => (assetTab = 'vehicles')}>Veh</button>
      <button class:active={assetTab === 'peds'} onclick={() => (assetTab = 'peds')}>NPC</button>
    </div>
    <input placeholder="Поиск…" bind:value={filter} />

    <div class="list">
      {#each list as name}
        <div
          class="row"
          draggable="true"
          role="listitem"
          ondragstart={(e) => {
            e.dataTransfer?.setData('text/plain', name);
            const p = parseAssetLabel(name);
            placeName = p.name;
            placeModelId = p.id;
          }}
          ondblclick={() => {
            const p = parseAssetLabel(name);
            place(p.name, p.id);
          }}
        >
          {name}
        </div>
      {/each}
    </div>

    <div class="placed">
      <div class="placed-head">На сцене ({$sceneObjects.length})</div>
      <div class="placed-list">
        {#each $sceneObjects as o (o.id)}
          <button
            class="prow"
            class:on={$selectedSceneObjectId === o.id}
            onclick={() => selectSceneObject(o.id)}
          >
            <span>{o.name}</span>
            <small>#{o.modelId}</small>
          </button>
        {/each}

        {#if $sceneObjects.length === 0}
          <div class="empty">Двойной клик по ассету →</div>
        {/if}
      </div>

      {#if selectedObject}
        <div class="object-transform">
          <div class="placed-head">Трансформация</div>

          <div class="transform-grid">
            <label>
              X
              <input
                type="number"
                step="0.1"
                value={selectedObject.position[0]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'position',
                    0,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>

            <label>
              Y
              <input
                type="number"
                step="0.1"
                value={selectedObject.position[1]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'position',
                    1,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>

            <label>
              Z
              <input
                type="number"
                step="0.1"
                value={selectedObject.position[2]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'position',
                    2,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>
          </div>

          <div class="transform-grid">
            <label>
              RX°
              <input
                type="number"
                step="1"
                value={selectedObject.rotationDeg[0]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'rotationDeg',
                    0,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>

            <label>
              RY°
              <input
                type="number"
                step="1"
                value={selectedObject.rotationDeg[1]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'rotationDeg',
                    1,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>

            <label>
              RZ°
              <input
                type="number"
                step="1"
                value={selectedObject.rotationDeg[2]}
                onchange={(event) =>
                  updateSelectedAxis(
                    'rotationDeg',
                    2,
                    Number((event.currentTarget as HTMLInputElement).value)
                  )}
              />
            </label>
          </div>

          <label class="scale-field">
            Масштаб
            <input
              type="number"
              min="0.001"
              max="1000"
              step="0.1"
              value={selectedObject.scale}
              onchange={(event) =>
                updateSelectedScale(
                  Number((event.currentTarget as HTMLInputElement).value)
                )}
            />
          </label>
        </div>
      {/if}
    </div>

    {#if showTexturePicker}
      <TexturePickerModal
        gtaRoot={$appSettings.gta_sa_path}
        txdName={pickerTxdName}
        onApply={handleApplyTexture}
        onClose={() => {
          showTexturePicker = false;
          // Закрыли без выбора — тоже возвращаем вьюпорт
          invoke('vk_set_visible', { visible: true }).catch(() => {});
        }}
      />
    {/if}
  </aside>

  <!-- Правая колонка: тулбар + вьюпорт + статус-бар -->
  <div class="viewport-col">
    <!-- Blender-style тулбар НАД вьюпортом (HWND не перекрывает) -->
    <div class="vk-toolbar">
      <div class="tool-group">
        <button class="tbtn" class:active={tool === 'select'} onclick={() => (tool = 'select')} title="Выбор объекта">
          <Move size={15} />
        </button>
        <button class="tbtn" class:active={tool === 'place'} onclick={() => (tool = 'place')} title="Разместить объект">
          <Box size={15} />
        </button>
      </div>
      <div class="sep"></div>
      <div class="tool-group">
        <!-- Переподключение Vulkan viewport -->
        <button
          class="tbtn"
          onclick={() => panelRect().then((r) => invoke('resize_vulkan', r))}
          title="Переподключить вьюпорт"
        >
          <RotateCcw size={15} />
        </button>

        <!-- Reset Camera -->
        <button
          class="tbtn"
          onclick={() =>
            invoke('vk_reset_camera')
              .then(() => (status = 'Камера сброшена'))
              .catch((error) => (status = `Ошибка камеры: ${error}`))
          }
          title="Сбросить камеру"
        >
          <Focus size={15} />
        </button>

        <!-- Удаление выбранного объекта: оставь свой текущий обработчик -->
        <button
          class="tbtn danger"
          onclick={() => {
            if ($selectedSceneObjectId) {
              removeSceneObject($selectedSceneObjectId);
            }
          }}
          disabled={!$selectedSceneObjectId}
          title="Удалить выбранный"
        >
          <Trash2 size={15} />
        </button>
      </div>

      <div class="sep"></div>
      <input class="txd-input" bind:value={txdName} placeholder="имя TXD…" spellcheck="false" />
      <button class="tbtn" onclick={loadTxd} title="Загрузить текстуру из TXD">
        <ImageUp size={15} />
      </button>

      <div class="spacer"></div>

      <span class="stat">Объектов: <b>{$sceneObjects.length}</b></span>
      <span class="vk-chip" class:ok={vkReady}>
        <i class="pulse"></i>{vkReady ? 'Vulkan ON' : 'Vulkan OFF'}
      </span>
    </div>

    <!-- Host: сюда нативный HWND рисует сцену -->
    <div
      class="viewport"
      class:drag={dragOver}
      role="region"
      aria-label="Область 3D-просмотра. Перетащите сюда объект."
      bind:this={host}
      ondragover={(e) => {
        e.preventDefault();
        dragOver = true;
      }}
      ondragleave={() => (dragOver = false)}
      ondrop={(e) => {
        e.preventDefault();
        dragOver = false;
        const raw = e.dataTransfer?.getData('text/plain') || '';
        if (!raw) return;
        const p = parseAssetLabel(raw);
        place(p.name, p.id);
      }}
    >
      {#if !vkReady}
        <div class="ph">Ожидание Vulkan…</div>
      {/if}
    </div>

    <!-- Статус-бар ПОД вьюпортом: подсказки управления -->
    <div class="vk-statusbar">
      <span class="hints"><b>СКМ</b> вращение · <b>Shift+СКМ</b> панорама · <b>Колесо</b> зум</span>
      <span class="status-text" title={$sceneSyncError || status}>
        {$sceneSyncError ? `Ошибка сцены: ${$sceneSyncError}` : loading ? '…' : status}
      </span>
    </div>
    
  </div>

</div>

<style>
  .map { flex: 1; display: flex; min-height: 0; }

  /* === Левая панель ассетов === */
  .side {
    width: 300px;
    border-right: 1px solid var(--border-soft);
    background: var(--bg-panel);
    display: flex; flex-direction: column; min-height: 0;
  }
  .list-head {
    display: flex; justify-content: space-between; align-items: center;
    padding: 10px 12px 8px; gap: 6px;
  }
  .side-title { font-size: 11px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.6px; color: var(--text-muted); }
  .mini {
    font-size: 11px; padding: 3px 10px;
    border: 1px solid var(--border); border-radius: 999px; color: var(--text-dim);
  }
  .mini:hover { border-color: var(--accent); color: var(--accent); }

  .tabs { display: flex; gap: 4px; padding: 0 10px 8px; }
  .tabs button {
    flex: 1; padding: 5px; font-size: 11px; font-weight: 600;
    border-radius: var(--radius-sm); color: var(--text-dim);
  }
  .tabs button:hover { background: var(--bg-hover); }
  .tabs button.active { background: var(--accent-soft); color: var(--accent); }

  input {
    margin: 0 10px 8px; padding: 7px 10px;
    border-radius: var(--radius-sm); border: 1px solid var(--border);
    background: var(--bg-input); color: var(--text);
  }

  .list { flex: 1; overflow: auto; min-height: 40px; max-height: 42%; }
  .row {
    display: block; width: 100%; text-align: left; padding: 6px 14px;
    font-size: 12px; color: var(--text-dim); cursor: grab; user-select: none;
  }
  .row:hover { background: var(--bg-elevated); color: var(--text); }

  .placed { border-top: 1px solid var(--border-soft); flex: 1; display: flex; flex-direction: column; min-height: 60px; }
  .placed-head { padding: 8px 12px 6px; font-size: 11px; color: var(--text-muted); font-weight: 700; text-transform: uppercase; letter-spacing: 0.5px; }
  .placed-list { overflow: auto; flex: 1; }
  .prow {
    display: flex; justify-content: space-between; width: 100%;
    padding: 6px 14px; font-size: 12px; color: var(--text-dim); text-align: left;
    border-left: 2px solid transparent;
  }
  .prow.on, .prow:hover { background: var(--accent-soft); color: var(--text); }
  .prow.on { border-left-color: var(--accent); }
  .prow small { color: var(--text-muted); }
  .empty { padding: 10px 14px; font-size: 11.5px; color: var(--text-muted); }
  .err { padding: 4px 12px 8px; font-size: 11px; color: #ffb4b0; }

  /* === Колонка вьюпорта === */
  .viewport-col { flex: 1; display: flex; flex-direction: column; min-width: 0; }

  /* Тулбар над сценой */
  .vk-toolbar {
    height: 42px; flex-shrink: 0;
    display: flex; align-items: center; gap: 8px; padding: 0 12px;
    background: var(--bg-panel); border-bottom: 1px solid var(--border-soft);
  }
  .tool-group { display: flex; gap: 3px; }
  .tbtn {
    width: 30px; height: 30px; display: grid; place-items: center;
    border-radius: 8px; color: var(--text-dim);
  }
  .tbtn:hover { background: var(--bg-hover); color: var(--text); }
  .tbtn.active {
    background: var(--accent-soft); color: var(--accent);
    box-shadow: inset 0 0 0 1px rgba(255, 122, 47, 0.3);
  }
  .tbtn.danger:hover { background: rgba(229, 72, 77, 0.12); color: var(--danger); }
  .sep { width: 1px; height: 18px; background: var(--border); }
  .spacer { flex: 1; }

  .stat { font-size: 11.5px; color: var(--text-muted); }
  .txd-input {
    width: 110px; padding: 5px 9px;
    font-size: 11.5px; border-radius: 7px;
  }
  .stat b { color: var(--text-dim); }

  /* Статус-чип Vulkan с пульсацией */
  .vk-chip {
    display: inline-flex; align-items: center; gap: 7px;
    padding: 4px 11px; border-radius: 999px;
    font-size: 11px; font-weight: 600;
    background: rgba(229, 72, 77, 0.1); color: #ffb4b0;
    border: 1px solid rgba(229, 72, 77, 0.25);
  }
  .vk-chip .pulse { width: 7px; height: 7px; border-radius: 50%; background: var(--danger); }
  .vk-chip.ok {
    background: rgba(61, 214, 140, 0.08); color: #8dffb0;
    border: 1px solid rgba(61, 214, 140, 0.25);
  }
  .vk-chip.ok .pulse {
    background: var(--success);
    box-shadow: 0 0 8px rgba(61, 214, 140, 0.7);
    animation: pulse 2s ease infinite;
  }
  @keyframes pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.4; } }

  /* Вьюпорт */
  .viewport { flex: 1; min-width: 0; position: relative; background: transparent; }
  .viewport.drag { outline: 2px dashed var(--accent); outline-offset: -8px; }
  .ph {
    position: absolute; inset: 0; display: grid; place-items: center;
    color: var(--text-muted); font-size: 14px; pointer-events: none;
  }

  /* Статус-бар под сценой */
  .vk-statusbar {
    height: 26px; flex-shrink: 0;
    display: flex; align-items: center; justify-content: space-between;
    padding: 0 12px; font-size: 11px; color: var(--text-muted);
    background: var(--bg-panel); border-top: 1px solid var(--border-soft);
  }
  .hints b { color: var(--text-dim); font-weight: 600; }
  .status-text { max-width: 45%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .object-transform {
    flex-shrink: 0;
    padding: 8px 10px 10px;
    border-top: 1px solid var(--border-soft);
  }

  .transform-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
    margin-bottom: 7px;
  }

  .transform-grid label,
  .scale-field {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 4px;
    color: var(--text-muted);
    font-size: 10px;
  }

  .transform-grid input,
  .scale-field input {
    width: 100%;
    min-width: 0;
    margin: 0;
    padding: 5px;
    font-size: 11px;
  }
</style>