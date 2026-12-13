
<script lang="ts">
    import { onMount } from 'svelte';

    import SideBar from '$lib/components/SideBar.svelte';

    import {
        activeModule,
        editorMode
    } from '$lib/stores/app';

    import {
        findWorkspaceModule
    } from '$lib/workspace/modules';

    import {
        workspaceLayoutState,
        initializeWorkspaceLayout,
        toggleSidebar
    } from '$lib/stores/workspace-layout.svelte';

    let { children } = $props();

    // =========================================================================
    // REACTIVE STATE
    // =========================================================================

    let sidebarVisible = $derived(
        workspaceLayoutState.sidebarVisible
    );

    let active = $derived($activeModule);

    let mode = $derived($editorMode);

    let activeDefinition = $derived(
        findWorkspaceModule(active)
    );

    // Название текущего режима редактора.
    let modeLabel = $derived(
        active === 'editor'
            ? mode === 'visual'
                ? 'VISUAL GRAPH'
                : mode === 'pawn'
                    ? 'PAWN EDITOR'
                    : 'CODE EDITOR'
            : null
    );

    // =========================================================================
    // KEYBOARD SHORTCUTS
    // =========================================================================

    /**
     * Ctrl+B / Cmd+B — показать или скрыть Sidebar.
     *
     * Не перехватываем сочетание, если пользователь вводит текст
     * в input, textarea или contenteditable.
     */
    function handleWorkspaceShortcut(event: KeyboardEvent): void {
        const key = event.key.toLowerCase();

        if (
            !(event.ctrlKey || event.metaKey) ||
            event.altKey ||
            event.shiftKey ||
            key !== 'b'
        ) {
            return;
        }

        const target = event.target;

        if (target instanceof HTMLElement) {
            const tagName = target.tagName;

            const isTextEditing =
                target.isContentEditable ||
                tagName === 'INPUT' ||
                tagName === 'TEXTAREA' ||
                tagName === 'SELECT' ||
                target.closest('[role="textbox"]') !== null;

            if (isTextEditing) {
                return;
            }
        }

        event.preventDefault();

        toggleSidebar();
    }

    // =========================================================================
    // INITIALIZATION
    // =========================================================================

    onMount(() => {
        // Восстанавливаем последнее расположение Sidebar.
        initializeWorkspaceLayout();
    });
</script>

<svelte:window onkeydown={handleWorkspaceShortcut} />

<!-- =======================================================================
     WORKSPACE SHELL
     ======================================================================= -->

<div class="workspace-shell">
    <div class="workspace-body">
        <!-- ============================================================= -->
        <!-- SIDEBAR                                                       -->
        <!-- ============================================================= -->

        <div
            id="workspace-sidebar"
            class="sidebar-viewport"
            class:collapsed={!sidebarVisible}
            aria-hidden={!sidebarVisible}
            inert={!sidebarVisible}
        >
            <SideBar />
        </div>

        <!-- ============================================================= -->
        <!-- PAGE CONTENT                                                  -->
        <!-- ============================================================= -->

        <div class="workspace-content">
            {@render children()}
        </div>
    </div>

    <!-- ================================================================= -->
    <!-- STATUS BAR                                                        -->
    <!-- ================================================================= -->

    <footer
        class="statusbar"
        role="status"
        aria-live="polite"
    >
        <div class="status-left">
            <span class="product-tag">
                SAMP ENGINE
            </span>

            <span class="status-divider"></span>

            <span class="module-name">
                {activeDefinition.label}
            </span>

            {#if modeLabel}
                <span class="mode-chip">
                    {modeLabel}
                </span>
            {/if}
        </div>

        <div class="status-right">
            <span class="status-dot"></span>

            <span class="status-text">
                Готов
            </span>
        </div>
    </footer>
</div>

<style>
    /* =========================================================================
       WORKSPACE SHELL
       ========================================================================= */

    .workspace-shell {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-primary);
    }

    .workspace-body {
        display: flex;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;
    }

    /* =========================================================================
       SIDEBAR VIEWPORT
       ========================================================================= */

    .sidebar-viewport {
        position: relative;
        z-index: 5;

        flex: 0 0 var(--sidebar-w);

        width: var(--sidebar-w);
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        opacity: 1;
        transform: translateX(0);

        transition:
            flex-basis 0.24s cubic-bezier(0.2, 0.7, 0.2, 1),
            width 0.24s cubic-bezier(0.2, 0.7, 0.2, 1),
            opacity 0.17s ease,
            transform 0.24s cubic-bezier(0.2, 0.7, 0.2, 1);
    }

    /* Sidebar полностью убирается из рабочей области. */
    .sidebar-viewport.collapsed {
        flex-basis: 0;

        width: 0;

        opacity: 0;
        transform: translateX(-12px);

        pointer-events: none;
    }

    /* Навигационная панель занимает всю доступную высоту. */
    .sidebar-viewport :global(.sidebar) {
        height: 100%;
    }

    /* =========================================================================
       PAGE HOST
       ========================================================================= */

    .workspace-content {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 0;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-primary);
    }

    /* =========================================================================
       STATUS BAR
       ========================================================================= */

    .statusbar {
        display: flex;
        align-items: center;
        justify-content: space-between;

        flex: 0 0 var(--statusbar-h);

        width: 100%;
        min-width: 0;
        height: var(--statusbar-h);

        padding: 0 13px;

        background: var(--bg-secondary);

        border-top: 1px solid var(--border-color);

        color: var(--text-secondary);

        font-size: 10px;
    }

    .status-left,
    .status-right {
        display: flex;
        align-items: center;

        gap: 10px;

        min-width: 0;
    }

    .product-tag {
        color: var(--accent-primary);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 0.8px;
    }

    .status-divider {
        width: 1px;
        height: 12px;

        flex-shrink: 0;

        background: var(--border-color);
    }

    .module-name {
        overflow: hidden;

        color: var(--text-secondary);

        font-size: 10px;
        font-weight: 600;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .mode-chip {
        display: inline-flex;
        align-items: center;

        padding: 2px 6px;

        color: var(--accent-secondary);

        background: var(--accent-soft);

        border: 1px solid var(--glass-border);
        border-radius: 4px;

        font-size: 8px;
        font-weight: 750;

        letter-spacing: 0.5px;
    }

    .status-right {
        gap: 7px;

        flex-shrink: 0;
    }

    .status-dot {
        width: 6px;
        height: 6px;

        background: var(--success);

        border-radius: 50%;

        box-shadow: 0 0 9px rgba(69, 214, 160, 0.42);
    }

    .status-text {
        color: var(--text-muted);

        font-size: 10px;
        font-weight: 550;
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 900px) {
        .workspace-body {
            --sidebar-w: 190px;
        }
    }

    @media (max-width: 650px) {
        .statusbar {
            padding: 0 8px;
        }

        .mode-chip {
            display: none;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .sidebar-viewport,
        .sidebar-viewport.collapsed {
            transition-duration: 0.01ms;
        }
    }
</style>