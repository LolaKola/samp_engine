
<script lang="ts">
    import {
        activeModule,
        editorMode
    } from '$lib/stores/app';

    import {
        findWorkspaceModule
    } from '$lib/workspace/modules';

    import {
        workspaceLayoutState,
        toggleSidebar
    } from '$lib/stores/workspace-layout.svelte';

    import PanelLeftClose from '@lucide/svelte/icons/panel-left-close';
    import PanelLeftOpen from '@lucide/svelte/icons/panel-left-open';
    import IconButton from '$lib/components/ui/IconButton.svelte';

    // =========================================================================
    // REACTIVE STATE
    // =========================================================================

    let active = $derived($activeModule);

    let mode = $derived($editorMode);

    let sidebarVisible = $derived(
        workspaceLayoutState.sidebarVisible
    );

    // Активный модуль берётся из единого реестра.
    let activeDefinition = $derived(
        findWorkspaceModule(active)
    );

    // Динамические компоненты вычисляются через Runes.
    // Это позволяет не использовать {@const} внутри обычных HTML-элементов.
    let ModuleIcon = $derived(activeDefinition.icon);
    let ActivePanel = $derived(activeDefinition.panel);

    // =========================================================================
    // EDITOR MODE
    // =========================================================================

    let modeLabel = $derived(
        active === 'editor'
            ? mode === 'visual'
                ? 'Visual Blueprint'
                : mode === 'pawn'
                    ? 'Pawn Editor'
                    : 'Code Editor'
            : null
    );
</script>

<svelte:head>
    <title>{activeDefinition.label} — Samp Engine</title>
</svelte:head>

<!-- =======================================================================
     WORKSPACE PAGE
     ======================================================================= -->

