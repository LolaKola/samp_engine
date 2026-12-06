<script lang="ts">
  import { activeModule, type ModuleId } from '$lib/stores/app';
  import FileCode from '@lucide/svelte/icons/file-code';
  import Hammer from '@lucide/svelte/icons/hammer';
  import Map from '@lucide/svelte/icons/map';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import Settings from '@lucide/svelte/icons/settings';
  import Server from '@lucide/svelte/icons/server';
  import FileCog from '@lucide/svelte/icons/file-cog';
  import MessageSquare from '@lucide/svelte/icons/message-square';
  import LayoutDashboard from '@lucide/svelte/icons/layout-dashboard';
  import Shirt from '@lucide/svelte/icons/shirt';

  let active = $state<ModuleId>('editor');
  activeModule.subscribe((v) => (active = v));

  const modules: { id: ModuleId; label: string; icon: typeof FileCode }[] = [
    { id: 'editor', label: 'Редактор', icon: FileCode },
    { id: 'compiler', label: 'Компилятор', icon: Hammer },
    { id: 'map', label: 'Map Editor', icon: Map },
    { id: 'dialogs', label: 'Диалоги', icon: MessageSquare },
    { id: 'ui_builder', label: 'UI / HUD', icon: LayoutDashboard },
    { id: 'accessories', label: 'Аксессуары', icon: Shirt },
    { id: 'project', label: 'Проект', icon: FolderOpen },
    { id: 'server', label: 'Сервер', icon: Server },
    { id: 'cfg', label: 'server.cfg', icon: FileCog }
  ];
</script>

<nav class="sidebar">
  <div class="section-label">Модули</div>

  {#each modules as m (m.id)}
    <button class:active={active === m.id} onclick={() => activeModule.set(m.id)}>
      <m.icon size={16} strokeWidth={1.75} />
      <span class="label">{m.label}</span>
    </button>
  {/each}

  <div class="spacer"></div>

  <button class:active={active === 'settings'} onclick={() => activeModule.set('settings')}>
    <Settings size={16} strokeWidth={1.75} />
    <span class="label">Настройки</span>
  </button>
</nav>

<style>
  .sidebar {
    width: var(--sidebar-w);
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 8px;
    background: var(--bg-panel);
    border-right: 1px solid var(--border);
    flex-shrink: 0;
  }

  .section-label {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.75px;
    color: var(--text-muted);
    padding: 2px 11px 10px;
  }

  .spacer { flex: 1; }

  button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 11px;
    border-radius: var(--radius);
    color: var(--text-dim);
    text-align: left;
    transition: background 0.12s, color 0.12s;
  }
  button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  button.active {
    background: var(--accent-soft);
    color: var(--text);
    box-shadow: inset 2px 0 0 var(--accent);
  }
  button.active :global(svg) { color: var(--accent); }
  button :global(svg) { flex-shrink: 0; }
  .label { font-size: 13px; font-weight: 500; }
</style>
