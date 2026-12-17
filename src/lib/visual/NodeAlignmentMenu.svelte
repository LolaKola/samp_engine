<script lang="ts">
  import AlignStartVertical from '@lucide/svelte/icons/align-start-vertical';
  import AlignCenterVertical from '@lucide/svelte/icons/align-center-vertical';
  import AlignEndVertical from '@lucide/svelte/icons/align-end-vertical';
  import AlignStartHorizontal from '@lucide/svelte/icons/align-start-horizontal';
  import AlignCenterHorizontal from '@lucide/svelte/icons/align-center-horizontal';
  import AlignEndHorizontal from '@lucide/svelte/icons/align-end-horizontal';
  import Rows3 from '@lucide/svelte/icons/rows-3';
  import Columns3 from '@lucide/svelte/icons/columns-3';

  export type NodeAlignmentAction =
    | 'left' | 'center-x' | 'right'
    | 'top' | 'center-y' | 'bottom'
    | 'distribute-horizontal' | 'distribute-vertical';

  let {
    x,
    y,
    nodeCount,
    onClose,
    onAction
  }: {
    x: number;
    y: number;
    nodeCount: number;
    onClose: () => void;
    onAction: (action: NodeAlignmentAction) => void;
  } = $props();

  const groups: {
    title: string;
    items: { id: NodeAlignmentAction; label: string; icon: typeof AlignStartVertical; minimum?: number }[];
  }[] = [
    { title: 'Выравнивание по горизонтали', items: [
      { id: 'left', label: 'По левому краю', icon: AlignStartVertical },
      { id: 'center-x', label: 'По центру', icon: AlignCenterVertical },
      { id: 'right', label: 'По правому краю', icon: AlignEndVertical }
    ] },
    { title: 'Выравнивание по вертикали', items: [
      { id: 'top', label: 'По верхнему краю', icon: AlignStartHorizontal },
      { id: 'center-y', label: 'По середине', icon: AlignCenterHorizontal },
      { id: 'bottom', label: 'По нижнему краю', icon: AlignEndHorizontal }
    ] },
    { title: 'Распределение', items: [
      { id: 'distribute-horizontal', label: 'Равномерно по горизонтали', icon: Columns3, minimum: 3 },
      { id: 'distribute-vertical', label: 'Равномерно по вертикали', icon: Rows3, minimum: 3 }
    ] }
  ];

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
</script>

<div
  class="alignment-menu"
  bind:this={menuElement}
  style:left={position.x + 'px'}
  style:top={position.y + 'px'}
  role="menu"
  aria-label="Выравнивание выбранных нод"
  onpointerdown={(event) => event.stopPropagation()}
  oncontextmenu={(event) => event.preventDefault()}
>
  <div class="menu-heading">
    <strong>Выравнивание нод</strong>
    <span>{nodeCount} выбрано</span>
  </div>
  {#each groups as group (group.title)}
    <div class="menu-section">{group.title}</div>
    {#each group.items as item (item.id)}
      <button
        type="button"
        role="menuitem"
        disabled={nodeCount < (item.minimum ?? 2)}
        onclick={() => onAction(item.id)}
      >
        <item.icon size={14} strokeWidth={1.8} />
        <span>{item.label}</span>
      </button>
    {/each}
  {/each}
  <div class="menu-footer">ПКМ по выделению · Esc для закрытия</div>
</div>

<svelte:window onkeydown={(event) => { if (event.key === 'Escape') onClose(); }} />

<style>
  .alignment-menu {
    position: fixed;
    z-index: 231;
    width: 258px;
    padding: 7px;
    color: #e5edf7;
    background: linear-gradient(155deg, #202938, #171d28 72%);
    border: 1px solid rgba(148, 163, 184, 0.24);
    border-radius: 10px;
    box-shadow: 0 16px 44px rgba(0, 0, 0, 0.52);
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
  .alignment-menu button {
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
  .alignment-menu button:hover:not(:disabled) {
    color: #fff;
    background: rgba(108, 151, 207, 0.16);
    border-color: rgba(108, 151, 207, 0.25);
  }
  .alignment-menu button:disabled { opacity: 0.35; cursor: not-allowed; }
  .alignment-menu button :global(svg) { color: #91b9e8; }
  .menu-footer {
    padding: 8px 8px 3px;
    margin-top: 5px;
    color: #718198;
    border-top: 1px solid rgba(148, 163, 184, 0.12);
    font-size: 9px;
  }
</style>
