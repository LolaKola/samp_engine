
<script lang="ts">
    import { onMount } from 'svelte';

    import SideBar from '$lib/components/SideBar.svelte';
    import BackgroundJobStatus from '$lib/features/background-jobs/BackgroundJobStatus.svelte';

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
        toggleSidebar,
        setSidebarWidth,
        persistWorkspaceLayout,
        SIDEBAR_COMPACT_THRESHOLD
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

    let isHomeScreen = $derived(
        workspaceLayoutState.openTabs.length === 0
    );

    let workspaceTitle = $derived(
        isHomeScreen
            ? 'Главная'
            : activeDefinition.label
    );

    // Название текущего режима редактора.
    let modeLabel = $derived(
        !isHomeScreen && active === 'editor'
            ? mode === 'visual'
                ? 'VISUAL GRAPH'
                : mode === 'pawn'
                    ? 'PAWN EDITOR'
                    : 'CODE EDITOR'
            : null
    );

    // ============================================================================
    // SIDEBAR RESIZING
    // ============================================================================

    type SidebarResizeState = {
        startX: number;
        startWidth: number;
    };

    let sidebarResize = $state<SidebarResizeState | null>(null);

    let sidebarWidth = $derived(
        workspaceLayoutState.sidebarWidth
    );

    let sidebarCompact = $derived(
        sidebarWidth <= SIDEBAR_COMPACT_THRESHOLD
    );

    let sidebarResizing = $derived(
        sidebarResize !== null
    );

    /**
     * Начинает горизонтальное изменение ширины Sidebar.
     *
     * Pointer Capture позволяет продолжить изменение размера,
     * даже если курсор мыши покинул область ручки.
     */
    function startSidebarResize(event: PointerEvent): void {
        if (event.button !== 0) {
            return;
        }

        event.preventDefault();

        const target = event.currentTarget;

        if (target instanceof HTMLElement) {
            target.setPointerCapture(event.pointerId);
        }

        sidebarResize = {
            startX: event.clientX,
            startWidth: sidebarWidth
        };
    }

    /**
     * Обновляет ширину во время перетаскивания.
     *
     * Сохранение localStorage здесь отключено:
     * оно выполняется только при отпускании мыши.
     */
    function handleSidebarPointerMove(event: PointerEvent): void {
        const operation = sidebarResize;

        if (!operation) {
            return;
        }

        const delta = event.clientX - operation.startX;

        setSidebarWidth(
            operation.startWidth + delta,
            false
        );
    }

    /**
     * Завершает изменение ширины Sidebar.
     */
    function finishSidebarResize(): void {
        if (!sidebarResize) {
            return;
        }

        sidebarResize = null;

        persistWorkspaceLayout();
    }

    /**
     * Изменение ширины с клавиатуры.
     *
     * Влево — уменьшить.
     * Вправо — увеличить.
     * Shift — более крупный шаг.
     */
    function handleSidebarResizeKeydown(event: KeyboardEvent): void {
        const step = event.shiftKey ? 40 : 12;

        if (event.key === 'ArrowLeft') {
            event.preventDefault();

            setSidebarWidth(sidebarWidth - step);
        } else if (event.key === 'ArrowRight') {
            event.preventDefault();

            setSidebarWidth(sidebarWidth + step);
        }
    }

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

<svelte:window
    onkeydown={handleWorkspaceShortcut}
    onpointermove={handleSidebarPointerMove}
    onpointerup={finishSidebarResize}
    onpointercancel={finishSidebarResize}
/>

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
            class:compact={sidebarCompact}
            class:resizing={sidebarResizing}
            style={`--sidebar-size: ${sidebarWidth}px`}
            aria-hidden={!sidebarVisible}
            inert={!sidebarVisible}
        >
            <SideBar />

            {#if sidebarVisible}
                <!-- Ручка горизонтального изменения ширины Sidebar. -->
                <button
                    type="button"
                    class="sidebar-resizer"
                    role="separator"
                    aria-label="Изменить ширину Sidebar"
                    aria-orientation="vertical"
                    aria-valuemin={68}
                    aria-valuemax={420}
                    aria-valuenow={Math.round(sidebarWidth)}
                    aria-valuetext={`${Math.round(sidebarWidth)} пикселей`}
                    tabindex="0"
                    onpointerdown={startSidebarResize}
                    onkeydown={handleSidebarResizeKeydown}
                ></button>
            {/if}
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
                {workspaceTitle}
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

            <BackgroundJobStatus />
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

        flex: 0 0 var(--sidebar-size);

        width: var(--sidebar-size);
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        opacity: 1;
        transform: translateX(0);

        transition:
            flex-basis 0.22s cubic-bezier(0.2, 0.7, 0.2, 1),
            width 0.22s cubic-bezier(0.2, 0.7, 0.2, 1),
            opacity 0.17s ease,
            transform 0.22s cubic-bezier(0.2, 0.7, 0.2, 1);
    }

    /* При перетаскивании убираем анимацию, чтобы Sidebar не отставал от мыши. */
    .sidebar-viewport.resizing {
        transition: none;
    }

    /* Полностью скрытый Sidebar. */
    .sidebar-viewport.collapsed {
        flex-basis: 0;
        width: 0;

        opacity: 0;
        transform: translateX(-12px);

        pointer-events: none;
    }

    /* Внутренняя навигация растягивается на всю высоту и ширину контейнера. */
    .sidebar-viewport :global(.sidebar) {
        width: 100%;
        height: 100%;
    }

    /* =========================================================================
    SIDEBAR RESIZE HANDLE
    ========================================================================= */

    .sidebar-resizer {
        position: absolute;
        z-index: 20;

        top: 0;
        right: 0;
        bottom: 0;

        width: 6px;

        padding: 0;
        border: 0;
        appearance: none;
        background: transparent;

        cursor: col-resize;
        touch-action: none;
        user-select: none;
    }

    .sidebar-resizer::after {
        position: absolute;

        top: 0;
        bottom: 0;
        left: 2px;

        width: 2px;

        content: '';

        background: var(--accent-primary);

        opacity: 0;

        transition: opacity 0.15s ease;
    }

    .sidebar-resizer:hover::after,
    .sidebar-viewport.resizing .sidebar-resizer::after,
    .sidebar-resizer:focus-visible::after {
        opacity: 0.8;
    }

    .sidebar-resizer:focus-visible {
        outline: none;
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