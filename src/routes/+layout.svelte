<script lang="ts">
  import { onMount } from 'svelte';

  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';

  import {
    flushProjectForApplicationExit,
    restoreActiveProject
  } from '$lib/stores/project';

  import TitleBar from '$lib/components/TitleBar.svelte';
  import Splash from '$lib/components/Splash.svelte';

  let { children } = $props();

  let loading = $state(true);
  let shutdownInProgress = $state(false);

  // Восстановление проекта должно завершиться до сохранения при выходе.
  let startupRestorePromise: Promise<unknown> = Promise.resolve();

  /**
   * Выполняет полный shutdown frontend перед закрытием приложения.
   *
   * При ошибке отменяет разрешение Backend и оставляет приложение
   * открытым, чтобы пользователь мог исправить проблему и повторить выход.
   */
  async function handleApplicationClose(): Promise<void> {
    if (shutdownInProgress) {
      return;
    }

    shutdownInProgress = true;

    try {
      // Не допускаем сохранения пустого состояния во время восстановления.
      await startupRestorePromise;

      // Сохраняем Visual Graph и все изменённые Pawn-документы.
      await flushProjectForApplicationExit();

      // Rust остановит SA-MP Server и Vulkan Renderer,
      // после чего разрешит окончательно закрыть окно.
      await invoke<void>('confirm_application_close');
    } catch (error) {
      const message = error instanceof Error
        ? error.message
        : String(error);

      console.error(
        'Не удалось безопасно завершить Samp Engine:',
        error
      );

      // Backend должен снова разрешить обработку следующей попытки выхода.
      try {
        await invoke<void>('cancel_application_close');
      } catch (cancelError) {
        console.error(
          'Не удалось отменить запрос завершения:',
          cancelError
        );
      }

      shutdownInProgress = false;

      window.alert(
        'Samp Engine не удалось закрыть безопасно.\n\n' +
        'Изменения проекта не были полностью сохранены.\n\n' +
        message
      );
    }
  }

  onMount(() => {
    let disposed = false;
    let unlistenClose: (() => void) | undefined;

    // Сначала запускаем восстановление активного проекта.
    startupRestorePromise = restoreActiveProject().catch((error) => {
      console.error(
        'Не удалось восстановить активный проект:',
        error
      );

      // Не блокируем запуск приложения, если проект не восстановился.
      return null;
    });

    // Регистрируем обработчик запроса завершения приложения.
    listen<void>(
      'application-close-requested',
      () => {
        void handleApplicationClose();
      }
    )
      .then(async (unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }

        unlistenClose = unlisten;

        // Проверяем, не поступил ли запрос до регистрации listener.
        try {
          const pending = await invoke<boolean>(
            'is_application_close_requested'
          );

          if (pending && !disposed) {
            void handleApplicationClose();
          }
        } catch (error) {
          console.error(
            'Не удалось проверить запрос завершения приложения:',
            error
          );
        }
      })
      .catch((error) => {
        console.error(
          'Не удалось зарегистрировать обработчик закрытия приложения:',
          error
        );
      });

    return () => {
      disposed = true;
      unlistenClose?.();
    };
  });
</script>

