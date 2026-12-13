
<script lang="ts">
    import { activeModule } from '$lib/stores/app';
    import House from '@lucide/svelte/icons/house';

    import {
        workspaceLayoutState,
        activateWorkspaceTab,
        closeWorkspaceTab,
        reorderWorkspaceTabs
    } from '$lib/stores/workspace-layout.svelte';

    import { findWorkspaceModule } from '$lib/workspace/modules';

    import X from '@lucide/svelte/icons/x';

    import type { ModuleId } from '$lib/stores/app';

    // =========================================================================
    // REACTIVE STATE
    // =========================================================================

    let active = $derived($activeModule);

    let draggedTab = $state<ModuleId | null>(null);

    // =========================================================================
    // TAB ACTIVATION
    // =========================================================================

    function selectTab(id: ModuleId): void {
        activateWorkspaceTab(id);
    }

    /**
     * Закрывает вкладку.
     *
     * Если закрыта последняя вкладка, openTabs становится пустым.
     * Workspace автоматически показывает HomeScreen.
     *
     * Переходов на StartScreen или другие маршруты нет.
     */
    function closeTab(event: MouseEvent, id: ModuleId): void {
        event.stopPropagation();

        closeWorkspaceTab(id);
    }

    // =========================================================================
    // DRAG AND DROP
    // =========================================================================

    function handleDragStart(
        event: DragEvent,
        id: ModuleId
    ): void {
        draggedTab = id;

        if (event.dataTransfer) {
            event.dataTransfer.effectAllowed = 'move';

            event.dataTransfer.setData(
                'application/x-samp-workspace-tab',
                id
            );
        }
    }

    function handleDragOver(event: DragEvent): void {
        if (!draggedTab) {
            return;
        }

        event.preventDefault();

        if (event.dataTransfer) {
            event.dataTransfer.dropEffect = 'move';
        }
    }

    function handleDrop(
        event: DragEvent,
        targetId: ModuleId
    ): void {
        event.preventDefault();

        const sourceId = draggedTab;

        if (!sourceId || sourceId === targetId) {
            draggedTab = null;
            return;
        }

        reorderWorkspaceTabs(
            sourceId,
            targetId
        );

        draggedTab = null;
    }

    function handleDragEnd(): void {
        draggedTab = null;
    }
</script>

<!-- =======================================================================
     WORKSPACE DOCUMENT TABS
     ======================================================================= -->

<div
    class="workspace-tabbar"
    role="tablist"
    aria-label="Открытые вкладки Workspace"
