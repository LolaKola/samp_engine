
<script lang="ts">
    import SideBar from '$lib/components/SideBar.svelte';

    import {
        activeModule,
        editorMode
    } from '$lib/stores/app';

    import {
        WORKSPACE_MODULES
    } from '$lib/workspace/modules';

    let { children } = $props();

    // Активный модуль Workspace.
    let active = $derived($activeModule);

    // Текущий режим редактора.
    let mode = $derived($editorMode);

    // Находим описание и компонент активной панели.
    let activeDefinition = $derived(
        WORKSPACE_MODULES.find(
            (module) => module.id === active
        ) ?? WORKSPACE_MODULES[0]
    );

    // Дополнительная информация в статусной панели.
    let modeLabel = $derived(
        active === 'editor'
            ? mode === 'visual'
                ? 'VISUAL GRAPH'
                : mode === 'pawn'
                    ? 'PAWN EDITOR'
                    : 'CODE EDITOR'
            : null
    );
</script>

<div class="workspace-shell">
    <div class="workspace-body">
        <SideBar />

        <main
            class="workspace"
            aria-label={activeDefinition.label}
        >
            {#if activeDefinition}
                {@const ActivePanel = activeDefinition.panel}

                <ActivePanel />
            {:else}
                {@render children()}
            {/if}
        </main>
    </div>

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
    }

    .workspace-body {
        display: flex;

        flex: 1;

        min-width: 0;
        min-height: 0;

        overflow: hidden;
    }

    .workspace {
        display: flex;
        flex-direction: column;

        flex: 1;

        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background:
            radial-gradient(
                ellipse at 55% 0%,
                rgba(112, 169, 255, 0.018),
                transparent 50%
            ),
            var(--bg);
    }

    /* =========================================================================
       STATUS BAR
       ========================================================================= */

    .statusbar {
        display: flex;
        align-items: center;
        justify-content: space-between;

        flex: 0 0 var(--statusbar-h);

        min-width: 0;
        height: var(--statusbar-h);

        padding: 0 13px;

        background: #10161e;

        border-top: 1px solid var(--border-soft);

        color: var(--text-muted);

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
        color: var(--accent);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 0.8px;
    }

    .status-divider {
        width: 1px;
        height: 12px;

        flex-shrink: 0;

        background: var(--border);
    }

    .module-name {
        overflow: hidden;

        color: var(--text-dim);

        font-size: 10px;
        font-weight: 600;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .mode-chip {
        display: inline-flex;
        align-items: center;

        padding: 2px 6px;

        color: #9ebcff;

        background: rgba(112, 169, 255, 0.09);

        border: 1px solid rgba(112, 169, 255, 0.15);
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

    @media (max-width: 650px) {
        .statusbar {
            padding: 0 8px;
        }

        .mode-chip {
            display: none;
        }
    }
</style>