{#if loading}
  <Splash onDone={() => (loading = false)} />
{:else}
  <div class="shell">
    <TitleBar />
    {@render children()}
  </div>
{/if}

{#if shutdownInProgress}
  <div
    class="shutdown-overlay"
    role="status"
    aria-live="polite"
  >
    <div class="shutdown-card">
      <div class="shutdown-spinner"></div>

      <strong>Сохранение перед завершением</strong>

      <span>
        Сохраняем Visual Graph и открытые Pawn-файлы.
      </span>

      <span class="shutdown-hint">
        Не закрывайте приложение.
      </span>
    </div>
  </div>
{/if}

<style>
  :global(:root) {
    /* === Палитра 2.0: глубже фон, чище границы === */
    --bg: #0a0c10;
    --bg-panel: #10131a;
    --bg-elevated: #171b24;
    --bg-hover: #1f2531;
    --bg-input: #12151d;
    --border: #262c38;
    --border-soft: #1b202a;
    --text: #eceef3;
    --text-dim: #98a0ae;
    --text-muted: #5f6875;

    /* Фирменный оранжевый градиент */
    --accent: #ff7a2f;
    --accent-hover: #ff8f4d;
    --accent-dim: #c45a1f;
    --accent-2: #ffb347;
    --accent-soft: rgba(255, 122, 47, 0.13);
    --accent-glow: rgba(255, 122, 47, 0.25);
    --gradient-accent: linear-gradient(135deg, #ff7a2f 0%, #ff9a4a 100%);

    --success: #3dd68c;
    --warning: #f5a524;
    --danger: #e5484d;
    --info: #5b9cff;

    /* Стекло для плавающих панелей (пригодится для оверлеев вьюпорта) */
    --glass: rgba(16, 19, 26, 0.78);
    --glass-border: rgba(255, 255, 255, 0.06);

    --titlebar-h: 38px;
    --sidebar-w: 200px;
    --statusbar-h: 28px;
    --radius-sm: 6px;
    --radius: 9px;
    --radius-lg: 14px;
    --shadow: 0 12px 40px rgba(0, 0, 0, 0.55);
    --shadow-sm: 0 4px 16px rgba(0, 0, 0, 0.35);
    --ring: 0 0 0 3px var(--accent-soft);

    color-scheme: dark;
    font-family: 'Segoe UI', system-ui, -apple-system, BlinkMacSystemFont, sans-serif;
    font-size: 13.5px;
    line-height: 1.45;
    -webkit-font-smoothing: antialiased;
  }

  :global(*) { box-sizing: border-box; margin: 0; padding: 0; }
  :global(html), :global(body) { height: 100%; overflow: hidden; }
  :global(body) { background: var(--bg); color: var(--text); user-select: none; }

  /* Выделение текста — фирменный акцент */
  :global(::selection) { background: var(--accent-glow); color: #fff; }

  :global(button) {
    font: inherit; color: inherit; background: none; border: none; cursor: pointer;
    transition: background 0.14s ease, color 0.14s ease, border-color 0.14s ease,
                box-shadow 0.14s ease, transform 0.14s ease, filter 0.14s ease;
  }
  :global(button:focus-visible) { outline: none; box-shadow: var(--ring); }

  :global(input), :global(textarea), :global(select) {
    font: inherit; color: inherit; background: var(--bg-input);
    border: 1px solid var(--border); border-radius: var(--radius-sm); outline: none;
    transition: border-color 0.14s ease, box-shadow 0.14s ease;
  }
  :global(input:focus), :global(textarea:focus), :global(select:focus) {
    border-color: var(--accent); box-shadow: var(--ring);
  }

  /* Тонкие скроллбары с подсветкой при наведении */
  :global(::-webkit-scrollbar) { width: 8px; height: 8px; }
  :global(::-webkit-scrollbar-thumb) {
    background: #2a3140; border-radius: 4px;
    border: 2px solid transparent; background-clip: padding-box;
  }
  :global(::-webkit-scrollbar-thumb:hover) {
    background: #3a4356; border: 2px solid transparent; background-clip: padding-box;
  }
  :global(::-webkit-scrollbar-track) { background: transparent; }
  :global(::-webkit-scrollbar-corner) { background: transparent; }

  /* === Утилиты-заготовки для будущих панелей === */
  :global(.glass-panel) {
    background: var(--glass);
    backdrop-filter: blur(14px);
    border: 1px solid var(--glass-border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-sm);
  }
  :global(.chip) {
    display: inline-flex; align-items: center; gap: 6px;
    padding: 3px 10px; border-radius: 999px;
    font-size: 11px; font-weight: 600;
    background: var(--accent-soft); color: var(--accent);
    border: 1px solid rgba(255, 122, 47, 0.25);
  }
  :global(.btn-primary) {
    background: var(--gradient-accent); color: #14100c; font-weight: 600;
    border-radius: var(--radius); padding: 9px 16px;
    box-shadow: 0 4px 18px var(--accent-glow);
  }
  :global(.btn-primary:hover) { filter: brightness(1.08); transform: translateY(-1px); }

  .shell {
    height: 100vh; display: flex; flex-direction: column;
    background: var(--bg); animation: fadeIn 0.25s ease;
  }

  /* ------------------------------------------------------------------------
     SAFE APPLICATION SHUTDOWN
     ------------------------------------------------------------------------ */

  .shutdown-overlay {
    position: fixed;
    inset: 0;
    z-index: 9999;

    display: grid;
    place-items: center;

    padding: 24px;

    background: rgba(5, 7, 11, 0.78);
    backdrop-filter: blur(7px);
  }

  .shutdown-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;

    width: min(390px, 100%);
    padding: 28px 24px;

    border: 1px solid var(--border);
    border-radius: var(--radius-lg);

    background: var(--bg-panel);
    box-shadow: var(--shadow);
    text-align: center;
  }

  .shutdown-card strong {
    color: var(--text);
    font-size: 15px;
    font-weight: 600;
  }

  .shutdown-card > span {
    color: var(--text-dim);
    font-size: 12px;
  }

  .shutdown-card .shutdown-hint {
    color: var(--text-muted);
    font-size: 10px;
  }

  .shutdown-spinner {
    width: 30px;
    height: 30px;

    border: 3px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;

    animation: shutdown-spin 0.8s linear infinite;
  }

  @keyframes shutdown-spin {
    to {
      transform: rotate(360deg);
    }
  }

  @keyframes fadeIn { from { opacity: 0; } to { opacity: 1; } }
</style>