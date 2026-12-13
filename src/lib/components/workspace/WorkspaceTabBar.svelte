
<script lang="ts">
    import { activeModule } from '$lib/stores/app';
    import House from '@lucide/svelte/icons/house';

    import {
        workspaceLayoutState,
        activateWorkspaceTab,
        closeWorkspaceTab,
        closeOtherWorkspaceTabs,
        closeWorkspaceTabsToRight,
        closeAllWorkspaceTabs,
        toggleWorkspaceTabPinned,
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


    // =====================================================================
    // TAB CONTEXT MENU
    // =====================================================================

    type WorkspaceTabContextMenu = {
        tabId: ModuleId;
        x: number;
        y: number;
    };

    let contextMenu = $state<WorkspaceTabContextMenu | null>(null);

    // =========================================================================
    // TAB ACTIVATION
    // =========================================================================

    function selectTab(id: ModuleId): void {
        activateWorkspaceTab(id);
    }

    /**
     * Закрывает выбранную вкладку.
     *
     * Store самостоятельно активирует соседнюю вкладку
     * или показывает HomeScreen после закрытия последней.
     */
    function closeTab(event: MouseEvent, id: ModuleId): void {
        event.stopPropagation();
        closeWorkspaceTab(id);
    }

    // =========================================================================
    // KEYBOARD SHORTCUTS
    // =========================================================================

    /**
     * Переключает активную вкладку относительно текущей.
     *
     * Направление:
     *  1 — следующая вкладка.
     * -1 — предыдущая вкладка.
     *
     * При достижении края списка переключение продолжается
     * с противоположной стороны.
     */
    function cycleWorkspaceTab(direction: 1 | -1): void {
        const tabs = workspaceLayoutState.openTabs;

        if (tabs.length < 2) {
            return;
        }

        const currentIndex = tabs.indexOf(active);

        // Если активная вкладка не найдена, начинаем с первой.
        if (currentIndex < 0) {
            const firstTab = tabs[0];

            if (firstTab) {
                activateWorkspaceTab(firstTab);
            }

            return;
        }

        const nextIndex =
            (currentIndex + direction + tabs.length) % tabs.length;

        const nextTab = tabs[nextIndex];

        if (nextTab) {
            activateWorkspaceTab(nextTab);
        }
    }

    /**
     * Обрабатывает глобальные сочетания клавиш Workspace.
     *
     * Ctrl / Cmd + W       — закрыть активную вкладку.
     * Ctrl / Cmd + Tab     — следующая вкладка.
     * Ctrl / Cmd + Shift
     * + Tab                — предыдущая вкладка.
     * Ctrl / Cmd + 1...9   — вкладка по номеру.
     */
    function handleWorkspaceTabKeydown(event: KeyboardEvent): void {
        // Закрываем контекстное меню клавишей Escape.
        if (contextMenu && event.code === 'Escape') {
            event.preventDefault();
            event.stopPropagation();
            contextMenu = null;
            return;
        }

        if (
            event.defaultPrevented ||
            event.altKey ||
            event.isComposing
        ) {
            return;
        }

        // Поддерживаем Ctrl на Windows/Linux и Cmd на macOS.
        if (!event.ctrlKey && !event.metaKey) {
            return;
        }

        const tabs = workspaceLayoutState.openTabs;

        // Ctrl+W — закрыть активную вкладку.
        // event.code не зависит от русской или английской раскладки.
        if (event.code === 'KeyW') {
            if (event.repeat || tabs.length === 0) {
                return;
            }

            event.preventDefault();

            const activeTab = tabs.includes(active)
                ? active
                : workspaceLayoutState.activeTab;

            if (tabs.includes(activeTab)) {
                closeWorkspaceTab(activeTab);
            }

            return;
        }

        // Ctrl+Tab — следующая вкладка.
        // Ctrl+Shift+Tab — предыдущая вкладка.
        if (event.code === 'Tab') {
            if (tabs.length < 2) {
                return;
            }

            event.preventDefault();

            cycleWorkspaceTab(event.shiftKey ? -1 : 1);
            return;
        }

        // Ctrl+1 ... Ctrl+9 — переключение на вкладку по позиции.
        // Поддерживаем как верхний цифровой ряд, так и NumPad.
        const digitMatch = /^(?:Digit|Numpad)([1-9])$/.exec(
            event.code
        );

        if (digitMatch) {
            const index = Number(digitMatch[1]) - 1;
            const targetTab = tabs[index];

            if (!targetTab) {
                return;
            }

            event.preventDefault();
            activateWorkspaceTab(targetTab);
        }
    }

    // =========================================================================
    // TAB CONTEXT MENU
    // =========================================================================

    /**
     * Открывает контекстное меню возле курсора.
     *
     * Координаты ограничиваются размерами экрана,
     * чтобы меню не выходило за пределы окна.
     */
    function openTabContextMenu(
        event: MouseEvent,
        id: ModuleId
    ): void {
        event.preventDefault();
        event.stopPropagation();

        const menuWidth = 232;
        const menuHeight = 234;

        let x = event.clientX;
        let y = event.clientY;

        // Поддерживаем открытие меню клавишами Shift+F10.
        if (x === 0 && y === 0) {
            const target = event.currentTarget;

            if (target instanceof HTMLElement) {
                const rect = target.getBoundingClientRect();

                x = rect.left;
                y = rect.bottom;
            }
        }

        const maxX = Math.max(
            8,
            window.innerWidth - menuWidth - 8
        );

        const maxY = Math.max(
            8,
            window.innerHeight - menuHeight - 8
        );

        contextMenu = {
            tabId: id,
            x: Math.min(Math.max(8, x), maxX),
            y: Math.min(Math.max(8, y), maxY)
        };
    }

    /**
     * Закрывает контекстное меню.
     */
    function closeTabContextMenu(): void {
        contextMenu = null;
    }

    /**
     * Закрывает вкладку из контекстного меню.
     */
    function closeContextMenuTab(): void {
        const tabId = contextMenu?.tabId;

        contextMenu = null;

        if (tabId) {
            closeWorkspaceTab(tabId);
        }
    }

    /**
     * Оставляет только выбранную вкладку.
     */
    function closeContextMenuOtherTabs(): void {
        const tabId = contextMenu?.tabId;

        contextMenu = null;

        if (tabId) {
            closeOtherWorkspaceTabs(tabId);
        }
    }

    /**
     * Закрывает вкладки правее выбранной.
     */
    function closeContextMenuTabsToRight(): void {
        const tabId = contextMenu?.tabId;

        contextMenu = null;

        if (tabId) {
            closeWorkspaceTabsToRight(tabId);
        }
    }

    /**
     * Переключает закрепление выбранной вкладки.
     */
    function toggleContextMenuPin(): void {
        const tabId = contextMenu?.tabId;

        contextMenu = null;

        if (tabId) {
            toggleWorkspaceTabPinned(tabId);
        }
    }

    /**
     * Закрывает все вкладки и возвращает центральную область на HomeScreen.
     */
    function closeContextMenuAllTabs(): void {
        contextMenu = null;

        closeAllWorkspaceTabs();
    }

    /**
     * Закрывает меню при щелчке за его пределами.
     */
    function handleWorkspaceWindowClick(event: MouseEvent): void {
        if (!contextMenu) {
            return;
        }

        const target = event.target;

        if (
            target instanceof Element &&
            target.closest('.tab-context-menu')
        ) {
            return;
        }

        closeTabContextMenu();
    }

    // =========================================================================
    // DRAG AND DROP
    // =========================================================================

    /**
     * Начинает перетаскивание вкладки.
     */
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

    /**
     * Разрешает перемещение вкладки над другой вкладкой.
     */
    function handleDragOver(event: DragEvent): void {
        if (!draggedTab) {
            return;
        }

        event.preventDefault();

        if (event.dataTransfer) {
            event.dataTransfer.dropEffect = 'move';
        }
    }

    /**
     * Перемещает вкладку на позицию целевой вкладки.
     */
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

        reorderWorkspaceTabs(sourceId, targetId);

        draggedTab = null;
    }

    /**
     * Сбрасывает состояние перетаскивания.
     */
    function handleDragEnd(): void {
        draggedTab = null;
    }