>
    <div class="tabs-scroll">
        {#if workspaceLayoutState.openTabs.length === 0}
            <div class="home-indicator">
                <House size={14} strokeWidth={1.8} />

                <span>Главная</span>
            </div>
        {/if}

        {#each workspaceLayoutState.openTabs as tabId (tabId)}
            {@const module = findWorkspaceModule(tabId)}
            {@const ModuleIcon = module.icon}

            <div
                class="tab-item"
                class:active={active === tabId}
                class:dragging={draggedTab === tabId}
                ondragover={handleDragOver}
                ondrop={(event) => handleDrop(event, tabId)}
                role="presentation"
            >
                <button
                    type="button"
                    class="tab-main"
                    role="tab"
                    aria-selected={active === tabId}
                    tabindex={active === tabId ? 0 : -1}
                    draggable="true"
                    title={module.label}
                    onclick={() => selectTab(tabId)}
                    ondragstart={(event) => handleDragStart(event, tabId)}
                    ondragend={handleDragEnd}
                >
                    <ModuleIcon
                        size={14}
                        strokeWidth={1.8}
                    />

                    <span class="tab-title">
                        {module.label}
                    </span>
                </button>

                <button
                    type="button"
                    class="tab-close"
                    aria-label={`Закрыть ${module.label}`}
                    title={`Закрыть ${module.label}`}
                    onclick={(event) => closeTab(event, tabId)}
                >
                    <X size={12} strokeWidth={2} />
                </button>
            </div>
        {/each}
    </div>

    <div class="tabbar-spacer"></div>

    <div class="tabbar-meta">
        <span class="tab-count">
            {workspaceLayoutState.openTabs.length}
        </span>

        <span>
            {workspaceLayoutState.openTabs.length === 0 ? 'HOME' : 'OPEN'}
        </span>
    </div>
</div>

<style>
    /* =========================================================================
       TAB BAR
       ========================================================================= */

    .workspace-tabbar {
        display: flex;
        align-items: stretch;

        flex: 0 0 37px;

        width: 100%;
        min-width: 0;
        height: 37px;

        overflow: hidden;

        background: var(--bg-secondary);

        border-bottom: 1px solid var(--border-color);
    }

    .tabs-scroll {
        display: flex;
        align-items: stretch;

        min-width: 0;

        overflow-x: auto;
        overflow-y: hidden;

        scrollbar-width: none;
    }

    .tabs-scroll::-webkit-scrollbar {
        display: none;
    }

    /* =========================================================================
       TAB ITEM
       ========================================================================= */

    .tab-item {
        position: relative;

        display: flex;
        align-items: center;

        flex: 0 0 auto;

        min-width: 112px;
        max-width: 210px;
        height: 100%;

        background: transparent;

        border-right: 1px solid var(--border-soft);

        transition:
            background 0.16s ease,
            opacity 0.16s ease;
    }

    .tab-item:hover {
        background: var(--bg-hover);
    }

    .tab-item.active {
        background: var(--bg-primary);
    }

    .tab-item.active::before {
        position: absolute;

        top: 0;
        left: 0;
        right: 0;

        height: 2px;

        content: '';

        background: var(--gradient-accent);

        box-shadow: 0 1px 9px var(--accent-glow);
    }

    .tab-item.dragging {
        opacity: 0.38;
    }

    /* =========================================================================
       TAB BUTTON
       ========================================================================= */

    .tab-main {
        display: flex;
        align-items: center;

        flex: 1;

        min-width: 0;
        height: 100%;

        gap: 8px;

        padding: 0 8px 0 11px;

        color: var(--text-muted);

        background: transparent;

        text-align: left;

        cursor: grab;
    }

    .tab-main:active {
        cursor: grabbing;
    }

    .tab-item.active .tab-main {
        color: var(--text-primary);
    }

    .tab-main :global(svg) {
        flex-shrink: 0;
        color: var(--text-muted);
    }

    .tab-item.active .tab-main :global(svg) {
        color: var(--accent-primary);
    }

    .tab-title {
        overflow: hidden;

        font-size: 11px;
        font-weight: 550;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* =========================================================================
       CLOSE BUTTON
       ========================================================================= */

    .tab-close {
        display: grid;
        place-items: center;

        width: 23px;
        height: 23px;

        margin-right: 5px;

        flex-shrink: 0;

        color: var(--text-muted);

        background: transparent;

        border: 1px solid transparent;
        border-radius: 5px;

        opacity: 0;

        transition:
            opacity 0.14s ease,
            background 0.14s ease,
            color 0.14s ease;
    }

    .tab-item:hover .tab-close,
    .tab-item.active .tab-close {
        opacity: 1;
    }

    .tab-close:hover:not(:disabled) {
        color: var(--danger);

        background: var(--danger-soft);

        border-color: rgba(239, 98, 104, 0.2);
    }

    .tab-close:disabled {
        opacity: 0;
        cursor: not-allowed;
    }

    /* =========================================================================
       TAB BAR META
       ========================================================================= */

    .tabbar-spacer {
        flex: 1;
        min-width: 8px;
    }

    .tabbar-meta {
        display: flex;
        align-items: center;

        gap: 5px;

        padding: 0 11px;

        color: var(--text-muted);

        font-size: 8px;
        font-weight: 750;

        letter-spacing: 0.55px;

        border-left: 1px solid var(--border-soft);
    }

    .tab-count {
        display: grid;
        place-items: center;

        min-width: 17px;
        height: 17px;

        padding: 0 4px;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border-radius: 5px;

        font-size: 9px;
        font-weight: 800;
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 650px) {
        .tabbar-meta {
            display: none;
        }

        .tab-item {
            min-width: 100px;
            max-width: 155px;
        }

        .tab-close {
            opacity: 1;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .tab-item,
        .tab-close {
            transition-duration: 0.01ms;
        }
    }

    /* =========================================================================
    HOME INDICATOR
    ========================================================================= */

    .home-indicator {
        position: relative;

        display: flex;
        align-items: center;

        gap: 8px;

        flex: 0 0 auto;

        min-width: 115px;
        height: 100%;

        padding: 0 13px;

        color: var(--text-primary);

        background: var(--bg-primary);

        border-right: 1px solid var(--border-soft);

        font-size: 11px;
        font-weight: 600;
    }

    .home-indicator::before {
        position: absolute;

        top: 0;
        left: 0;
        right: 0;

        height: 2px;

        content: '';

        background: var(--gradient-accent);

        box-shadow: 0 1px 9px var(--accent-glow);
    }

    .home-indicator :global(svg) {
        flex-shrink: 0;

        color: var(--accent-primary);
    }

</style>
