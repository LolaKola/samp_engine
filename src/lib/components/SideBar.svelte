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
  import Package from '@lucide/svelte/icons/package';

  let active = $state<ModuleId>('editor');
  activeModule.subscribe((v) => (active = v));

  // Бейдж: маленький статус-чип справа от названия
  type Item = { id: ModuleId; label: string; icon: typeof FileCode; badge?: string; badgeClass?: string };
  type Group = { title: string; items: Item[] };

  // Группы модулей по смыслу
  const groups: Group[] = [
    {
      title: 'Разработка',
      items: [
        { id: 'editor', label: 'Редактор', icon: FileCode },
        { id: 'compiler', label: 'Компилятор', icon: Hammer }
      ]
    },
    {
      title: '3D и визуал',
      items: [
        { id: 'assets', label: 'Ресурсы', icon: Package },
        { id: 'map', label: 'Map Editor', icon: Map, badge: 'VK', badgeClass: 'vk' },
        { id: 'dialogs', label: 'Диалоги', icon: MessageSquare },
        { id: 'ui_builder', label: 'UI / HUD', icon: LayoutDashboard },
        { id: 'accessories', label: 'Аксессуары', icon: Shirt, badge: 'WIP', badgeClass: 'wip' }
      ]
    },
    {
      title: 'Проект',
      items: [
        { id: 'project', label: 'Проект', icon: FolderOpen },
        { id: 'server', label: 'Сервер', icon: Server },
        { id: 'cfg', label: 'server.cfg', icon: FileCog }
      ]
    }
  ];
</script>

<nav class="sidebar">
  {#each groups as g (g.title)}
    <div class="group">
      <div class="section-label">{g.title}</div>
      {#each g.items as m (m.id)}
        <button class:active={active === m.id} onclick={() => activeModule.set(m.id)}>
          <m.icon size={16} strokeWidth={1.75} />
          <span class="label">{m.label}</span>
          {#if m.badge}<span class="badge {m.badgeClass}">{m.badge}</span>{/if}
        </button>
      {/each}
    </div>
  {/each}

  <div class="spacer"></div>

  <!-- Низ: настройки отдельно, с разделителем -->
  <div class="bottom">
    <button class:active={active === 'settings'} onclick={() => activeModule.set('settings')}>
      <Settings size={16} strokeWidth={1.75} />
      <span class="label">Настройки</span>
    </button>
  </div>
</nav>

<style>
  .sidebar {
    width: var(--sidebar-w);
    display: flex;
    flex-direction: column;
    padding: 10px 8px 8px;
    background: var(--bg-panel);
    border-right: 1px solid var(--border-soft);
    flex-shrink: 0;
    overflow-y: auto;
  }

  .group { margin-bottom: 14px; }
  .section-label {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.75px;
    color: var(--text-muted);
    padding: 2px 11px 7px;
  }

  button {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 11px;
    margin-bottom: 2px;
    border-radius: var(--radius);
    color: var(--text-dim);
    text-align: left;
  }
  button:hover {
    background: var(--bg-hover);
    color: var(--text);
    transform: translateX(2px);
  }

  /* Активный пункт: градиентная пилюля + свечение */
  button.active {
    background: linear-gradient(90deg, var(--accent-soft), transparent 85%);
    color: var(--text);
    box-shadow: inset 0 0 0 1px rgba(255, 122, 47, 0.22);
  }
  button.active::before {
    content: '';
    position: absolute;
    left: 0; top: 20%; bottom: 20%;
    width: 3px;
    border-radius: 0 3px 3px 0;
    background: var(--gradient-accent);
    box-shadow: 0 0 10px var(--accent-glow);
  }
  button.active :global(svg) { color: var(--accent); }
  button :global(svg) { flex-shrink: 0; }

  .label { flex: 1; font-size: 13px; font-weight: 500; }

  /* Бейджи статусов */
  .badge {
    font-size: 9px;
    font-weight: 700;
    letter-spacing: 0.5px;
    padding: 2px 6px;
    border-radius: 999px;
  }
  .badge.vk {
    color: #8dffb0;
    background: rgba(61, 214, 140, 0.12);
    border: 1px solid rgba(61, 214, 140, 0.3);
  }
  .badge.wip {
    color: var(--warning);
    background: rgba(245, 165, 36, 0.1);
    border: 1px solid rgba(245, 165, 36, 0.28);
  }

  .spacer { flex: 1; }
  .bottom {
    border-top: 1px solid var(--border-soft);
    padding-top: 8px;
  }
</style>