<script lang="ts">
  import {
    NODE_LIBRARY,
    PIN_COLORS,
    PIN_LABELS
  } from './types';

  import {
    getConnectableNodeKinds,
    type PinDragOrigin
  } from './store';

  import Search from '@lucide/svelte/icons/search';

  let {
    x,
    y,
    worldX,
    worldY,
    origin,
    onClose,
    onSelect
  }: {
    x: number;
    y: number;

    worldX: number;
    worldY: number;

    origin: PinDragOrigin;

    onClose: () => void;

    onSelect: (
      kind: string,
      worldX: number,
      worldY: number,
      origin: PinDragOrigin
    ) => void;
  } = $props();

  let query = $state('');
  let searchInput: HTMLInputElement | undefined = $state();

  /**
   * Совместимость определяется направлением исходного пина.
   *
   * Output -> новый Input.
   * Input -> новый Output.
   */
  const compatibleKinds = $derived.by(() => {
    return new Set(
      getConnectableNodeKinds(
        origin.pinType,
        origin.direction,
        origin.containerKind
      )
    );
  });

  const filteredNodes = $derived.by(() => {
    const normalized = query.trim().toLowerCase();

    return NODE_LIBRARY.filter((node) => {
      if (!compatibleKinds.has(node.kind)) {
        return false;
      }

      if (!normalized) {
        return true;
      }

      return (
        node.title.toLowerCase().includes(normalized) ||
        node.kind.toLowerCase().includes(normalized) ||
        node.category.toLowerCase().includes(normalized) ||
        node.subcategory.toLowerCase().includes(normalized)
      );
    });
  });

  const pinTypeName = $derived(
    PIN_LABELS[origin.pinType]
  );

  const requiredDirection = $derived(
    origin.direction === 'output'
      ? 'Input'
      : 'Output'
  );

  function chooseNode(kind: string): void {
    onSelect(
      kind,
      worldX,
      worldY,
      origin
    );
  }

  function onSearchKeyDown(event: KeyboardEvent): void {
    event.stopPropagation();

    if (event.code === 'Escape') {
      event.preventDefault();
      onClose();
    }
  }

  $effect(() => {
    // После открытия меню сразу активируем поиск.
    queueMicrotask(() => {
      searchInput?.focus();
    });
  });
</script>

<div
  class="spawn-node-menu"
  role="dialog"
  aria-label="Добавить совместимую ноду"
  tabindex="-1"
  style={`left: ${x}px; top: ${y}px`}
  onpointerdown={(event) => event.stopPropagation()}
