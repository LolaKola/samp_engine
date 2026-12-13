
<script lang="ts">
    import { onMount } from 'svelte';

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
        toggleProjectDock,
        toggleCompilerDock,

        setWorkspacePreset,

        setProjectDockWidth,
        setCompilerDockHeight,

        persistWorkspaceLayout,

        syncWorkspaceActiveModule,
        syncWorkspaceEditorMode,

        activateWorkspaceTab
    } from '$lib/stores/workspace-layout.svelte';

    import type {
        WorkspacePresetOption
    } from '$lib/stores/workspace-layout.svelte';

    // Workspace UI.
    import IconButton from '$lib/components/ui/IconButton.svelte';
    import WorkspaceTabBar from '$lib/components/workspace/WorkspaceTabBar.svelte';
    import HomeScreen from '$lib/components/workspace/HomeScreen.svelte';

    // Существующие панели приложения.
    import ProjectPanel from '$lib/components/panels/ProjectPanel.svelte';
    import CompilerPanel from '$lib/components/panels/CompilerPanel.svelte';

    // Иконки.
    import PanelLeftClose from '@lucide/svelte/icons/panel-left-close';
    import PanelLeftOpen from '@lucide/svelte/icons/panel-left-open';
    import FolderOpen from '@lucide/svelte/icons/folder-open';
    import Hammer from '@lucide/svelte/icons/hammer';

    // =========================================================================
    // TYPES
    // =========================================================================

    type ResizeOperation =
        | {
            kind: 'project';
            startX: number;
            startSize: number;
        }
        | {
            kind: 'compiler';
            startY: number;
            startSize: number;
        };

    // =========================================================================
    // REACTIVE APPLICATION STATE
    // =========================================================================

    let active = $derived($activeModule);

    let mode = $derived($editorMode);

    // Сначала определяем активный модуль.
    let activeDefinition = $derived(
        findWorkspaceModule(active)
    );

    let ModuleIcon = $derived(activeDefinition.icon);

    let ActivePanel = $derived(activeDefinition.panel);

    // Главный экран отображается, когда пользователь закрыл все вкладки.
    let isHomeScreen = $derived(
        workspaceLayoutState.openTabs.length === 0
    );

    // Заголовок Workspace учитывает состояние главного экрана.
    let workspaceTitle = $derived(
        isHomeScreen
            ? 'Главная'
            : activeDefinition.label
    );

    // =========================================================================
    // REACTIVE WORKSPACE LAYOUT
    // =========================================================================

    let sidebarVisible = $derived(
        workspaceLayoutState.sidebarVisible
    );

    let projectDockVisible = $derived(
        workspaceLayoutState.projectDockVisible
    );

    let compilerDockVisible = $derived(
        workspaceLayoutState.compilerDockVisible
    );

    let projectDockWidth = $derived(
        workspaceLayoutState.projectDockWidth
    );

    let compilerDockHeight = $derived(
        workspaceLayoutState.compilerDockHeight
    );

    let layoutPreset = $derived(
        workspaceLayoutState.layoutPreset
    );

    // На HomeScreen дополнительные панели редактора не отображаются.
    let showProjectDock = $derived(
        !isHomeScreen &&
        projectDockVisible &&
        active !== 'project'
    );

    let showCompilerDock = $derived(
        !isHomeScreen &&
        compilerDockVisible &&
        active !== 'compiler'
    );

    // =========================================================================
    // EDITOR MODE LABEL
    // =========================================================================

    let modeLabel = $derived(
        active === 'editor'
            ? mode === 'visual'
                ? 'VISUAL BLUEPRINT'
                : mode === 'pawn'
                    ? 'PAWN EDITOR'
                    : 'CODE EDITOR'
            : null
    );

    // =========================================================================
    // WORKSPACE RESIZING
    // =========================================================================

    let resizeOperation = $state<ResizeOperation | null>(null);

    /**
     * Начинает изменение ширины Project Explorer.
     */
    function startProjectResize(event: PointerEvent): void {
        if (event.button !== 0) {
            return;
        }

        event.preventDefault();

        resizeOperation = {
            kind: 'project',
            startX: event.clientX,
            startSize: projectDockWidth
        };
    }

    /**
     * Начинает изменение высоты Compiler Dock.
     */
    function startCompilerResize(event: PointerEvent): void {
        if (event.button !== 0) {
            return;
        }

        event.preventDefault();

        resizeOperation = {
            kind: 'compiler',
            startY: event.clientY,
            startSize: compilerDockHeight
        };
    }

    /**
     * Изменяет размер активной Dock-панели.
     *
     * Запись в localStorage откладывается до pointerup,
     * чтобы не создавать множество операций записи при перетаскивании.
     */
    function handleWorkspacePointerMove(event: PointerEvent): void {
        const operation = resizeOperation;

        if (!operation) {
            return;
        }

        if (operation.kind === 'project') {
            const delta = event.clientX - operation.startX;

            setProjectDockWidth(
                operation.startSize + delta,
                false
            );

            return;
        }

        const delta = operation.startY - event.clientY;

        setCompilerDockHeight(
            operation.startSize + delta,
            false
        );
    }

    /**
     * Завершает изменение размеров и сохраняет раскладку.
     */
    function handleWorkspacePointerUp(): void {
        if (!resizeOperation) {
            return;
        }

        resizeOperation = null;

        persistWorkspaceLayout();
    }

    /**
     * Позволяет менять размеры Dock-панелей с клавиатуры.
     */
    function handleProjectResizeKeydown(
        event: KeyboardEvent
    ): void {
        const step = event.shiftKey ? 40 : 12;

        if (event.key === 'ArrowLeft') {
            event.preventDefault();

            setProjectDockWidth(projectDockWidth - step);
        } else if (event.key === 'ArrowRight') {
            event.preventDefault();

            setProjectDockWidth(projectDockWidth + step);
        }
    }

    function handleCompilerResizeKeydown(
        event: KeyboardEvent
    ): void {
        const step = event.shiftKey ? 40 : 12;

        if (event.key === 'ArrowUp') {
            event.preventDefault();

            setCompilerDockHeight(compilerDockHeight + step);
        } else if (event.key === 'ArrowDown') {
            event.preventDefault();

            setCompilerDockHeight(compilerDockHeight - step);
        }
    }

    // =========================================================================
    // WORKSPACE SHORTCUTS
    // =========================================================================

    /**
     * Определяет, находится ли фокус в элементе ввода.
     *
     * Не перехватываем сочетания клавиш, когда пользователь
     * печатает код или редактирует текст.
     */
    function isTextEditingTarget(target: EventTarget | null): boolean {
        if (!(target instanceof HTMLElement)) {
            return false;
        }

        const tag = target.tagName;

        return (
            target.isContentEditable ||
            tag === 'INPUT' ||
            tag === 'TEXTAREA' ||
            tag === 'SELECT' ||
            target.closest('[role="textbox"]') !== null
        );
    }

    /**
     * Переключает активную вкладку.
     */
    function cycleWorkspaceTabs(direction: -1 | 1): void {
        const tabs = workspaceLayoutState.openTabs;

        if (tabs.length <= 1) {
            return;
        }

        const currentIndex = tabs.indexOf(active);

        const safeIndex = currentIndex >= 0
            ? currentIndex
            : 0;

        const nextIndex = (
            safeIndex + direction + tabs.length
        ) % tabs.length;

        activateWorkspaceTab(tabs[nextIndex]);
    }

    /**
     * Горячие клавиши Workspace:
     *
     * Ctrl+Tab        — следующая вкладка.
     * Ctrl+Shift+Tab  — предыдущая вкладка.
     * Ctrl+Shift+E    — Project Explorer.
     * Ctrl+Shift+M    — Compiler Dock.
     */
    function handleWorkspaceShortcut(
        event: KeyboardEvent
    ): void {
        if (
            !(event.ctrlKey || event.metaKey) ||
            event.altKey
        ) {
            return;
        }

        if (isTextEditingTarget(event.target)) {
            return;
        }

        const key = event.key.toLowerCase();

        // -------------------------------------------------------------
        // WORKSPACE TAB NAVIGATION
        // -------------------------------------------------------------

        if (key === 'tab') {
            event.preventDefault();

            cycleWorkspaceTabs(
                event.shiftKey ? -1 : 1
            );

            return;
        }

        if (!event.shiftKey) {
            return;
        }

        // -------------------------------------------------------------
        // PROJECT EXPLORER
        // -------------------------------------------------------------

        if (key === 'e') {
            event.preventDefault();

            toggleProjectDock();

            return;
        }

        // -------------------------------------------------------------
        // COMPILER DOCK
        // -------------------------------------------------------------

        if (key === 'm') {
            event.preventDefault();

            toggleCompilerDock();
        }
    }

    // =========================================================================
    // WORKSPACE INITIALIZATION
    // =========================================================================

    onMount(() => {
        initializeWorkspaceLayout();
    });

    // =========================================================================
    // STORE SYNCHRONIZATION
    // =========================================================================

    /**
     * Синхронизирует активный модуль с Workspace Tabs.
     *
     * При пустом списке вкладок ничего не добавляем:
     * иначе старое значение activeModule автоматически
     * откроет Editor после перехода на HomeScreen.
     */
    $effect(() => {
        if (
            !workspaceLayoutState.initialized ||
            workspaceLayoutState.openTabs.length === 0
        ) {
            return;
        }

        syncWorkspaceActiveModule(active);
    });

    /**
     * Сохраняем Pawn / Visual Editor Mode.
     */
    $effect(() => {
        if (!workspaceLayoutState.initialized) {
            return;
        }

        syncWorkspaceEditorMode(mode);
    });

    // =========================================================================
    // VIEW HELPERS
    // =========================================================================

    function selectPreset(value: string): void {
        const allowedPresets: WorkspacePresetOption[] = [
            'default',
            'blueprint',
            'assets',
            'focus'
        ];

        if (
            allowedPresets.includes(
                value as WorkspacePresetOption
            )
        ) {
            setWorkspacePreset(
                value as WorkspacePresetOption
            );
        }
    }

    // Возвращаем панели к стандартным размерам двойным щелчком.
    function resetProjectDockSize(): void {
        setProjectDockWidth(280);
    }

    function resetCompilerDockSize(): void {
        setCompilerDockHeight(250);
    }
