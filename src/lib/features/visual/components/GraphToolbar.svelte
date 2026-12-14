<script lang="ts">
  import LayoutGrid from '@lucide/svelte/icons/layout-grid';

  type PendingWireReconnect = {
    connectionId: string;
    endpoint: 'source' | 'target';
  };

  let {
    compactLayout,
    nodeCount,
    selectedNodeCount,
    pendingWireReconnect,
    assistantStatus,
    onAutoArrange,
    onCompactLayoutChange,
    onDuplicateConnections,
    onCancelReconnect
  }: {
    compactLayout: boolean;
    nodeCount: number;
    selectedNodeCount: number;
    pendingWireReconnect: PendingWireReconnect | null;
    assistantStatus: string;
    onAutoArrange: () => void;
    onCompactLayoutChange: (value: boolean) => void;
    onDuplicateConnections: () => void;
    onCancelReconnect: () => void;
  } = $props();
</script>

  <div class="graph-toolbar">
    <button
      type="button"
      class="layout-action"
      onpointerdown={(event) => event.stopPropagation()}
      onclick={onAutoArrange}
      disabled={graph.nodes.length < 2}
      title="Автоматически упорядочить узлы — Ctrl+Shift+L"
    >
      <LayoutGrid
        size={14}
        strokeWidth={1.9}
      />

      <span>Авто-раскладка</span>
    </button>

    <button
      type="button"
      class="layout-density"
      class:active={compactLayout}
      onpointerdown={(event) => event.stopPropagation()}
      aria-pressed={compactLayout}
      onclick={() => {
        onCompactLayoutChange(!compactLayout);
      }}
      title="Переключить компактные интервалы"
    >
      Компактно
    </button>

    <button
      type="button"
      class="assistant-action"
      onpointerdown={(event) => event.stopPropagation()}
      onclick={onDuplicateConnections}
      disabled={$selectedNodeIds.size < 2}
      title="Копировать входящие связи первого выделенного узла на остальные однотипные узлы"
    >
      Копировать связи
    </button>

    {#if pendingWireReconnect}
      <div class="assistant-mode">
        <span>
          Выбери
          {pendingWireReconnect.endpoint === 'source'
            ? 'Output'
            : 'Input'}
          pin
        </span>

        <button
          type="button"
          class="assistant-cancel"
          onpointerdown={(event) => event.stopPropagation()}
          onclick={onCancelReconnect}
        >
          Отмена
        </button>
      </div>

    {:else if assistantStatus}
      <span
        class="assistant-status"
        aria-live="polite"
      >
        {assistantStatus}
      </span>
    {/if}
  </div>

<style>
  /* ========================================================================
     AUTOMATIC NODE FORMATTING TOOLBAR
     ======================================================================== */

  .graph-toolbar {
    position: absolute;

    top: 12px;
    right: 12px;

    z-index: 8;

    display: flex;
    align-items: center;
    gap: 5px;

    padding: 5px;

    background: rgba(20, 25, 34, 0.94);

    border: 1px solid #303b4b;
    border-radius: 9px;

    box-shadow:
      0 5px 18px rgba(0, 0, 0, 0.28);

    backdrop-filter: blur(10px);
  }

  .graph-toolbar button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;

    min-height: 29px;

    padding: 0 10px;

    border: 1px solid transparent;
    border-radius: 6px;

    font-size: 11px;
    font-weight: 650;

    white-space: nowrap;

    color: #aab6c8;

    transition:
      background 0.12s ease,
      color 0.12s ease,
      border-color 0.12s ease;
  }

  .graph-toolbar button:hover:not(:disabled) {
    background: #293344;
    color: #f0f3f8;
  }

  .graph-toolbar button:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .graph-toolbar .layout-action {
    background: #293746;
    border-color: #3c526a;
    color: #d7e8fb;
  }

  .graph-toolbar .layout-action:hover:not(:disabled) {
    background: #344a60;
    border-color: #5b7898;
    color: #ffffff;
  }

  .graph-toolbar .layout-density {
    background: transparent;
    border-color: #303b4b;
    color: #8793a5;
  }

  .graph-toolbar .layout-density.active {
    background: rgba(255, 139, 69, 0.14);
    border-color: rgba(255, 139, 69, 0.42);
    color: #ffb27f;
  }

  /* ========================================================================
     NODE GRAPH ASSISTANT
     ======================================================================== */

  .graph-toolbar {
    flex-wrap: wrap;
    max-width: calc(100% - 24px);
  }

  .graph-toolbar .assistant-action {
    background: rgba(87, 118, 157, 0.16);
    border-color: rgba(112, 148, 191, 0.32);
    color: #b6d2f2;
  }

  .graph-toolbar .assistant-action:hover:not(:disabled) {
    background: rgba(87, 118, 157, 0.3);
    border-color: rgba(133, 171, 215, 0.55);
    color: #ffffff;
  }

  .assistant-mode {
    display: inline-flex;
    align-items: center;
    gap: 7px;

    padding: 3px 5px 3px 9px;

    border: 1px solid rgba(255, 158, 89, 0.4);
    border-radius: 6px;

    background: rgba(255, 139, 69, 0.12);

    color: #ffc08e;

    font-size: 10.5px;
    font-weight: 650;
  }

  .assistant-cancel {
    min-height: 24px !important;
    padding: 0 7px !important;

    border-color: rgba(255, 158, 89, 0.3) !important;

    background: rgba(255, 139, 69, 0.12) !important;

    color: #ffd1ac !important;
  }

  .assistant-cancel:hover {
    background: rgba(255, 139, 69, 0.24) !important;
  }

  .assistant-status {
    display: inline-block;

    max-width: 190px;

    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    padding: 0 6px;

    color: #91b9d8;

    font-size: 10px;
    font-weight: 550;
  }


</style>