>
  <div class="menu-header">
    <div class="menu-title">
      Добавить совместимую ноду
    </div>

    <button
      type="button"
      class="close-button"
      title="Закрыть"
      onclick={onClose}
    >
      ×
    </button>
  </div>

  <div class="pin-info">
    <span
      class="pin-indicator"
      style={`--pin-color: ${PIN_COLORS[origin.pinType]}`}
    ></span>

    <span>{pinTypeName}</span>

    <span class="pin-arrow">
      {origin.direction === 'output' ? '→' : '←'}
    </span>

    <span class="required-direction">
      {requiredDirection}
    </span>
  </div>

  <div class="search">
    <Search
      size={14}
      strokeWidth={2}
    />

    <input
      bind:this={searchInput}
      bind:value={query}
      placeholder="Поиск узлов..."
      onkeydown={onSearchKeyDown}
    />
  </div>

  <div class="node-list">
    {#each filteredNodes as node (node.kind)}
      <button
        type="button"
        class="node-item"
        style={`--node-color: ${node.color ?? '#5a7a9a'}`}
        onclick={() => chooseNode(node.kind)}
      >
        <span class="node-indicator"></span>

        <span class="node-name">
          {node.title}
        </span>

        <span class="node-category">
          {node.subcategory}
        </span>
      </button>
    {/each}

    {#if filteredNodes.length === 0}
      <div class="empty">
        Нет совместимых узлов для этого типа пина.
      </div>
    {/if}
  </div>

  <div class="menu-footer">
    Выбранная нода автоматически подключится к исходному пину.
  </div>
</div>

<style>
  .spawn-node-menu {
    position: fixed;
    z-index: 210;

    width: 300px;
    max-width: calc(100vw - 20px);
    max-height: min(520px, calc(100vh - 20px));

    display: flex;
    flex-direction: column;

    padding: 7px;

    overflow: hidden;

    background: #1a202b;

    border: 1px solid #3a485b;
    border-radius: 10px;

    box-shadow:
      0 16px 48px rgba(0, 0, 0, 0.56),
      0 2px 8px rgba(0, 0, 0, 0.32);

    color: #e8edf5;
  }

  .menu-header {
    display: flex;
    align-items: center;
    justify-content: space-between;

    min-height: 27px;

    padding: 2px 5px 5px;
  }

  .menu-title {
    font-size: 11px;
    font-weight: 750;

    color: #dce8f7;
  }

  .close-button {
    width: 22px;
    height: 22px;

    display: grid;
    place-items: center;

    border-radius: 5px;

    background: transparent;
    color: #8695a8;

    font-size: 19px;
    line-height: 1;
  }

  .close-button:hover {
    background: #2b3646;
    color: #ffffff;
  }

  .pin-info {
    display: flex;
    align-items: center;
    gap: 7px;

    padding: 7px 9px;
    margin-bottom: 6px;

    border: 1px solid #354355;
    border-radius: 7px;

    background: #141a23;

    color: #b9c9dc;

    font-size: 10.5px;
    font-weight: 650;
  }

  .pin-indicator {
    width: 9px;
    height: 9px;

    flex-shrink: 0;

    border-radius: 50%;

    background: var(--pin-color);
    box-shadow: 0 0 7px var(--pin-color);
  }

  .pin-arrow {
    margin-left: auto;

    color: #8d9cb0;
    font-size: 14px;
  }

  .required-direction {
    color: #8fb9e6;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 8px;

    min-height: 34px;

    padding: 0 10px;
    margin-bottom: 5px;

    border: 1px solid #354255;
    border-radius: 7px;

    background: #111720;

    color: #8594a8;
  }

  .search:focus-within {
    border-color: #5e8dbd;
  }

  .search input {
    flex: 1;

    min-width: 0;

    border: none;
    outline: none;

    background: transparent;

    color: #edf3fa;

    font: inherit;
    font-size: 11.5px;
  }

  .search input::placeholder {
    color: #69788b;
  }

  .node-list {
    display: flex;
    flex-direction: column;
    gap: 2px;

    min-height: 0;
    overflow-y: auto;
  }

  .node-item {
    display: flex;
    align-items: center;
    gap: 8px;

    width: 100%;
    min-height: 34px;

    padding: 6px 9px;

    border: 1px solid transparent;
    border-radius: 6px;

    background: transparent;

    color: #dce5f1;

    text-align: left;
  }

  .node-item:hover {
    background: #2a384a;
    border-color: #435c78;
  }

  .node-indicator {
    width: 3px;
    height: 18px;

    flex-shrink: 0;

    border-radius: 3px;

    background: var(--node-color);
  }

  .node-name {
    min-width: 0;

    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    font-size: 11.5px;
    font-weight: 650;
  }

  .node-category {
    flex-shrink: 0;

    margin-left: auto;

    color: #7e8da1;

    font-size: 9px;
  }

  .empty {
    padding: 18px 10px;

    color: #8593a6;

    font-size: 11px;
    line-height: 1.5;

    text-align: center;
  }

  .menu-footer {
    padding: 8px 5px 3px;
    margin-top: 5px;

    border-top: 1px solid #303a49;

    color: #78889d;

    font-size: 9.5px;
    line-height: 1.4;
  }
</style>