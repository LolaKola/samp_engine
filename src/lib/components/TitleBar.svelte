<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { goto } from '$app/navigation';
  import { activeModule, editorMode, type EditorMode } from '$lib/stores/app';
  import Minus from '@lucide/svelte/icons/minus';
  import Square from '@lucide/svelte/icons/square';
  import X from '@lucide/svelte/icons/x';
  import FilePlus2 from '@lucide/svelte/icons/file-plus-2';
  import Save from '@lucide/svelte/icons/save';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import LogOut from '@lucide/svelte/icons/log-out';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import Search from '@lucide/svelte/icons/search';
  import Play from '@lucide/svelte/icons/play';
  import Settings from '@lucide/svelte/icons/settings';
  import Hammer from '@lucide/svelte/icons/hammer';
  import Blocks from '@lucide/svelte/icons/blocks';
  import Code2 from '@lucide/svelte/icons/code-2';

  const appWindow = getCurrentWindow();
  let openMenu = $state<string | null>(null);
  let module = $state('editor');
  let mode = $state<EditorMode>('code');

  activeModule.subscribe((v) => (module = v));
  editorMode.subscribe((v) => (mode = v));

  type MenuItem = {
    label?: string;
    shortcut?: string;
    icon?: typeof FilePlus2;
    action?: () => void;
    separator?: boolean;
    danger?: boolean;
  };

  const menus: { id: string; label: string; items: MenuItem[] }[] = [
    {
      id: 'project',
      label: 'Проект',
      items: [
        { label: 'Новый проект', shortcut: 'Ctrl+N', icon: FilePlus2, action: () => goto('/workspace') },
        { label: 'Сохранить', shortcut: 'Ctrl+S', icon: Save, action: () => {} },
        { label: 'Открыть', shortcut: 'Ctrl+O', icon: FolderOpen, action: () => {} },
        { separator: true },
        { label: 'Выход', icon: LogOut, action: () => appWindow.close(), danger: true }
      ]
    },
    {
      id: 'editor',
      label: 'Редактор',
      items: [
        { label: 'Отменить', shortcut: 'Ctrl+Z', icon: Undo2, action: () => {} },
        { label: 'Повторить', shortcut: 'Ctrl+Y', icon: Redo2, action: () => {} },
        { separator: true },
        { label: 'Найти', shortcut: 'Ctrl+F', icon: Search, action: () => {} }
      ]
    },
    {
      id: 'build',
      label: 'Сборка',
      items: [
        { label: 'Скомпилировать', shortcut: 'F5', icon: Hammer, action: () => {} },
        { label: 'Запустить сервер', shortcut: 'F6', icon: Play, action: () => {} }
      ]
    },
    {
      id: 'view',
      label: 'Вид',
      items: [
        { label: 'Настройки', icon: Settings, action: () => activeModule.set('settings') }
      ]
    }
  ];

  function toggleVisual() {
    editorMode.update((m) => (m === 'code' ? 'visual' : 'code'));
    if (module !== 'editor') activeModule.set('editor');
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') openMenu = null; }} />

<header class="titlebar" data-tauri-drag-region>
  <div class="brand" data-tauri-drag-region>
    <span class="logo">S</span>
    <span class="name">Samp Engine</span>
  </div>

  <nav class="menubar">
    {#each menus as menu (menu.id)}
      <div class="menu">
        <button
          class:open={openMenu === menu.id}
          onclick={() => (openMenu = openMenu === menu.id ? null : menu.id)}
          onmouseenter={() => { if (openMenu) openMenu = menu.id; }}
        >
          {menu.label}
        </button>

        {#if openMenu === menu.id}
          <div class="dropdown">
            {#each menu.items as item}
              {#if item.separator}
                <hr />
              {:else}
                <button
                  class="item"
                  class:danger={item.danger}
                  onclick={() => { openMenu = null; item.action?.(); }}
                >
                  {#if item.icon}<item.icon size={14} strokeWidth={1.75} />{/if}
                  <span class="label">{item.label}</span>
                  <span class="shortcut">{item.shortcut ?? ''}</span>
                </button>
              {/if}
            {/each}
          </div>
        {/if}
      </div>
    {/each}
  </nav>

  <!-- Квадратная кнопка визуального программирования — рядом с «Вид», только в редакторе -->
  {#if module === 'editor'}
    <button
      class="visual-btn"
      class:active={mode === 'visual'}
      onclick={toggleVisual}
      title={mode === 'visual' ? 'Режим кода' : 'Визуальное программирование'}
    >
      {#if mode === 'visual'}
        <Code2 size={15} strokeWidth={1.9} />
      {:else}
        <Blocks size={15} strokeWidth={1.9} />
      {/if}
    </button>
  {/if}

  <div class="spacer" data-tauri-drag-region></div>

  <div class="controls">
    <button onclick={() => appWindow.minimize()} title="Свернуть">
      <Minus size={14} strokeWidth={1.5} />
    </button>
    <button onclick={() => appWindow.toggleMaximize()} title="Развернуть">
      <Square size={11} strokeWidth={1.5} />
    </button>
    <button class="close" onclick={() => appWindow.close()} title="Закрыть">
      <X size={14} strokeWidth={1.5} />
    </button>
  </div>
</header>

{#if openMenu}
  <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_static_element_interactions -->
  <div class="backdrop" onclick={() => (openMenu = null)}></div>
{/if}

<style>
  .titlebar {
    position: relative;
    z-index: 50;
    height: var(--titlebar-h);
    display: flex;
    align-items: center;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 14px 0 12px;
  }

  .logo {
    width: 20px;
    height: 20px;
    display: grid;
    place-items: center;
    background: linear-gradient(135deg, var(--accent), #ff9a4a);
    color: #0c0e12;
    font-weight: 800;
    font-size: 11px;
    border-radius: 5px;
    box-shadow: 0 0 12px var(--accent-glow);
  }

  .name {
    font-size: 12.5px;
    color: var(--text-dim);
    letter-spacing: 0.25px;
    font-weight: 550;
  }

  .menubar { display: flex; height: 100%; }

  .menu { position: relative; display: flex; }

  .menu > button {
    height: 100%;
    padding: 0 12px;
    font-size: 12.5px;
    color: var(--text-dim);
  }
  .menu > button:hover,
  .menu > button.open {
    background: var(--bg-elevated);
    color: var(--text);
  }

  .dropdown {
    position: absolute;
    top: calc(100% + 2px);
    left: 0;
    min-width: 248px;
    padding: 6px;
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    box-shadow: var(--shadow);
    z-index: 60;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 11px;
    border-radius: var(--radius-sm);
    font-size: 12.5px;
    color: var(--text);
    text-align: left;
  }
  .item:hover { background: var(--accent); color: #0c0e12; }
  .item.danger:hover { background: var(--danger); color: #fff; }
  .item .label { flex: 1; }
  .shortcut {
    font-size: 11px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  .item:hover .shortcut { color: inherit; opacity: 0.65; }

  hr {
    border: none;
    border-top: 1px solid var(--border);
    margin: 5px 6px;
  }

  /* Квадратная кнопка визуального режима */
  .visual-btn {
    width: 28px;
    height: 28px;
    margin-left: 6px;
    display: grid;
    place-items: center;
    border-radius: 7px;
    color: var(--text-dim);
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    transition: all 0.15s ease;
  }
  .visual-btn:hover {
    color: var(--text);
    border-color: #3a4250;
    background: var(--bg-hover);
  }
  .visual-btn.active {
    color: #0c0e12;
    background: var(--accent);
    border-color: var(--accent);
    box-shadow: 0 0 14px var(--accent-glow);
  }

  .spacer { flex: 1; height: 100%; }

  .controls { display: flex; height: 100%; }
  .controls button {
    width: 46px;
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--text-dim);
  }
  .controls button:hover { background: var(--bg-elevated); color: var(--text); }
  .controls .close:hover { background: var(--danger); color: #fff; }

  .backdrop { position: fixed; inset: 0; z-index: 40; }
</style>