</script>

<svelte:head>
    <title>{workspaceTitle} — Samp Engine</title>
</svelte:head>

<svelte:window
    onkeydown={handleWorkspaceShortcut}
    onpointermove={handleWorkspacePointerMove}
    onpointerup={handleWorkspacePointerUp}
    onpointercancel={handleWorkspacePointerUp}
/>

<!-- =======================================================================
     WORKSPACE PAGE
     ======================================================================= -->

<div
    class="workspace-page"
    class:resizing-project={resizeOperation?.kind === 'project'}
    class:resizing-compiler={resizeOperation?.kind === 'compiler'}
    style={`
        --project-dock-width: ${projectDockWidth}px;
        --compiler-dock-height: ${compilerDockHeight}px;
    `}
>
    <!-- =================================================================== -->
    <!-- WORKSPACE TOOLBAR                                                   -->
    <!-- =================================================================== -->

    <header class="workspace-toolbar">
        <div class="toolbar-left">
            <!-- --------------------------------------------------------- -->
            <!-- APPLICATION SIDEBAR                                       -->
            <!-- --------------------------------------------------------- -->

            <IconButton
                icon={sidebarVisible ? PanelLeftClose : PanelLeftOpen}
                label={sidebarVisible
                    ? 'Скрыть Sidebar'
                    : 'Показать Sidebar'}
                title="Основная навигация (Ctrl+B)"
                variant="default"
                size="md"
                pressed={sidebarVisible}
                expanded={sidebarVisible}
                controls="workspace-sidebar"
                onclick={toggleSidebar}
            />

            <span class="toolbar-divider"></span>

            <!-- --------------------------------------------------------- -->
            <!-- PROJECT DOCK                                              -->
            <!-- --------------------------------------------------------- -->

            <IconButton
                icon={FolderOpen}
                label={showProjectDock
                    ? 'Скрыть Project Explorer'
                    : 'Показать Project Explorer'}
                title="Project Explorer (Ctrl+Shift+E)"
                variant="default"
                size="md"
                pressed={showProjectDock}
                expanded={showProjectDock}
                controls="workspace-project-dock"
                disabled={active === 'project'}
                onclick={toggleProjectDock}
            />

            <!-- --------------------------------------------------------- -->
            <!-- COMPILER DOCK                                             -->
            <!-- --------------------------------------------------------- -->

            <IconButton
                icon={Hammer}
                label={showCompilerDock
                    ? 'Скрыть Compiler Dock'
                    : 'Показать Compiler Dock'}
                title="Compiler / Output (Ctrl+Shift+M)"
                variant="default"
                size="md"
                pressed={showCompilerDock}
                expanded={showCompilerDock}
                controls="workspace-compiler-dock"
                disabled={active === 'compiler'}
                onclick={toggleCompilerDock}
            />

            <span class="toolbar-divider"></span>

            <!-- --------------------------------------------------------- -->
            <!-- ACTIVE MODULE                                             -->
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

        <!-- ------------------------------------------------------------- -->
        <!-- WORKSPACE PRESETS                                             -->
        <!-- ------------------------------------------------------------- -->

        <div class="toolbar-right">
            {#if modeLabel}
                <span class="mode-indicator">
                    <span class="mode-indicator-dot"></span>
                    {modeLabel}
                </span>
            {/if}

            <label class="layout-selector">
                <span>LAYOUT</span>

                <select
                    value={layoutPreset}
                    aria-label="Раскладка Workspace"
                    onchange={(event) =>
                        selectPreset(event.currentTarget.value)}
                >
                    <option value="default">Default</option>
                    <option value="blueprint">Blueprint</option>
                    <option value="assets">Assets</option>
                    <option value="focus">Focus</option>
                    <option value="custom" disabled>
                        Custom
                    </option>
                </select>
            </label>
        </div>
    </header>

    <!-- =================================================================== -->
    <!-- WORKSPACE DOCK AREA                                                 -->
    <!-- =================================================================== -->

    <div class="workspace-docks">
        <!-- ============================================================= -->
        <!-- MAIN HORIZONTAL REGION                                        -->
        <!-- ============================================================= -->

        <div class="workspace-main-row">
            <!-- ========================================================= -->
            <!-- PROJECT EXPLORER                                          -->
            <!-- ========================================================= -->

            {#if showProjectDock}
                <aside
                    id="workspace-project-dock"
                    class="project-dock"
                    aria-label="Project Explorer"
                >
                    <ProjectPanel />
                </aside>

                <button
                    type="button"
                    class="dock-resizer vertical"
                    role="separator"
                    aria-label="Изменить ширину Project Explorer"
                    aria-orientation="vertical"
                    aria-valuemin={190}
                    aria-valuemax={420}
                    aria-valuenow={projectDockWidth}
                    tabindex="0"
                    title="Перетащите для изменения ширины. Двойной щелчок — сброс."
                    onpointerdown={startProjectResize}
                    ondblclick={resetProjectDockSize}
                    onkeydown={handleProjectResizeKeydown}
                >
                    <span></span>
                </button>
            {/if}

            <!-- ========================================================= -->
            <!-- CENTRAL EDITOR REGION                                     -->
            <!-- ========================================================= -->

            <section class="workspace-center">
                <!-- ----------------------------------------------------- -->
                <!-- DOCUMENT TABS                                         -->
                <!-- ----------------------------------------------------- -->

                <WorkspaceTabBar />

                <!-- ----------------------------------------------------- -->
                <!-- ACTIVE MODULE                                         -->
                <!-- ----------------------------------------------------- -->

                <main
                    class="workspace-panel"
                    aria-label={workspaceTitle}
                >
                {#if isHomeScreen}
                    <HomeScreen />
                {:else}
                    <ActivePanel />
                {/if}
                </main>
            </section>
        </div>

        <!-- ============================================================= -->
        <!-- COMPILER / OUTPUT DOCK                                        -->
        <!-- ============================================================= -->

        {#if showCompilerDock}
            <button
                type="button"
                class="dock-resizer horizontal"
                role="separator"
                aria-label="Изменить высоту Compiler Dock"
                aria-orientation="horizontal"
                aria-valuemin={150}
                aria-valuemax={430}
                aria-valuenow={compilerDockHeight}
                tabindex="0"
                title="Перетащите для изменения высоты. Двойной щелчок — сброс."
                onpointerdown={startCompilerResize}
                ondblclick={resetCompilerDockSize}
                onkeydown={handleCompilerResizeKeydown}
            >
                <span></span>
            </button>

            <section
                id="workspace-compiler-dock"
                class="compiler-dock"
                aria-label="Compiler and Output"
            >
                <CompilerPanel />
            </section>
        {/if}
    </div>
</div>

<style>
    /* =========================================================================
       WORKSPACE PAGE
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
        z-index: 20;

        display: flex;
        align-items: center;
        justify-content: space-between;

        flex: 0 0 45px;

        width: 100%;
        min-width: 0;
        height: 45px;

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
        gap: 8px;
        flex: 1;
    }

    .toolbar-right {
        gap: 12px;
        flex-shrink: 0;
    }

    .toolbar-divider {
        width: 1px;
        height: 19px;

        flex-shrink: 0;

        background: var(--border-color);

        margin: 0 2px;
    }

    /* =========================================================================
       BREADCRUMB
       ========================================================================= */

    .breadcrumb {
        display: flex;
        align-items: center;

        min-width: 0;

        gap: 8px;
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
       EDITOR MODE INDICATOR
       ========================================================================= */

    .mode-indicator {
        display: inline-flex;
        align-items: center;

        gap: 7px;

        padding: 5px 8px;

        color: var(--accent-secondary);

        background: var(--accent-soft);

        border: 1px solid var(--glass-border);
        border-radius: 6px;

        font-size: 8px;
        font-weight: 750;

        letter-spacing: 0.45px;
    }

    .mode-indicator-dot {
        width: 6px;
        height: 6px;

        background: var(--accent-primary);

        border-radius: 50%;

        box-shadow: 0 0 8px var(--accent-glow);
    }

    /* =========================================================================
       LAYOUT SELECTOR
       ========================================================================= */

    .layout-selector {
        display: flex;
        align-items: center;

        gap: 7px;
    }

    .layout-selector > span {
        color: var(--text-muted);

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.65px;
    }

    .layout-selector select {
        width: 116px;
        height: 29px;

        padding: 0 8px;

        color: var(--text-primary);
        background: var(--bg-tertiary);

        border: 1px solid var(--border-color);
        border-radius: 6px;

        font-size: 10px;
        font-weight: 600;
    }

    .layout-selector select:hover {
        border-color: var(--accent-primary);
    }

    /* =========================================================================
       DOCK LAYOUT
       ========================================================================= */

    .workspace-docks {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-primary);
    }

    .workspace-main-row {
        display: flex;

        flex: 1;

        width: 100%;
        min-width: 0;
        min-height: 0;

        overflow: hidden;
    }

    /* =========================================================================
       PROJECT EXPLORER DOCK
       ========================================================================= */

    .project-dock {
        display: flex;
        flex-direction: column;

        flex: 0 0 var(--project-dock-width);

        width: var(--project-dock-width);
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-secondary);

        border-right: 1px solid var(--border-color);

        animation: dock-enter-left 0.18s ease;
    }

    .project-dock :global(.panel-shell) {
        width: 100%;
        height: 100%;
        min-width: 0;
        min-height: 0;
    }

    .project-dock :global(.panel-shell > .head) {
        min-height: 55px;

        padding: 9px 12px;

        gap: 9px;
    }

    .project-dock :global(.panel-shell > .head .icon-box) {
        width: 29px;
        height: 29px;

        border-radius: 7px;
    }

    .project-dock :global(.panel-shell > .head .titles h2) {
        font-size: 12px;
    }

    .project-dock :global(.panel-shell > .head .titles p) {
        font-size: 10px;
    }

    .project-dock :global(.panel-shell > .body) {
        min-height: 0;

        padding: 9px;

        gap: 9px;
    }

    /* =========================================================================
       RESIZE HANDLES
       ========================================================================= */

    .dock-resizer {
        position: relative;

        z-index: 10;

        display: flex;
        align-items: center;
        justify-content: center;

        flex-shrink: 0;

        padding: 0;
        border: 0;
        appearance: none;
        font: inherit;

        background: transparent;

        transition: background 0.15s ease;

        touch-action: none;
        user-select: none;
    }

    .dock-resizer:hover,
    .dock-resizer:focus-visible {
        background: var(--accent-soft);
        outline: none;
    }

    .dock-resizer span {
        display: block;

        background: var(--border-strong);

        border-radius: 999px;

        transition:
            background 0.15s ease,
            box-shadow 0.15s ease;
    }

    .dock-resizer:hover span,
    .dock-resizer:focus-visible span {
        background: var(--accent-primary);

        box-shadow: 0 0 7px var(--accent-glow);
    }

    .dock-resizer.vertical {
        width: 5px;

        flex: 0 0 5px;

        cursor: col-resize;
    }

    .dock-resizer.vertical span {
        width: 2px;
        height: 36px;
    }

    .dock-resizer.horizontal {
        width: 100%;
        height: 5px;

        flex: 0 0 5px;

        cursor: row-resize;
    }

    .dock-resizer.horizontal span {
        width: 36px;
        height: 2px;
    }

    .workspace-page.resizing-project,
    .workspace-page.resizing-project * {
        cursor: col-resize !important;
        user-select: none !important;
    }

    .workspace-page.resizing-compiler,
    .workspace-page.resizing-compiler * {
        cursor: row-resize !important;
        user-select: none !important;
    }

    /* =========================================================================
       CENTRAL WORKSPACE
       ========================================================================= */

    .workspace-center {
        display: flex;
        flex-direction: column;

        flex: 1;

        width: 0;
        min-width: 0;
        min-height: 0;

        overflow: hidden;

        background: var(--bg-primary);
    }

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
       COMPILER DOCK
       ========================================================================= */

    .compiler-dock {
        display: flex;
        flex-direction: column;

        flex: 0 0 var(--compiler-dock-height);

        width: 100%;
        height: var(--compiler-dock-height);

        min-width: 0;
        min-height: 150px;
        max-height: 52%;

        overflow: hidden;

        background: var(--bg-secondary);

        border-top: 1px solid var(--border-color);

        animation: dock-enter-bottom 0.18s ease;
    }

    .compiler-dock :global(.panel-shell) {
        width: 100%;
        height: 100%;

        min-width: 0;
        min-height: 0;
    }

    .compiler-dock :global(.panel-shell > .body) {
        min-height: 0;

        overflow: auto;
    }

    /* =========================================================================
       DOCK ANIMATIONS
       ========================================================================= */

    @keyframes dock-enter-left {
        from {
            opacity: 0;
            transform: translateX(-8px);
        }

        to {
            opacity: 1;
            transform: translateX(0);
        }
    }

    @keyframes dock-enter-bottom {
        from {
            opacity: 0;
            transform: translateY(8px);
        }

        to {
            opacity: 1;
            transform: translateY(0);
        }
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 1050px) {
        .project-dock {
            flex-basis: min(
                var(--project-dock-width),
                32vw
            );

            width: min(
                var(--project-dock-width),
                32vw
            );
        }

        .breadcrumb-root {
            display: none;
        }
    }

    @media (max-width: 760px) {
        .project-dock {
            flex-basis: min(
                var(--project-dock-width),
                42vw
            );

            width: min(
                var(--project-dock-width),
                42vw
            );
        }

        .toolbar-right {
            gap: 6px;
        }

        .mode-indicator {
            display: none;
        }

        .layout-selector > span {
            display: none;
        }
    }

    @media (max-width: 520px) {
        .workspace-toolbar {
            gap: 5px;
            padding: 0 6px;
        }

        .toolbar-left {
            gap: 5px;
        }

        .toolbar-divider {
            margin: 0;
        }

        .breadcrumb-separator {
            display: none;
        }

        .layout-selector select {
            width: 92px;
        }

        .project-dock {
            flex-basis: 210px;
            width: 210px;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .project-dock,
        .compiler-dock {
            animation: none;
        }

        .dock-resizer,
        .dock-resizer span {
            transition-duration: 0.01ms;
        }
    }
</style>
