<script lang="ts">
  let {
    element = $bindable(),
    vkReady,
    onDropAsset
  }: {
    element: HTMLDivElement;
    vkReady: boolean;
    onDropAsset: (assetLabel: string) => void;
  } = $props();

  let dragOver = $state(false);
</script>

<div
  class="viewport"
  class:drag={dragOver}
  role="region"
  aria-label="Область 3D-просмотра. Перетащите сюда объект."
  bind:this={element}
  ondragover={(event) => {
    event.preventDefault();
    dragOver = true;
  }}
  ondragleave={(event) => {
    const nextTarget = event.relatedTarget;
    if (!(nextTarget instanceof Node) || !event.currentTarget.contains(nextTarget)) {
      dragOver = false;
    }
  }}
  ondrop={(event) => {
    event.preventDefault();
    dragOver = false;
    const raw = event.dataTransfer?.getData('text/plain') || '';
    if (raw) onDropAsset(raw);
  }}
>
  {#if !vkReady}
    <div class="placeholder">
      <span class="placeholder-mark">◇</span>
      <span>Ожидание Vulkan…</span>
      <small>3D viewport инициализируется</small>
    </div>
  {/if}
</div>

<style>
  .viewport {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 0;
    background: transparent;
  }

  .viewport.drag {
    outline: 2px dashed var(--accent);
    outline-offset: -8px;
    background: color-mix(in srgb, var(--accent) 4%, transparent);
  }

  .placeholder {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-muted);
    font-size: 12px;
    pointer-events: none;
  }

  .placeholder-mark { color: var(--accent); font-size: 28px; opacity: 0.65; }
  .placeholder small { color: var(--text-muted); font-size: 10px; }
</style>
