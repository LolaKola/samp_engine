<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { listen } from '@tauri-apps/api/event';
  import { goto } from '$app/navigation';
  import {
      activeModule,
      editorMode
  } from '$lib/stores/app';
  import {
      closeProject,
      projectInfo,
      saveProjectFiles
  } from '$lib/stores/project';

  import Minus from '@lucide/svelte/icons/minus';
  import Square from '@lucide/svelte/icons/square';
  import Copy from '@lucide/svelte/icons/copy';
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

  import {
    canUndoVisual,
    canRedoVisual,
    undoVisual,
    redoVisual
  } from '$lib/visual/store';

  import {
    canUndoScene,
    canRedoScene,
    undoScene,
    redoScene
  } from '$lib/stores/scene';

  const appWindow = getCurrentWindow();

  let openMenu = $state<string | null>(null);
  // Активный модуль автоматически синхронизируется со Store.
  let module = $derived($activeModule);

  // Режим редактора также автоматически обновляется.
  let mode = $derived($editorMode);

  const historyScope = $derived(
    module === 'map'
      ? 'scene'
      : module === 'editor' && mode === 'visual'
        ? 'visual'
        : null
  );

  const canUndoActive = $derived(
    historyScope === 'scene'
      ? $canUndoScene
      : historyScope === 'visual'
        ? $canUndoVisual
        : false
  );

  const canRedoActive = $derived(
    historyScope === 'scene'
      ? $canRedoScene
      : historyScope === 'visual'
        ? $canRedoVisual
        : false
  );

  function undoActiveHistory() {
    if (historyScope === 'scene') {
      undoScene();
    } else if (historyScope === 'visual') {
      undoVisual();
    }
  }

  function redoActiveHistory() {
    if (historyScope === 'scene') {
      redoScene();
    } else if (historyScope === 'visual') {
      redoVisual();
    }
  }

  function onGlobalKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      openMenu = null;
      return;
    }

    if (!historyScope || !(event.ctrlKey || event.metaKey) || event.altKey) {
      return;
    }

    const target = event.target as HTMLElement | null;

    if (
      target &&
      (
        target.isContentEditable ||
        target.tagName === 'INPUT' ||
        target.tagName === 'TEXTAREA' ||
        target.tagName === 'SELECT'
      )
    ) {
      return;
    }

    const key = event.key.toLowerCase();

    if (key === 'z') {
      event.preventDefault();

      if (event.shiftKey) {
        redoActiveHistory();
      } else {
        undoActiveHistory();
      }
    } else if (key === 'y') {
      event.preventDefault();
      redoActiveHistory();
    }
  }

  let maximized = $state(false);

  // =========================================================================
  // PROJECT NAVIGATION
  // =========================================================================

  let closingProject = $state(false);
  let projectActionError = $state('');

  /**
   * Безопасно возвращает пользователя на StartScreen.
   *
   * Если проект активен:
   * 1. closeProject() сохраняет изменённые данные.
   * 2. Backend закрывает активный проект.
   * 3. Frontend очищает состояние проекта.
   *
   * После успешного закрытия открывается StartScreen.
   * Само приложение и его окно остаются запущенными.
   */
  async function onReturnToStartScreen(): Promise<void> {
    if (closingProject) {
      return;
    }

    closingProject = true;
    projectActionError = '';

    try {
      if ($projectInfo) {
        await closeProject();
      }

      await goto('/');
    } catch (error) {
      const message = error instanceof Error
        ? error.message
        : String(error);

      projectActionError =
        `Не удалось вернуться на StartScreen: ${message}`;
    } finally {
      closingProject = false;
    }
  }

  /**
   * Сохраняет текущий проект через единый Project Store.
   *
   * Сохранение включает Visual Graph, сгенерированный Pawn
   * и SourceMap через существующий Backend pipeline.
   */
  async function onSaveProject(): Promise<void> {
    if (!$projectInfo || closingProject) {
      return;
    }

    projectActionError = '';

    try {
      await saveProjectFiles();
    } catch (error) {
      const message = error instanceof Error
        ? error.message
        : String(error);

      projectActionError =
        `Не удалось сохранить проект: ${message}`;
    }
  }

  // Следим за размером окна и ошибками остановки сервера.
  onMount(() => {
    let unlistenResize: (() => void) | undefined;
    let unlistenShutdownError: (() => void) | undefined;
    let disposed = false;

    void listen<string>('server-shutdown-error', (event) => {
      projectActionError =
        `Не удалось остановить SA-MP сервер: ${event.payload}`;
    })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
        } else {
          unlistenShutdownError = unlisten;
        }
      })
      .catch((error) => {
        console.error('Не удалось подписаться на ошибки сервера:', error);
      });

    void (async () => {
      try {
        maximized = await appWindow.isMaximized();

        const unlisten = await appWindow.onResized(async () => {
          maximized = await appWindow.isMaximized();
        });

        if (disposed) {
          unlisten();
        } else {
          unlistenResize = unlisten;
        }
      } catch (error) {
        console.error('Не удалось отслеживать размер окна:', error);
      }
    })();

    return () => {
      disposed = true;

      unlistenResize?.();
      unlistenShutdownError?.();
    };
  });

  type MenuItem = {
    label?: string;
    shortcut?: string;
    icon?: typeof FilePlus2;
    action?: () => void;
    separator?: boolean;
    danger?: boolean;
    requiresProject?: boolean;
  };

  const menus: { id: string; label: string; items: MenuItem[] }[] = [
    {
      id: 'project',
      label: 'Проект',
      items: [
        {
          label: 'Новый проект',
          shortcut: 'Ctrl+N',
          icon: FilePlus2,
          action: () => {
            void onReturnToStartScreen();
          }
        },
        {
          label: 'Сохранить',
          shortcut: 'Ctrl+S',
          icon: Save,
          action: () => {
            void onSaveProject();
          },
          requiresProject: true
        },
        {
          label: 'Открыть',
          shortcut: 'Ctrl+O',
          icon: FolderOpen,
          action: () => {
            void onReturnToStartScreen();
          }
        },
        {
          label: 'Закрыть проект',
          icon: LogOut,
          action: () => {
            void onReturnToStartScreen();
          },
          requiresProject: false
        },
        {
          separator: true
        },
        {
          label: 'Выход',
          icon: LogOut,
          action: () => {
            appWindow.close();
          },
          danger: true
        }
      ]
    },
    {
      id: 'editor',
      label: 'Редактор',
      items: [
        { label: 'Отменить', shortcut: 'Ctrl+Z', icon: Undo2, action: undoActiveHistory },
        { label: 'Повторить', shortcut: 'Ctrl+Y', icon: Redo2, action: redoActiveHistory },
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
      items: [{ label: 'Настройки', icon: Settings, action: () => activeModule.set('settings') }]
    }
  ];

  function toggleVisual() {
    editorMode.update((m) => (m === 'code' ? 'visual' : 'code'));
    if (module !== 'editor') activeModule.set('editor');
  }
</script>

<svelte:window onkeydown={onGlobalKeydown} />

<header class="titlebar" data-tauri-drag-region>
  <!-- Бренд: градиентный логотип со свечением -->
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
            {#each menu.items.filter((item) => !item.requiresProject || $projectInfo) as item}
              {#if item.separator}
                <hr />
              {:else}
                <button
                  class="item"
                  class:danger={item.danger}
                  disabled={
                    (item.label === 'Отменить' && !canUndoActive) ||
                    (item.label === 'Повторить' && !canRedoActive)
                  }
                  onclick={() => {
                    openMenu = null;
                    item.action?.();
                  }}
                >
                  {#if item.icon}
                    <item.icon size={14} strokeWidth={1.75} />
                  {/if}

                  <span class="label">{item.label}</span>

                  {#if item.shortcut}
                    <span class="shortcut">{item.shortcut}</span>
                  {/if}
                </button>
              {/if}
            {/each}
          </div>
        {/if}
      </div>
    {/each}
  </nav>

  {#if historyScope}
    <div class="history-actions">
      <button
        disabled={!canUndoActive}
        onclick={undoActiveHistory}
        title="Отменить (Ctrl+Z)"
      >
        <Undo2 size={15} strokeWidth={1.8} />
      </button>

      <button
        disabled={!canRedoActive}
        onclick={redoActiveHistory}
        title="Повторить (Ctrl+Y)"
      >
        <Redo2 size={15} strokeWidth={1.8} />
      </button>
    </div>
  {/if}

  <!-- Переключатель визуального программирования -->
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

  <!-- Кнопки управления окном -->
  <div class="controls">
    <button onclick={() => appWindow.minimize()} title="Свернуть">
      <Minus size={14} strokeWidth={1.5} />
    </button>
    <button onclick={() => appWindow.toggleMaximize()} title={maximized ? 'Восстановить' : 'Развернуть'}>
      {#if maximized}
        <Copy size={11} strokeWidth={1.5} />
      {:else}
        <Square size={11} strokeWidth={1.5} />
      {/if}
    </button>
    <button class="close" onclick={() => appWindow.close()} title="Закрыть">
      <X size={14} strokeWidth={1.5} />
    </button>
  </div>
</header>

{#if projectActionError}
  <div class="project-error" role="alert">
    {projectActionError}
  </div>
{/if}

{#if openMenu}
  <button
    class="backdrop"
    type="button"
    aria-label="Закрыть меню"
    tabindex="-1"
    onclick={() => (openMenu = null)}
  ></button>
{/if}

<style>
  .titlebar {
    position: relative;
    z-index: 50;
    height: var(--titlebar-h);
    display: flex;
    align-items: center;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border-soft);
    flex-shrink: 0;
  }
  /* Фирменная градиентная линия под тайтлбаром */
  .titlebar::after {
    content: '';
    position: absolute;
    left: 0; right: 0; bottom: -1px;
    height: 1px;
    background: linear-gradient(90deg, transparent, var(--accent-glow), transparent);
    pointer-events: none;
  }

  .brand { display: flex; align-items: center; gap: 9px; padding: 0 14px 0 12px; }
  .logo {
    width: 22px; height: 22px;
    display: grid; place-items: center;
    background: var(--gradient-accent);
    color: #14100c;
    font-weight: 800; font-size: 12px;
    border-radius: 6px;
    box-shadow: 0 2px 12px var(--accent-glow);
  }
  .name { font-size: 12.5px; color: var(--text); letter-spacing: 0.25px; font-weight: 600; }

  .menubar { display: flex; height: 100%; }
  .menu { position: relative; display: flex; }
  .menu > button {
    height: 100%;
    padding: 0 12px;
    font-size: 12.5px;
    color: var(--text-dim);
  }
  .menu > button:hover { background: var(--bg-elevated); color: var(--text); }
  .menu > button.open {
    background: var(--bg-elevated);
    color: var(--text);
    box-shadow: inset 0 -2px 0 var(--accent);
  }

  /* Стеклянный дропдаун с анимацией */
  .dropdown {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    min-width: 252px;
    padding: 6px;
    background: var(--glass);
    backdrop-filter: blur(16px);
    border: 1px solid var(--glass-border);
    border-radius: var(--radius);
    box-shadow: var(--shadow);
    z-index: 60;
    animation: menuIn 0.14s ease;
  }
  @keyframes menuIn {
    from { opacity: 0; transform: translateY(-4px) scale(0.98); }
    to { opacity: 1; transform: none; }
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
  .item :global(svg) { color: var(--text-dim); transition: color 0.12s ease; }
  .item:hover { background: var(--accent-soft); }
  .item:hover :global(svg) { color: var(--accent); }
  .item.danger:hover { background: rgba(229, 72, 77, 0.12); color: #ffb4b0; }
  .item.danger:hover :global(svg) { color: var(--danger); }
  .item .label { flex: 1; }

  /* Шорткаты — кейкапы */
  .shortcut {
    font-size: 10px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    padding: 2px 6px;
    border: 1px solid var(--border-soft);
    border-radius: 4px;
    background: var(--bg-input);
  }
  .item:hover .shortcut { border-color: rgba(255, 122, 47, 0.25); color: var(--text-dim); }

  hr { border: none; border-top: 1px solid var(--border-soft); margin: 5px 6px; }

  /* Кнопка визуального режима: градиент когда активна */
  .visual-btn {
    width: 28px; height: 28px;
    margin-left: 6px;
    display: grid; place-items: center;
    border-radius: 7px;
    color: var(--text-dim);
    background: var(--bg-elevated);
    border: 1px solid var(--border-soft);
  }
  .visual-btn:hover { color: var(--text); border-color: var(--border); background: var(--bg-hover); }
  .visual-btn.active {
    color: #14100c;
    background: var(--gradient-accent);
    border-color: transparent;
    box-shadow: 0 2px 14px var(--accent-glow);
  }

  .spacer { flex: 1; height: 100%; }

  .controls { display: flex; height: 100%; }
  .controls button {
    width: 46px; height: 100%;
    display: grid; place-items: center;
    color: var(--text-dim);
  }
  .controls button:hover { background: var(--bg-elevated); color: var(--text); }
  .controls .close:hover { background: var(--danger); color: #fff; }

  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
  }

  .backdrop:hover {
    background: transparent;
  }

  .project-error {
    position: fixed;
    top: calc(var(--titlebar-h) + 8px);
    right: 12px;
    z-index: 80;
    max-width: min(460px, calc(100vw - 24px));
    padding: 10px 14px;
    border: 1px solid rgba(229, 72, 77, 0.3);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: #ffb4b0;
    box-shadow: var(--shadow);
    font-size: 12px;
  }

  .history-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    margin-left: 8px;
  }

  .history-actions button {
    display: grid;
    width: 28px;
    height: 28px;
    place-items: center;
    border-radius: 7px;
    color: var(--text-dim);
  }

  .history-actions button:hover:not(:disabled) {
    background: var(--bg-elevated);
    color: var(--text);
  }

  .history-actions button:disabled {
    cursor: not-allowed;
    opacity: 0.35;
  }
</style>