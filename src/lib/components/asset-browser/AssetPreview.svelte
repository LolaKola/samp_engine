<script lang="ts">
  import type { AssetEntry } from './types';
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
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
    invoke('vk_reset_camera').catch((reason: unknown) => {
      vkError = String(reason);
    });
  }

  let host: HTMLDivElement;

  let vkReady = $state(false);
  let vkError = $state('');

  onMount(() => {
    let observer: ResizeObserver | null = null;

    let alive = true;
    let initializing = false;
    let initialized = false;

    function getBounds() {
      const rect = host.getBoundingClientRect();

      return {
        x: Math.round(rect.left),
        y: Math.round(rect.top),
        w: Math.round(rect.width),
        h: Math.round(rect.height)
      };
    }

    async function syncViewport() {
      if (!alive || !host) return;

      const bounds = getBounds();

      if (!initialized) {
        // Не создаём HWND для скрытого или ещё не рассчитанного viewport.
        if (initializing || bounds.w < 2 || bounds.h < 2) return;

        initializing = true;

        try {
          await invoke<string>('init_asset_preview', bounds);

          // Компонент мог размонтироваться во время создания HWND.
          if (!alive) {
            await invoke('stop_asset_preview');
            return;
          }

          initialized = true;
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

      try {
        await invoke('resize_asset_preview', bounds);
      } catch (reason) {
        if (alive) {
          vkError = String(reason);
        }
      }
    }

    async function start() {
      await new Promise<void>((resolve) => {
        requestAnimationFrame(() => resolve());
      });

      await new Promise<void>((resolve) => {
        setTimeout(resolve, 100);
      });

      if (!alive) return;

      observer = new ResizeObserver(() => {
        void syncViewport();
      });

      observer.observe(host);

      await syncViewport();
    }

    void start();

    return () => {
      alive = false;

      observer?.disconnect();

      if (initialized || initializing) {
        void invoke('stop_asset_preview').catch(() => {});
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
            await invoke('vk_clear_asset_preview');
            throw new Error('Не указан путь к источнику GTA SA.');
          }

          await invoke('vk_preview_object', {
            gtaRoot,
            model: selected.name,
            txdName: selected.txd_name?.trim() || null
          });
        } else {
          await invoke('vk_clear_asset_preview');
        }
      })
      .catch((reason: unknown) => {
        if (requestId === previewRequestId) {
          vkError = String(reason);
        }
      });
  });
</script>

<section class="preview-panel" aria-label="Предпросмотр ресурса"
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
</section>

<style>
  .preview-panel {
    display: flex;
    flex: 0 0 205px;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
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
</style>