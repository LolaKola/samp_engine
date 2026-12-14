<script lang="ts">
  import type { AssetEntry } from './types';
  import { onMount } from 'svelte';
  import { rendererClient } from '$lib/features/vulkan';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';

  let {
    asset,
    root,
    onAssetDrop
  }: {
    asset: AssetEntry | null;
    root: string;
    onAssetDrop?: (assetId: string) => void;
  } = $props();

  let dropActive = $state(false);

  function onPreviewDragOver(event: DragEvent) {
    if (event.dataTransfer?.types.includes('application/x-samp-asset-id')) {
      event.preventDefault();
      event.dataTransfer.dropEffect = 'copy';
      dropActive = true;
    }
  }

  function onPreviewDrop(event: DragEvent) {
    const id = event.dataTransfer?.getData('application/x-samp-asset-id');

    if (!id) return;

    event.preventDefault();
    dropActive = false;

    onAssetDrop?.(id);
  }

  function resetPreviewCamera() {
    rendererClient.resetCamera().catch((reason: unknown) => {
      vkError = String(reason);
    });
  }

  let host: HTMLDivElement;

  let vkReady = $state(false);
  let vkError = $state('');

  let previewHeight = $state(370);

  let previewResizeStartY = 0;
  let previewResizeStartHeight = 370;
  let resizingPreview = false;

  function getPreviewMaxHeight() {
    const inspector = host?.closest('.asset-inspector');

    if (inspector instanceof HTMLElement) {
      return Math.max(220, inspector.clientHeight - 120);
    }

    return 640;
  }

  function startPreviewResize(event: PointerEvent) {
    if (event.button !== 0) return;

    event.preventDefault();

    const panel = host?.closest('.preview-panel');

    previewResizeStartHeight =
      panel instanceof HTMLElement
        ? panel.getBoundingClientRect().height
        : previewHeight;

    previewResizeStartY = event.clientY;
    resizingPreview = true;

    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function movePreviewResize(event: PointerEvent) {
    if (!resizingPreview) return;

    const nextHeight =
      previewResizeStartHeight + event.clientY - previewResizeStartY;

    previewHeight = Math.max(
      220,
      Math.min(getPreviewMaxHeight(), nextHeight)
    );
  }

  function endPreviewResize() {
    resizingPreview = false;
  }

  function onPreviewResizeKeydown(event: KeyboardEvent) {
    const step = event.shiftKey ? 40 : 16;

    if (event.key === 'ArrowUp') {
      previewHeight = Math.min(
        getPreviewMaxHeight(),
        previewHeight + step
      );
    } else if (event.key === 'ArrowDown') {
      previewHeight = Math.max(220, previewHeight - step);
    } else {
      return;
    }

    event.preventDefault();
  }

  onMount(() => {
    let observer: ResizeObserver | null = null;

    let alive = true;
    let initializing = false;
    let initialized = false;

    let lastBoundsKey = '';
    let syncFrame = 0;

    let syncQueue: Promise<void> = Promise.resolve();

    function getBounds() {
      const rect = host.getBoundingClientRect();

      // DOM возвращает CSS px, а Win32 SetWindowPos ожидает физические px.
      const scale = window.devicePixelRatio || 1;

      return {
        x: Math.round(rect.left * scale),
        y: Math.round(rect.top * scale),
        w: Math.round(rect.width * scale),
        h: Math.round(rect.height * scale)
      };
    }

    function getBoundsKey(bounds: {
      x: number;
      y: number;
      w: number;
      h: number;
    }) {
      return `${bounds.x}:${bounds.y}:${bounds.w}:${bounds.h}`;
    }

    async function syncViewport() {
      if (!alive || !host) return;

      const bounds = getBounds();
      const boundsKey = getBoundsKey(bounds);

      if (!initialized) {
        if (initializing || bounds.w < 2 || bounds.h < 2) return;

        initializing = true;

        try {
          await rendererClient.initAssetPreviewViewport(bounds);

          if (!alive) {
            await rendererClient.stopAssetPreviewViewport();
            return;
          }

          initialized = true;
          lastBoundsKey = boundsKey;

          vkReady = true;
          vkError = '';
        } catch (reason) {
          if (alive) {
            vkError = String(reason);
          }
        } finally {
          initializing = false;
        }

        return;
      }

      // Не отправляем одинаковые координаты повторно.
      if (boundsKey === lastBoundsKey) return;

      try {
        await rendererClient.resizeAssetPreviewViewport(bounds);

        lastBoundsKey = boundsKey;
      } catch (reason) {
        if (alive) {
          vkError = String(reason);
        }
      }
    }

    function queueSyncViewport() {
      syncQueue = syncQueue
        .catch(() => undefined)
        .then(() => syncViewport());

      return syncQueue;
    }

    function scheduleSync() {
      if (!alive || syncFrame !== 0) return;

      syncFrame = requestAnimationFrame(() => {
        syncFrame = 0;
        void queueSyncViewport();
      });
    }

    async function start() {
      await new Promise<void>((resolve) => {
        requestAnimationFrame(() => resolve());
      });

      await new Promise<void>((resolve) => {
        setTimeout(resolve, 100);
      });

      if (!alive) return;

      observer = new ResizeObserver(scheduleSync);

      observer.observe(host);

      // Отслеживаем изменения layout, которые могут переместить viewport.
      const layoutRoot = host.closest('.browser-content');

      if (layoutRoot instanceof HTMLElement) {
        observer.observe(layoutRoot);
      }

      window.addEventListener('resize', scheduleSync);
      window.addEventListener('transitionend', scheduleSync, true);
      document.addEventListener('scroll', scheduleSync, true);

      await queueSyncViewport();
    }

    void start();

    return () => {
      alive = false;

      observer?.disconnect();

      if (syncFrame !== 0) {
        cancelAnimationFrame(syncFrame);
      }

      window.removeEventListener('resize', scheduleSync);
      window.removeEventListener('transitionend', scheduleSync, true);
      document.removeEventListener('scroll', scheduleSync, true);

      if (initialized) {
        void rendererClient.stopAssetPreviewViewport().catch(() => {});
      }
    };
  });

  // Последовательно отправляем запросы, чтобы быстрое переключение
  // ресурсов не привело к загрузке устаревшей модели последней.
  let previewRequestId = 0;
  let previewUpdate: Promise<void> = Promise.resolve();

  $effect(() => {
    const selected = asset;
    const gtaRoot = root.trim();

    if (!vkReady) return;

    const requestId = ++previewRequestId;
    vkError = '';

    previewUpdate = previewUpdate
      .catch(() => undefined)
      .then(async () => {
        if (selected?.kind === 'model') {
          if (!gtaRoot) {
            await rendererClient.clearAssetPreview();
            throw new Error('Не указан путь к источнику GTA SA.');
          }

          await rendererClient.previewAsset({
            gtaRoot,
            model: selected.name,
            txdName: selected.txd_name?.trim() || null
          });
        } else {
          await rendererClient.clearAssetPreview();
        }
      })
      .catch((reason: unknown) => {
        if (requestId === previewRequestId) {
          vkError = String(reason);
        }
      });
  });
</script>

<section 
  class="preview-panel"
  style={`height: ${previewHeight}px;`}
  aria-label="Предпросмотр ресурса"
  class:drop-active={dropActive}
  ondragover={onPreviewDragOver}
  ondragleave={() => (dropActive = false)}
  ondrop={onPreviewDrop}
>
  <header class="preview-header">
    <span class="preview-title">Предпросмотр</span>

    {#if vkReady && asset?.kind === 'model'}
      <button
        class="camera-reset"
        onclick={resetPreviewCamera}
        title="Подогнать камеру под модель"
      >
        <RotateCcw size={13} />
      </button>
    {/if}

    {#if asset}
      <span class="preview-format">
        {asset.format.toUpperCase()}
      </span>
    {:else}
      <span class="preview-format">—</span>
    {/if}
  </header>

  <div
    class="preview-viewport"
    aria-live="polite"
    bind:this={host}
  >
    {#if vkError}
      <div class="preview-content" role="alert">
        <strong>Ошибка Vulkan Preview</strong>

        <p class="preview-description">
          {vkError}
        </p>
      </div>

    {:else if !vkReady}
      <div class="preview-content">
        <strong>Подготовка Vulkan Preview</strong>

        <p class="preview-description">
          Создаём изолированную сцену предпросмотра.
        </p>
      </div>

    {:else if !asset}
      <div class="preview-content">
        <span class="preview-symbol">—</span>

        <strong>Нет выбранного ресурса</strong>

        <p class="preview-description">
          Выбери ресурс в библиотеке для предпросмотра.
        </p>
      </div>

    {:else if asset.kind === 'model'}
      <!-- DFF отображается в нативном Vulkan Preview. -->

    {:else if asset.kind === 'texture_dictionary'}
      <div class="preview-content">
        <span class="preview-symbol texture">TXD</span>

        <strong>Texture Dictionary</strong>

        <p class="preview-description">
          Отображение растров TXD будет подключено
          на этапе 3D Preview DFF/TXD.
        </p>
      </div>

    {:else if asset.kind === 'image'}
      <div class="preview-content">
        <span class="preview-symbol image">IMG</span>

        <strong>Изображение</strong>

        <p class="preview-description">
          Визуальный просмотр изображений пока не подключён.
        </p>
      </div>

    {:else}
      <div class="preview-content">
        <span class="preview-symbol">
          {asset.format.toUpperCase()}
        </span>

        <strong>Предпросмотр недоступен</strong>

        <p class="preview-description">
          Для этого формата пока не предусмотрено
          визуальное отображение.
        </p>
      </div>
    {/if}
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions (фокусируемый separator реализует управляемый с клавиатуры resize-разделитель) -->
  <div
    class="preview-resize-handle"
    role="separator"
    tabindex="0"
    aria-orientation="horizontal"
    aria-label="Изменить высоту предпросмотра"
    aria-valuemin={220}
    aria-valuemax={getPreviewMaxHeight()}
    aria-valuenow={Math.round(Math.min(previewHeight, getPreviewMaxHeight()))}
    title="Перетащи, чтобы изменить высоту предпросмотра"
    onpointerdown={startPreviewResize}
    onpointermove={movePreviewResize}
    onpointerup={endPreviewResize}
    onpointercancel={endPreviewResize}
    onkeydown={onPreviewResizeKeydown}
  >
    <span></span>
  </div>

</section>

<style>
  .preview-panel {
    display: flex;
    flex: 0 0 auto;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    height: 370px;
    min-width: 0;
    min-height: 220px;
    max-height: calc(100% - 120px);
    padding: 13px;
    overflow: hidden;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }

  .preview-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .preview-title {
    color: var(--text-dim);
    font-size: 11px;
    font-weight: 700;
  }

  .preview-format {
    max-width: 100px;
    overflow: hidden;
    padding: 3px 6px;
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--accent);
    font-size: 9px;
    font-weight: 800;
    letter-spacing: 0.5px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .preview-viewport {
    position: relative;
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    min-height: 120px;
    padding: 12px;
    overflow: hidden;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    background: var(--bg);
  }

  .preview-viewport::before {
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(to right, var(--border-soft) 1px, transparent 1px),
      linear-gradient(to bottom, var(--border-soft) 1px, transparent 1px);
    background-size: 24px 24px;
    content: '';
    opacity: 0.4;
    pointer-events: none;
  }

  .preview-content {
    position: relative;
    z-index: 1;
    display: flex;
    max-width: 100%;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    text-align: center;
  }

  .preview-symbol {
    display: grid;
    width: 48px;
    height: 48px;
    place-items: center;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font-size: 15px;
    font-weight: 800;
  }

  .preview-symbol.texture {
    border-color: var(--accent-dim);
    background: var(--accent-soft);
    color: var(--accent);
  }

  .preview-symbol.image {
    color: var(--text);
  }

  .preview-content strong {
    color: var(--text);
    font-size: 11px;
    font-weight: 650;
  }

  .preview-description {
    max-width: 190px;
    color: var(--text-muted);
    font-size: 10px;
    line-height: 1.45;
  }

  .preview-panel.drop-active {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .camera-reset {
    display: grid;
    width: 25px;
    height: 25px;
    flex-shrink: 0;
    place-items: center;
    border: 1px solid var(--border-soft);
    border-radius: 6px;
    color: var(--text-dim);
  }

  .camera-reset:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .preview-resize-handle {
    display: flex;
    flex: 0 0 8px;
    align-items: center;
    justify-content: center;
    cursor: ns-resize;
    touch-action: none;
    user-select: none;
    appearance: none;
    border: 0;
    padding: 0;
    font: inherit;
    color: inherit;
  }

  .preview-resize-handle span {
    width: 38px;
    height: 3px;
    border-radius: 3px;
    background: var(--border);
    transition: background 0.15s ease;
  }

  .preview-resize-handle:hover span,
  .preview-resize-handle:focus-visible span {
    background: var(--accent);
  }
</style>