</script>

<svelte:window
    onkeydown={handleWorkspaceTabKeydown}
    onclick={handleWorkspaceWindowClick}
/>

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
                class:pinned={workspaceLayoutState.pinnedTabs.includes(tabId)}
                oncontextmenu={(event) => openTabContextMenu(event, tabId)}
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

                <!-- Название текущего модуля всегда отображается рядом с иконкой. -->
                <span class="tab-title">
                    {module.label}
                </span>

                {#if workspaceLayoutState.pinnedTabs.includes(tabId)}
                    <span
                        class="tab-pin-indicator"
                        title="Закреплённая вкладка"
                        aria-label="Закреплённая вкладка"
                    ></span>
                {/if}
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

        {#if workspaceLayoutState.openTabs.length > 0}
            <span
                class="tab-shortcuts"
                title="Ctrl+Tab — следующая вкладка · Ctrl+W — закрыть вкладку"
            >
                CTRL + TAB
            </span>
        {/if}
    </div>


    {#if contextMenu}
        <div
            class="tab-context-menu"
            role="menu"
            aria-label="Действия с вкладкой"
            style={`left: ${contextMenu.x}px; top: ${contextMenu.y}px;`}
        >
            <div class="tab-context-menu-title">
                {findWorkspaceModule(contextMenu.tabId).label}
            </div>

            <button
                type="button"
                role="menuitem"
                class="tab-context-menu-item"
                onclick={toggleContextMenuPin}
            >
                {#if workspaceLayoutState.pinnedTabs.includes(contextMenu.tabId)}
                    Открепить вкладку
                {:else}
                    Закрепить вкладку
                {/if}
            </button>

            <div class="tab-context-menu-separator" role="separator"></div>

            <button
                type="button"
                role="menuitem"
                class="tab-context-menu-item"
                onclick={closeContextMenuTab}
            >
                Закрыть вкладку
            </button>

            <button
                type="button"
                role="menuitem"
                class="tab-context-menu-item"
                disabled={workspaceLayoutState.openTabs.length <= 1}
                onclick={closeContextMenuOtherTabs}
            >
                Закрыть остальные вкладки
            </button>

            <button
                type="button"
                role="menuitem"
                class="tab-context-menu-item"
                disabled={
                    workspaceLayoutState.openTabs.indexOf(contextMenu.tabId) >=
                    workspaceLayoutState.openTabs.length - 1
                }
                onclick={closeContextMenuTabsToRight}
            >
                Закрыть вкладки справа
            </button>

            <div class="tab-context-menu-separator" role="separator"></div>

            <button
                type="button"
                role="menuitem"
                class="tab-context-menu-item danger"
                onclick={closeContextMenuAllTabs}
            >
                Закрыть все вкладки
            </button>
        </div>
    {/if}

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
       PINNED TABS
       ========================================================================= */

    .tab-item.pinned {
        border-right-color: var(--accent-soft);
    }

    .tab-pin-indicator {
        flex: 0 0 6px;

        width: 6px;
        height: 6px;

        margin: 0 7px;

        background: var(--accent-primary);

        border-radius: 50%;

        box-shadow: 0 0 7px var(--accent-glow);
    }

    .tab-title {
        flex: 1;
        min-width: 0;
    }

    /* =========================================================================
       TAB CONTEXT MENU
       ========================================================================= */

    .tab-context-menu {
        position: fixed;
        z-index: 10000;

        display: flex;
        flex-direction: column;

        width: 232px;
        padding: 6px;

        gap: 3px;

        color: var(--text-primary);

        background: var(--bg-primary);

        border: 1px solid var(--border-color);
        border-radius: 9px;

        box-shadow:
            0 14px 36px rgba(0, 0, 0, 0.32),
            0 2px 8px rgba(0, 0, 0, 0.16);

        backdrop-filter: blur(16px);
    }

    .tab-context-menu-title {
        overflow: hidden;

        padding: 7px 9px 9px;

        color: var(--text-muted);

        border-bottom: 1px solid var(--border-soft);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 0.55px;
        text-overflow: ellipsis;
        text-transform: uppercase;
        white-space: nowrap;
    }

    .tab-context-menu-item {
        display: flex;
        align-items: center;

        width: 100%;
        min-height: 31px;

        padding: 0 10px;

        color: var(--text-primary);

        background: transparent;

        border: 1px solid transparent;
        border-radius: 6px;

        font-size: 11px;
        font-weight: 550;

        text-align: left;

        cursor: pointer;

        transition:
            background 0.14s ease,
            color 0.14s ease;
    }

    .tab-context-menu-item:hover:not(:disabled) {
        background: var(--bg-hover);
    }

    .tab-context-menu-item:focus-visible {
        outline: 1px solid var(--accent-primary);
        outline-offset: -1px;
    }

    .tab-context-menu-item:disabled {
        color: var(--text-muted);
        opacity: 0.38;
        cursor: not-allowed;
    }

    .tab-context-menu-item.danger {
        color: var(--danger);
    }

    .tab-context-menu-item.danger:hover:not(:disabled) {
        background: var(--danger-soft);
    }

    .tab-context-menu-separator {
        width: 100%;
        height: 1px;

        margin: 3px 0;

        background: var(--border-soft);
    }

    /* =========================================================================
       PINNED TABS
       ========================================================================= */

    .tab-item.pinned {
        border-right-color: var(--accent-soft);
    }

    .tab-pin-indicator {
        flex: 0 0 6px;

        width: 6px;
        height: 6px;

        margin: 0 7px;

        background: var(--accent-primary);

        border-radius: 50%;

        box-shadow: 0 0 7px var(--accent-glow);
    }

    .tab-title {
        flex: 1;
        min-width: 0;
    }

    /* =========================================================================
       TAB CONTEXT MENU
       ========================================================================= */

    .tab-context-menu {
        position: fixed;
        z-index: 10000;

        display: flex;
        flex-direction: column;

        width: 232px;
        padding: 6px;

        gap: 3px;

        color: var(--text-primary);

        background: var(--bg-primary);

        border: 1px solid var(--border-color);
        border-radius: 9px;

        box-shadow:
            0 14px 36px rgba(0, 0, 0, 0.32),
            0 2px 8px rgba(0, 0, 0, 0.16);

        backdrop-filter: blur(16px);
    }

    .tab-context-menu-title {
        overflow: hidden;

        padding: 7px 9px 9px;

        color: var(--text-muted);

        border-bottom: 1px solid var(--border-soft);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 0.55px;
        text-overflow: ellipsis;
        text-transform: uppercase;
        white-space: nowrap;
    }

    .tab-context-menu-item {
        display: flex;
        align-items: center;

        width: 100%;
        min-height: 31px;

        padding: 0 10px;

        color: var(--text-primary);

        background: transparent;

        border: 1px solid transparent;
        border-radius: 6px;

        font-size: 11px;
        font-weight: 550;

        text-align: left;

        cursor: pointer;

        transition:
            background 0.14s ease,
            color 0.14s ease;
    }

    .tab-context-menu-item:hover:not(:disabled) {
        background: var(--bg-hover);
    }

    .tab-context-menu-item:focus-visible {
        outline: 1px solid var(--accent-primary);
        outline-offset: -1px;
    }

    .tab-context-menu-item:disabled {
        color: var(--text-muted);
        opacity: 0.38;
        cursor: not-allowed;
    }

    .tab-context-menu-item.danger {
        color: var(--danger);
    }

    .tab-context-menu-item.danger:hover:not(:disabled) {
        background: var(--danger-soft);
    }

    .tab-context-menu-separator {
        width: 100%;
        height: 1px;

        margin: 3px 0;

        background: var(--border-soft);
    }


    /* =========================================================================
    KEYBOARD SHORTCUT HINT
    ========================================================================= */

    .tab-shortcuts {
        display: inline-flex;
        align-items: center;

        margin-left: 7px;
        padding-left: 9px;

        color: var(--text-disabled);

        border-left: 1px solid var(--border-soft);

        font-size: 8px;
        font-weight: 700;

        letter-spacing: 0.35px;
        white-space: nowrap;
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