<div class="workspace-page">
    <!-- =================================================================== -->
    <!-- WORKSPACE TOOLBAR                                                   -->
    <!-- =================================================================== -->

    <header class="workspace-toolbar">
        <div class="toolbar-left">
            <!-- --------------------------------------------------------- -->
            <!-- SIDEBAR TOGGLE                                             -->
            <!-- --------------------------------------------------------- -->

            <IconButton
                icon={sidebarVisible ? PanelLeftClose : PanelLeftOpen}
                label={sidebarVisible
                    ? 'Скрыть боковую панель'
                    : 'Показать боковую панель'}
                title={sidebarVisible
                    ? 'Скрыть Sidebar (Ctrl+B)'
                    : 'Показать Sidebar (Ctrl+B)'}
                variant="default"
                size="md"
                pressed={sidebarVisible}
                expanded={sidebarVisible}
                controls="workspace-sidebar"
                onclick={toggleSidebar}
            />

            <span class="toolbar-divider"></span>

            <!-- --------------------------------------------------------- -->
            <!-- BREADCRUMB                                                -->
            <!-- --------------------------------------------------------- -->

            <div class="breadcrumb">
                <span class="breadcrumb-root">
                    WORKSPACE
                </span>

                <span class="breadcrumb-separator">
                    /
                </span>

                <span class="module-icon">
                    <ModuleIcon
                        size={16}
                        strokeWidth={1.9}
                    />
                </span>

                <h1>
                    {activeDefinition.label}
                </h1>
            </div>
        </div>

        <div class="toolbar-right">
            {#if modeLabel}
                <span class="mode-indicator">
                    <span class="mode-indicator-dot"></span>

                    {modeLabel}
                </span>
            {/if}

            <span class="shortcut-hint">
                <kbd>Ctrl</kbd>
                <kbd>B</kbd>
                <span>Sidebar</span>
            </span>
        </div>
    </header>

    <!-- =================================================================== -->
    <!-- ACTIVE MODULE                                                       -->
    <!-- =================================================================== -->

    <main
        class="workspace-panel"
        aria-label={activeDefinition.label}
    >

        <ActivePanel />
    </main>
</div>

<style>
    /* =========================================================================
       PAGE LAYOUT
       ========================================================================= */

    .workspace-page {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-primary);
    }

    /* =========================================================================
       TOOLBAR
       ========================================================================= */

    .workspace-toolbar {
        position: relative;
        z-index: 10;

        display: flex;
        align-items: center;
        justify-content: space-between;

        flex: 0 0 46px;

        width: 100%;
        min-width: 0;
        height: 46px;

        gap: 12px;

        padding: 0 12px;

        background:
            linear-gradient(
                110deg,
                var(--bg-secondary),
                var(--bg-primary)
            );

        border-bottom: 1px solid var(--border-color);
    }

    .toolbar-left,
    .toolbar-right {
        display: flex;
        align-items: center;

        min-width: 0;
    }

    .toolbar-left {
        gap: 11px;
        flex: 1;
    }

    .toolbar-right {
        gap: 13px;
        flex-shrink: 0;
    }

    /* =========================================================================
       SIDEBAR TOGGLE
       ========================================================================= */

    .toolbar-divider {
        width: 1px;
        height: 20px;

        flex-shrink: 0;

        background: var(--border-color);
    }

    /* =========================================================================
       BREADCRUMB
       ========================================================================= */

    .breadcrumb {
        display: flex;
        align-items: center;

        min-width: 0;

        gap: 9px;
    }

    .breadcrumb-root {
        color: var(--text-muted);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 0.9px;
    }

    .breadcrumb-separator {
        color: var(--text-disabled);

        font-size: 13px;
    }

    .module-icon {
        display: grid;
        place-items: center;

        width: 25px;
        height: 25px;

        flex-shrink: 0;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border: 1px solid var(--glass-border);
        border-radius: 6px;
    }

    .breadcrumb h1 {
        overflow: hidden;

        color: var(--text-primary);

        font-size: 12px;
        font-weight: 700;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* =========================================================================
       EDITOR MODE
       ========================================================================= */

    .mode-indicator {
        display: inline-flex;
        align-items: center;

        gap: 7px;

        padding: 5px 9px;

        color: var(--accent-secondary);

        background: var(--accent-soft);

        border: 1px solid var(--glass-border);
        border-radius: 6px;

        font-size: 9px;
        font-weight: 700;
    }

    .mode-indicator-dot {
        width: 6px;
        height: 6px;

        background: var(--accent-primary);

        border-radius: 50%;

        box-shadow: 0 0 8px var(--accent-glow);
    }

    /* =========================================================================
       SHORTCUT HINT
       ========================================================================= */

    .shortcut-hint {
        display: inline-flex;
        align-items: center;

        gap: 4px;

        color: var(--text-muted);

        font-size: 9px;
    }

    .shortcut-hint kbd {
        display: inline-grid;
        place-items: center;

        min-width: 19px;
        height: 18px;

        padding: 0 4px;

        color: var(--text-secondary);

        background: var(--bg-tertiary);

        border: 1px solid var(--border-color);
        border-radius: 4px;

        font-family: var(--font-mono);
        font-size: 9px;
    }

    .shortcut-hint span {
        margin-left: 3px;
    }

    /* =========================================================================
       MODULE VIEWPORT
       ========================================================================= */

    .workspace-panel {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background:
            radial-gradient(
                ellipse at 55% 0%,
                color-mix(
                    in srgb,
                    var(--accent-primary) 3%,
                    transparent
                ),
                transparent 52%
            ),
            var(--bg-primary);
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 850px) {
        .workspace-toolbar {
            padding: 0 9px;
        }

        .toolbar-right {
            gap: 7px;
        }
    }

    @media (max-width: 650px) {
        .breadcrumb-root,
        .breadcrumb-separator,
        .shortcut-hint {
            display: none;
        }

        .toolbar-right {
            margin-left: auto;
        }

        .mode-indicator {
            font-size: 8px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .sidebar-toggle {
            transition-duration: 0.01ms;
        }
    }
</style>
