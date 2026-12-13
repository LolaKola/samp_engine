
<script lang="ts">
    import '../app.css';
    import { get } from 'svelte/store';

    import {
        workspaceLayoutState,
        initializeWorkspaceLayout
    } from '$lib/stores/workspace-layout.svelte';

    import { initializeTheme } from '$lib/stores/theme.store.svelte';

    import { onMount } from 'svelte';
    import { goto } from '$app/navigation';

    import { invoke } from '@tauri-apps/api/core';
    import { listen } from '@tauri-apps/api/event';

    import {
        flushProjectForApplicationExit,
        restoreActiveProject,
        projectRecovery
    } from '$lib/stores/project';

    import TitleBar from '$lib/components/TitleBar.svelte';
    import Splash from '$lib/components/Splash.svelte';

    let { children } = $props();

    let loading = $state(true);
    let shutdownInProgress = $state(false);

    // Обещание восстановления проекта сохраняем,
    // чтобы shutdown не начался раньше завершения восстановления.
    let startupRestorePromise: Promise<unknown> = Promise.resolve();

    // =========================================================================
    // SAFE APPLICATION SHUTDOWN
    // =========================================================================

    async function handleApplicationClose(): Promise<void> {
        if (shutdownInProgress) {
            return;
        }

        shutdownInProgress = true;

        try {
            // Дожидаемся восстановления активного проекта.
            await startupRestorePromise;

            // Сохраняем Visual Graph и изменённые Pawn-документы.
            await flushProjectForApplicationExit();

            // Rust остановит SA-MP Server и Vulkan Renderer.
            await invoke<void>('confirm_application_close');
        } catch (error) {
            const message = error instanceof Error
                ? error.message
                : String(error);

            console.error(
                'Не удалось безопасно завершить Samp Engine:',
                error
            );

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

    // =========================================================================
    // APPLICATION INITIALIZATION
    // =========================================================================

    onMount(() => {
        // Применяем сохранённую тему до восстановления Workspace.
        initializeTheme();

        // Восстанавливаем вкладки и пользовательскую раскладку.
        // Это необходимо выполнить до выбора стартового маршрута.
        initializeWorkspaceLayout();
        
        let disposed = false;

        let unlistenClose: (() => void) | undefined;

        // Восстанавливаем последний активный проект.
        startupRestorePromise = restoreActiveProject()
            .then(async (info) => {
                // =============================================================
                // RESTORE LAST WORKSPACE SESSION
                // =============================================================

                // В Workspace возвращаемся только тогда, когда пользователь
                // действительно оставил открытые вкладки в предыдущем сеансе.
                const hasSavedTabs =
                    workspaceLayoutState.openTabs.length > 0;

                // Если предыдущий проект недоступен, StartScreen должен
                // показать пользователю возможность восстановления.
                const hasProjectRecoveryError =
                    get(projectRecovery) !== null;

                if (
                    hasSavedTabs &&
                    !hasProjectRecoveryError &&
                    !disposed
                ) {
                    await goto('/workspace');
                }

                return info;
            })
            .catch((error) => {
                console.error(
                    'Не удалось выполнить восстановление проекта:',
                    error
                );

                return null;
            });

        // Подписываемся на запрос завершения приложения.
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

                // Проверяем запрос, который мог поступить до регистрации.
                try {
                    const pending = await invoke<boolean>(
                        'is_application_close_requested'
                    );

                    if (pending && !disposed) {
                        void handleApplicationClose();
                    }
                } catch (error) {
                    console.error(
                        'Не удалось проверить запрос завершения:',
                        error
                    );
                }
            })
            .catch((error) => {
                console.error(
                    'Не удалось зарегистрировать обработчик закрытия:',
                    error
                );
            });

        return () => {
            disposed = true;

            unlistenClose?.();
        };
    });
</script>

<!-- =======================================================================
     APPLICATION SHELL
     ======================================================================= -->

{#if loading}
    <Splash onDone={() => (loading = false)} />
{:else}
    <div class="shell">
        <TitleBar />

        {@render children()}
    </div>
{/if}

<!-- =======================================================================
     SHUTDOWN OVERLAY
     ======================================================================= -->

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
    /* =========================================================================
       APPLICATION SHELL
       ========================================================================= */

    .shell {
        display: flex;
        flex-direction: column;

        width: 100%;
        height: 100vh;
        height: 100dvh;

        overflow: hidden;

        background:
            radial-gradient(
                ellipse at 50% -25%,
                rgba(242, 138, 69, 0.045),
                transparent 58%
            ),
            var(--bg);

        animation: shell-enter 0.22s ease;
    }

    @keyframes shell-enter {
        from {
            opacity: 0;
        }

        to {
            opacity: 1;
        }
    }

    /* =========================================================================
       SAFE SHUTDOWN
       ========================================================================= */

    .shutdown-overlay {
        position: fixed;
        inset: 0;

        z-index: 9999;

        display: grid;
        place-items: center;

        padding: 24px;

        background: rgba(5, 8, 12, 0.8);

        backdrop-filter: blur(9px);
        -webkit-backdrop-filter: blur(9px);
    }

    .shutdown-card {
        display: flex;
        flex-direction: column;
        align-items: center;

        gap: 12px;

        width: min(390px, 100%);

        padding: 30px 26px;

        background:
            linear-gradient(
                145deg,
                var(--bg-elevated),
                var(--bg-panel)
            );

        border: 1px solid var(--border);
        border-radius: var(--radius-lg);

        box-shadow: var(--shadow);

        text-align: center;
    }

    .shutdown-card strong {
        color: var(--text);

        font-size: 15px;
        font-weight: 650;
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
        width: 32px;
        height: 32px;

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

    @media (prefers-reduced-motion: reduce) {
        .shell {
            animation: none;
        }

        .shutdown-spinner {
            animation-duration: 2s;
        }
    }
</style>
