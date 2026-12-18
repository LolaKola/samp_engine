<script lang="ts">
  export type NodeContextAction =
    | 'delete'
    | 'cut'
    | 'copy'
    | 'duplicate'
    | 'refresh'
    | 'break-links'
    | 'toggle-breakpoint'
    | 'add-breakpoint'
    | 'alignment'
    | 'collapse-function'
    | 'collapse-nodes'
    | 'collapse-macro'
    | 'expand-node';

  let {
    x,
    y,
    nodeCount,
    breakpointCount,
    canExpand,
    onClose,
    onAction
  }: {
    x: number;
    y: number;
    nodeCount: number;
    breakpointCount: number;
    canExpand: boolean;
    onClose: () => void;
    onAction: (action: NodeContextAction) => void;
  } = $props();

  let position = $state({ x: 0, y: 0 });
  let menuElement: HTMLDivElement | undefined = $state();

  $effect(() => {
    const requestedX = x;
    const requestedY = y;
    let cancelled = false;

    void Promise.resolve().then(() => {
      if (cancelled || !menuElement) return;
      const rect = menuElement.getBoundingClientRect();
      position = {
        x: Math.min(Math.max(8, requestedX), Math.max(8, window.innerWidth - rect.width - 8)),
        y: Math.min(Math.max(8, requestedY), Math.max(8, window.innerHeight - rect.height - 8))
      };
    });

    return () => { cancelled = true; };
  });

  function invoke(action: NodeContextAction): void {
    onAction(action);
  }
</script>

<div
  class="node-context-menu"
  bind:this={menuElement}
  style:left={position.x + 'px'}
  style:top={position.y + 'px'}
  role="menu"
  tabindex="-1"
  aria-label="Действия Blueprint ноды"
  onpointerdown={(event) => event.stopPropagation()}
  oncontextmenu={(event) => event.preventDefault()}
>
  <div class="menu-heading">
    <strong>Node Actions</strong>
    <span>{nodeCount} выбрано</span>
  </div>

  <div class="menu-section">Collapse</div>
  <button type="button" role="menuitem" onclick={() => invoke('collapse-nodes')}>
    <span class="menu-icon">▣</span>
    <span>Collapse to Nodes</span>
  </button>
  <button type="button" role="menuitem" disabled={!canExpand} onclick={() => invoke('expand-node')}>
    <span class="menu-icon">↗</span>
    <span>Expand Node</span>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('collapse-function')}>
    <span class="menu-icon">ƒ</span>
    <span>Collapse to Function</span>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('collapse-macro')}>
    <span class="menu-icon">◇</span>
    <span>Collapse to Macro</span>
  </button>

  <div class="menu-divider"></div>
  <button type="button" role="menuitem" onclick={() => invoke('delete')}>
    <span class="menu-icon">⌫</span>
    <span>Delete</span>
    <kbd>Del</kbd>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('cut')}>
    <span class="menu-icon">✂</span>
    <span>Cut</span>
    <kbd>Ctrl+X</kbd>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('copy')}>
    <span class="menu-icon">▢</span>
    <span>Copy</span>
    <kbd>Ctrl+C</kbd>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('duplicate')}>
    <span class="menu-icon">▣</span>
    <span>Duplicate</span>
    <kbd>Ctrl+D</kbd>
  </button>
  <button type="button" role="menuitem" onclick={() => invoke('refresh')}>
    <span class="menu-icon">↻</span>
    <span>Refresh Nodes</span>
  </button>

  <div class="menu-divider"></div>
  <button type="button" role="menuitem" onclick={() => invoke('break-links')}>
    <span class="menu-icon">⌁</span>
    <span>Break Link(s)</span>
  </button>

  <div class="menu-divider"></div>
  <button type="button" role="menuitem" onclick={() => invoke('toggle-breakpoint')}>
    <span class="menu-icon breakpoint-icon">●</span>
    <span>Toggle Breakpoint</span>
    {#if breakpointCount > 0}
      <span class="checked-mark">✓</span>
    {/if}
  </button>
  <button
    type="button"
    role="menuitem"
    disabled={breakpointCount === nodeCount}
    onclick={() => invoke('add-breakpoint')}
  >
    <span class="menu-icon breakpoint-icon">●</span>
    <span>Add Breakpoint</span>
  </button>

  <div class="menu-divider"></div>
  <button
    type="button"
    role="menuitem"
    disabled={nodeCount < 2}
    onclick={() => invoke('alignment')}
  >
    <span class="menu-icon">↔</span>
    <span>Alignment</span>
    <span class="submenu-arrow">›</span>
  </button>
  <div class="menu-footer">ПКМ по выделению · Esc для закрытия</div>
</div>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape') onClose(); }} />

<style>
  .node-context-menu {
    position: fixed;
    z-index: 232;
    width: 258px;
    max-height: min(80vh, 680px);
    overflow-y: auto;
    padding: 7px;
    color: #e5edf7;
    background: linear-gradient(155deg, #202938, #171d28 72%);
    border: 1px solid rgba(148, 163, 184, 0.24);
    border-radius: 10px;
    box-shadow: 0 16px 44px rgba(0, 0, 0, 0.52);
    user-select: none;
  }

  .menu-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 8px 9px;
    border-bottom: 1px solid rgba(148, 163, 184, 0.14);
  }

  .menu-heading strong { font-size: 12px; font-weight: 750; }
  .menu-heading span { color: #8797ad; font-size: 10px; }

  .menu-section {
    padding: 9px 8px 4px;
    color: #8293aa;
    font-size: 9px;
    font-weight: 800;
    letter-spacing: 0.55px;
    text-transform: uppercase;
  }

  .node-context-menu button {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 31px;
    padding: 6px 9px;
    color: #cbd7e6;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 6px;
    font: inherit;
    font-size: 11px;
    text-align: left;
    cursor: pointer;
  }

  .node-context-menu button:hover:not(:disabled) {
    color: #fff;
    background: rgba(108, 151, 207, 0.16);
    border-color: rgba(108, 151, 207, 0.25);
  }

  .node-context-menu button:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .menu-icon {
    display: inline-grid;
    place-items: center;
    width: 16px;
    flex: 0 0 16px;
    color: #91b9e8;
    font-size: 14px;
    font-weight: 700;
    line-height: 1;
  }

  .breakpoint-icon { color: #f0646b; font-size: 12px; }
  kbd {
    margin-left: auto;
    color: #78889e;
    font: inherit;
    font-size: 9px;
  }

  .checked-mark,
  .submenu-arrow {
    margin-left: auto;
    color: #91b9e8;
    font-size: 13px;
  }

  .menu-divider {
    height: 1px;
    margin: 6px 3px;
    background: rgba(148, 163, 184, 0.14);
  }

  .menu-footer {
    padding: 8px 8px 3px;
    margin-top: 5px;
    color: #718198;
    border-top: 1px solid rgba(148, 163, 184, 0.12);
    font-size: 9px;
  }
</style>
