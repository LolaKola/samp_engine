<script lang="ts">
    import { open } from '@tauri-apps/plugin-dialog';

    import {
        createProject,
        openProject,
        projectInfo,
        recentProjects,
        projectRecovery,
        restoreActiveProject,
        forgetLastActiveProject,
        sortRecent,
        clearRecent
    } from '$lib/stores/project';

    import {
        openWorkspaceTab
    } from '$lib/stores/workspace-layout.svelte';

    import {
        WORKSPACE_NAV_GROUPS,
        WORKSPACE_SETTINGS_MODULE
    } from '$lib/workspace/modules';

    import type {
        ModuleId
    } from '$lib/stores/app';

    import FilePlus2 from '@lucide/svelte/icons/file-plus-2';
    import FolderOpen from '@lucide/svelte/icons/folder-open';
    import Clock from '@lucide/svelte/icons/clock';
    import ArrowUpDown from '@lucide/svelte/icons/arrow-up-down';
    import ChevronRight from '@lucide/svelte/icons/chevron-right';
    import Box from '@lucide/svelte/icons/box';
    import RefreshCw from '@lucide/svelte/icons/refresh-cw';
    import SettingsIcon from '@lucide/svelte/icons/settings';

    // =========================================================================
    // REACTIVE STATE
    // =========================================================================

    let projectName = $state('MyGamemode');

    let busy = $state(false);

    let error = $state('');

    let sortBy = $state<'date' | 'name'>('date');

    // =========================================================================
    // WORKSPACE NAVIGATION
    // =========================================================================

    /**
     * Открывает выбранный модуль как Workspace Tab.
     *
     * Повторное открытие существующего модуля
     * не создаёт дубликатов.
     */
    function openModule(id: ModuleId): void {
        openWorkspaceTab(id);
    }

    /**
     * Быстрый переход к Pawn / Visual Editor.
     */
    function openEditor(): void {
        openWorkspaceTab('editor');
    }

    // =========================================================================
    // CREATE PROJECT
    // =========================================================================

    /**
     * Создаёт проект в выбранной родительской папке.
     *
     * После создания открываем Editor.
     */
    async function onNewProject(): Promise<void> {
        error = '';

        busy = true;

        try {
            const parent = await open({
                directory: true,
                multiple: false,
                title: 'Куда создать проект?'
            });

            if (!parent || typeof parent !== 'string') {
                return;
            }

            await createProject(
                parent,
                projectName.trim() || 'MyGamemode'
            );

            openEditor();
        } catch (e) {
            error = e instanceof Error
                ? e.message
                : String(e);
        } finally {
            busy = false;
        }
    }

    // =========================================================================
    // OPEN PROJECT
    // =========================================================================

    /**
     * Открывает существующий проект.
     */
    async function onOpenProject(): Promise<void> {
        error = '';

        busy = true;

        try {
            const root = await open({
                directory: true,
                multiple: false,
                title: 'Выбери папку проекта'
            });

            if (!root || typeof root !== 'string') {
                return;
            }

            await openProject(root);

            openEditor();
        } catch (e) {
            error = e instanceof Error
                ? e.message
                : String(e);
        } finally {
            busy = false;
        }
    }

    // =========================================================================
    // RECENT PROJECTS
    // =========================================================================

    /**
     * Открывает проект из истории.
     */
    async function openRecentProject(root: string): Promise<void> {
        error = '';

        busy = true;

        try {
            await openProject(root);

            openEditor();
        } catch (e) {
            error = e instanceof Error
                ? e.message
                : String(e);
        } finally {
            busy = false;
        }
    }

    /**
     * Переключает сортировку недавних проектов.
     */
    function toggleRecentSort(): void {
        sortBy = sortBy === 'date'
            ? 'name'
            : 'date';

        sortRecent(sortBy);
    }

    /**
     * Форматирует дату последнего открытия.
     */
    function formatDate(timestamp: number): string {
        return new Date(timestamp).toLocaleString();
    }

    // =========================================================================
    // PROJECT RECOVERY
    // =========================================================================

    /**
     * Повторно пытается восстановить последний проект.
     *
     * После восстановления остаёмся на HomeScreen:
     * пользователь сам выбирает нужный инструмент.
     */
    async function retryProjectRecovery(): Promise<void> {
        error = '';

        busy = true;

        try {
            const info = await restoreActiveProject();

            if (!info) {
                error = $projectRecovery?.message
                    ?? 'Не удалось восстановить последний проект';

                return;
            }
        } catch (e) {
            error = e instanceof Error
                ? e.message
                : String(e);
        } finally {
            busy = false;
        }
    }
</script>

<!-- =========================================================================
     HOME SCREEN
     ========================================================================= -->

<div class="home-screen">
    <div class="home-background"></div>
    <div class="home-glow"></div>

    <div class="home-content">

        <!-- ============================================================= -->
        <!-- WELCOME HEADER                                                -->
        <!-- ============================================================= -->

        <header class="welcome-header">
            <div class="welcome-eyebrow">
                <span class="welcome-dot"></span>
                SAMP ENGINE WORKSPACE
            </div>

            <div class="welcome-title-row">
                <div class="welcome-logo">
                    <span>S</span>
                </div>

                <div class="welcome-title">
                    <h1>Главная</h1>

                    <p>
                        Добро пожаловать в Samp Engine.
                        Выбери инструмент или продолжи разработку.
                    </p>
                </div>
            </div>
        </header>

        <!-- ============================================================= -->
        <!-- PROJECT OVERVIEW                                              -->
        <!-- ============================================================= -->

        <section class="project-overview">
            <div class="project-overview-main">
                <div class="section-eyebrow">
                    ТЕКУЩЕЕ РАБОЧЕЕ ПРОСТРАНСТВО
                </div>

                {#if $projectInfo}
                    <div class="project-status">
                        <span class="project-status-dot"></span>
                        Проект открыт
                    </div>

                    <h2>
                        {$projectInfo.manifest.name}
                    </h2>

                    <p class="project-path">
                        {$projectInfo.root}
                    </p>
                {:else}
                    <div class="project-status neutral">
                        <span class="project-status-dot"></span>
                        Без активного проекта
                    </div>

                    <h2>
                        Начни новую разработку
                    </h2>

                    <p>
                        Создай проект, открой существующий
                        или используй инструменты без проекта.
                    </p>
                {/if}
            </div>

            <div class="project-overview-action">
                {#if $projectInfo}
                    <button
                        type="button"
                        class="continue-button"
                        onclick={openEditor}
                    >
                        <Box size={17} />

                        Продолжить работу

                        <ChevronRight size={15} />
                    </button>
                {:else}
                    <button
                        type="button"
                        class="continue-button"
                        onclick={openEditor}
                    >
                        <Box size={17} />

                        Быстрый старт

                        <ChevronRight size={15} />
                    </button>
                {/if}
            </div>
        </section>

        <!-- ============================================================= -->
        <!-- PROJECT RECOVERY                                              -->
        <!-- ============================================================= -->

        {#if $projectRecovery}
            <section class="recovery-panel">
                <div class="recovery-icon">
                    <RefreshCw size={17} />
                </div>

                <div class="recovery-content">
                    <strong>
                        Не удалось восстановить последний проект
                    </strong>

                    {#if $projectRecovery.root}
                        <code>
                            {$projectRecovery.root}
                        </code>
                    {/if}

                    <p>
                        {$projectRecovery.message}
                    </p>

                    <div class="recovery-actions">
                        <button
                            type="button"
                            onclick={retryProjectRecovery}
                            disabled={busy}
                        >
                            Повторить восстановление
                        </button>

                        <button
                            type="button"
                            class="recovery-forget"
                            onclick={forgetLastActiveProject}
                            disabled={busy}
                        >
                            Забыть путь
                        </button>
                    </div>
                </div>
            </section>
        {/if}

        <!-- ============================================================= -->
        <!-- PROJECT ACTIONS                                               -->
        <!-- ============================================================= -->

        <section class="project-actions">
            <div class="section-heading">
                <div>
                    <h2>Проекты</h2>

                    <p>
                        Создание и открытие игровых проектов.
                    </p>
                </div>
            </div>

            <div class="project-action-grid">

                <!-- NEW PROJECT -->

                <article class="action-card">
                    <div class="action-icon primary">
                        <FilePlus2 size={20} />
                    </div>

                    <div class="action-info">
                        <strong>Новый проект</strong>

                        <span>
                            Создать новый SA-MP проект
                        </span>
                    </div>

                    <label class="project-name-input">
                        <span>Название проекта</span>

                        <input
                            bind:value={projectName}
                            disabled={busy}
                            placeholder="MyGamemode"
                            spellcheck="false"
                        />
                    </label>

                    <button
                        type="button"
                        class="action-button primary"
                        onclick={onNewProject}
                        disabled={busy}
                    >
                        Создать проект

                        <ChevronRight size={14} />
                    </button>
                </article>

                <!-- OPEN PROJECT -->

                <article class="action-card">
                    <div class="action-icon">
                        <FolderOpen size={20} />
                    </div>

                    <div class="action-info">
                        <strong>Открыть проект</strong>

                        <span>
                            Продолжить существующую разработку
                        </span>
                    </div>

                    <div class="action-description">
                        Выбери папку, содержащую
                        samp_engine.project.json.
                    </div>

                    <button
                        type="button"
                        class="action-button"
                        onclick={onOpenProject}
                        disabled={busy}
                    >
                        Выбрать папку

                        <ChevronRight size={14} />
                    </button>
                </article>

            </div>
        </section>

        <!-- ============================================================= -->
        <!-- WORKSPACE MODULES                                             -->
        <!-- ============================================================= -->

        <section class="modules-section">
            <div class="section-heading">
                <div>
                    <h2>Инструменты</h2>

                    <p>
                        Выбери инструмент, чтобы открыть его в новой вкладке.
                    </p>
                </div>

                <span class="module-count">
                    {WORKSPACE_NAV_GROUPS.reduce(
                        (total, group) => total + group.items.length,
                        0
                    ) + 1}
                    инструментов
                </span>
            </div>

            {#each WORKSPACE_NAV_GROUPS as group (group.title)}
                <div class="module-group">
                    <div class="module-group-heading">
                        {group.title}
                    </div>

                    <div class="module-grid">
                        {#each group.items as item (item.id)}
                            {@const Icon = item.icon}

                            <button
                                type="button"
                                class="module-card"
                                onclick={() => openModule(item.id)}
                            >
                                <div class="module-card-icon">
                                    <Icon
                                        size={20}
                                        strokeWidth={1.8}
                                    />
                                </div>

                                <div class="module-card-info">
                                    <strong>{item.label}</strong>

                                    <span>
                                        Открыть инструмент
                                    </span>
                                </div>

                                {#if item.badge}
                                    <span
                                        class="module-badge"
                                        class:success={item.badgeTone === 'success'}
                                        class:warning={item.badgeTone === 'warning'}
                                    >
                                        {item.badge}
                                    </span>
                                {/if}

                                <ChevronRight
                                    size={15}
                                    class="module-chevron"
                                />
                            </button>
                        {/each}
                    </div>
                </div>
            {/each}

            <!-- SETTINGS -->

            <button
                type="button"
                class="module-card settings-card"
                onclick={() => openModule(WORKSPACE_SETTINGS_MODULE.id)}
            >
                <div class="module-card-icon">
                    <SettingsIcon size={20} strokeWidth={1.8} />
                </div>

                <div class="module-card-info">
                    <strong>Настройки приложения</strong>

                    <span>
                        Темы, параметры и конфигурация
                    </span>
                </div>

                <ChevronRight
                    size={15}
                    class="module-chevron"
                />
            </button>
        </section>

        <!-- ============================================================= -->
        <!-- RECENT PROJECTS                                               -->
        <!-- ============================================================= -->

        {#if $recentProjects.length > 0}
            <section class="recent-section">
                <div class="section-heading">
                    <div>
                        <h2>Недавние проекты</h2>

                        <p>
                            Быстрый доступ к ранее открытым проектам.
                        </p>
                    </div>

                    <div class="recent-controls">
                        <button
                            type="button"
                            class="recent-control"
                            onclick={toggleRecentSort}
                            disabled={busy}
                        >
                            <ArrowUpDown size={13} />

                            {sortBy === 'date' ? 'По дате' : 'По имени'}
                        </button>

                        <button
                            type="button"
                            class="recent-control clear"
                            onclick={clearRecent}
                            disabled={busy}
                        >
                            Очистить
                        </button>
                    </div>
                </div>

                <div class="recent-list">
                    {#each $recentProjects as item (item.root)}
                        <button
                            type="button"
                            class="recent-item"
                            onclick={() => openRecentProject(item.root)}
                            disabled={busy}
                            title={item.root}
                        >
                            <div class="recent-icon">
                                <FolderOpen size={17} />
                            </div>

                            <div class="recent-info">
                                <strong>{item.name}</strong>

                                <span class="recent-path">
                                    {item.root}
                                </span>

                                <span class="recent-date">
                                    <Clock size={11} />

                                    {formatDate(item.openedAt)}
                                </span>
                            </div>

                            <ChevronRight
                                size={16}
                                class="recent-chevron"
                            />
                        </button>
                    {/each}
                </div>
            </section>
        {/if}

        <!-- ============================================================= -->
        <!-- ERROR MESSAGE                                                 -->
        <!-- ============================================================= -->

        {#if error}
            <div class="home-error" role="alert">
                {error}
            </div>
        {/if}

        <!-- ============================================================= -->
        <!-- FOOTER                                                        -->
        <!-- ============================================================= -->

        <footer class="home-footer">
            <span>Samp Engine</span>

            <span>Rust · Tauri 2 · Svelte 5 · Vulkan</span>

            <span>0.1.2</span>
        </footer>

    </div>
</div>

<style>
    /* =========================================================================
       HOME SCREEN
       ========================================================================= */

    .home-screen {
        position: relative;

        display: block;

        flex: 1 1 0;

        width: 100%;
        min-width: 0;
        min-height: 0;
        height: 100%;

        overflow: auto;

        background:
            radial-gradient(
                ellipse at 50% -20%,
                rgba(242, 138, 69, 0.055),
                transparent 55%
            ),
            var(--bg);
    }

    .home-background {
        position: absolute;

        inset: 0;

        pointer-events: none;

        background-image:
            linear-gradient(
                rgba(255, 255, 255, 0.018) 1px,
                transparent 1px
            ),
            linear-gradient(
                90deg,
                rgba(255, 255, 255, 0.018) 1px,
                transparent 1px
            );

        background-size: 40px 40px;

        mask-image:
            linear-gradient(
                to bottom,
                black,
                transparent 85%
            );
    }

    .home-glow {
        position: absolute;

        top: 0;
        left: 50%;

        width: min(700px, 85%);
        height: 260px;

        transform: translateX(-50%);

        pointer-events: none;

        background:
            radial-gradient(
                ellipse,
                var(--accent-glow),
                transparent 70%
            );

        opacity: 0.12;
    }

    .home-content {
        position: relative;
        z-index: 1;

        display: flex;
        flex-direction: column;

        gap: 29px;

        width: 100%;
        max-width: 1240px;

        margin: 0 auto;

        padding: 38px 34px 26px;
    }

    /* =========================================================================
       WELCOME HEADER
       ========================================================================= */

    .welcome-header {
        display: flex;
        flex-direction: column;

        gap: 13px;
    }

    .welcome-eyebrow {
        display: flex;
        align-items: center;

        gap: 9px;

        color: var(--text-muted);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 1.3px;
    }

    .welcome-dot {
        width: 7px;
        height: 7px;

        background: var(--accent);

        border-radius: 50%;

        box-shadow: 0 0 12px var(--accent-glow);
    }

    .welcome-title-row {
        display: flex;
        align-items: center;

        gap: 17px;
    }

    .welcome-logo {
        display: grid;
        place-items: center;

        flex: 0 0 56px;

        width: 56px;
        height: 56px;

        color: #14100c;

        background: var(--gradient-accent);

        border-radius: 15px;

        box-shadow: 0 7px 25px var(--accent-glow);
    }

    .welcome-logo span {
        font-size: 29px;
        font-weight: 850;
    }

    .welcome-title {
        min-width: 0;
    }

    .welcome-title h1 {
        color: var(--text);

        font-size: 27px;
        font-weight: 750;

        letter-spacing: -0.5px;
    }

    .welcome-title p {
        margin-top: 4px;

        color: var(--text-dim);

        font-size: 12px;
        line-height: 1.5;
    }

    /* =========================================================================
       SECTION HEADINGS
       ========================================================================= */

    .section-heading {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 14px;

        margin-bottom: 13px;
    }

    .section-heading h2 {
        color: var(--text);

        font-size: 14px;
        font-weight: 700;
    }

    .section-heading p {
        margin-top: 4px;

        color: var(--text-muted);

        font-size: 10.5px;
    }

    .section-eyebrow {
        color: var(--text-muted);

        font-size: 9px;
        font-weight: 750;

        letter-spacing: 0.85px;
    }

    /* =========================================================================
       PROJECT OVERVIEW
       ========================================================================= */

    .project-overview {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 20px;

        min-width: 0;

        padding: 19px 21px;

        background:
            linear-gradient(
                105deg,
                rgba(242, 138, 69, 0.09),
                transparent 65%
            ),
            var(--bg-panel);

        border: 1px solid var(--border-soft);
        border-radius: 12px;
    }

    .project-overview-main {
        min-width: 0;
    }

    .project-status {
        display: flex;
        align-items: center;

        gap: 7px;

        margin-top: 10px;

        color: var(--success);

        font-size: 10px;
        font-weight: 650;
    }

    .project-status.neutral {
        color: var(--text-muted);
    }

    .project-status-dot {
        width: 6px;
        height: 6px;

        background: currentColor;

        border-radius: 50%;
    }

    .project-overview h2 {
        margin-top: 7px;

        color: var(--text);

        font-size: 18px;
        font-weight: 700;
    }

    .project-overview p {
        margin-top: 6px;

        color: var(--text-muted);

        font-size: 10.5px;
        line-height: 1.55;
    }

    .project-path {
        max-width: 650px;

        overflow: hidden;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .project-overview-action {
        flex-shrink: 0;
    }

    .continue-button {
        display: inline-flex;
        align-items: center;
        justify-content: center;

        gap: 9px;

        min-height: 38px;

        padding: 0 13px;

        color: #14100c;

        background: var(--gradient-accent);

        border-radius: 7px;

        font-size: 10.5px;
        font-weight: 750;

        transition:
            transform 0.15s ease,
            box-shadow 0.15s ease;
    }

    .continue-button:hover {
        transform: translateY(-1px);

        box-shadow: 0 5px 16px var(--accent-glow);
    }

    /* =========================================================================
       PROJECT ACTIONS
       ========================================================================= */

    .project-actions {
        min-width: 0;
    }

    .project-action-grid {
        display: grid;

        grid-template-columns: repeat(2, minmax(0, 1fr));

        gap: 12px;
    }

    .action-card {
        display: flex;
        flex-direction: column;

        min-width: 0;
        min-height: 208px;

        padding: 16px;

        background: var(--bg-panel);

        border: 1px solid var(--border-soft);
        border-radius: 10px;

        transition:
            border-color 0.15s ease,
            background 0.15s ease;
    }

    .action-card:hover {
        background: var(--bg-elevated);

        border-color: var(--border);
    }

    .action-icon {
        display: grid;
        place-items: center;

        width: 37px;
        height: 37px;

        color: var(--text-dim);

        background: var(--bg-elevated);

        border: 1px solid var(--border-soft);
        border-radius: 9px;
    }

    .action-icon.primary {
        color: #14100c;

        background: var(--gradient-accent);

        border-color: transparent;
    }

    .action-info {
        display: flex;
        flex-direction: column;

        gap: 4px;

        margin-top: 12px;
    }

    .action-info strong {
        color: var(--text);

        font-size: 12px;
        font-weight: 700;
    }

    .action-info span {
        color: var(--text-muted);

        font-size: 10px;
    }

    .project-name-input {
        display: flex;
        flex-direction: column;

        gap: 5px;

        margin-top: 13px;
    }

    .project-name-input span {
        color: var(--text-muted);

        font-size: 9px;
        font-weight: 650;
    }

    .project-name-input input {
        width: 100%;

        padding: 7px 9px;

        color: var(--text);

        background: var(--bg);

        border: 1px solid var(--border);
        border-radius: 6px;

        font-size: 11px;
    }

    .action-description {
        margin-top: 15px;

        color: var(--text-muted);

        font-size: 10.5px;
        line-height: 1.6;
    }

    .action-button {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 8px;

        width: 100%;
        min-height: 32px;

        margin-top: auto;
        padding: 0 10px;

        color: var(--text-dim);

        background: var(--bg-elevated);

        border: 1px solid var(--border);
        border-radius: 6px;

        font-size: 10px;
        font-weight: 650;
    }

    .action-button.primary {
        margin-top: 10px;

        color: var(--accent);

        background: var(--accent-soft);

        border-color: rgba(242, 138, 69, 0.2);
    }

    .action-button:hover:not(:disabled) {
        color: var(--text);

        border-color: var(--accent);
    }

    .action-button:disabled {
        opacity: 0.5;
        cursor: not-allowed;
    }

    /* =========================================================================
       WORKSPACE MODULES
       ========================================================================= */

    .modules-section {
        display: flex;
        flex-direction: column;

        gap: 17px;

        min-width: 0;
    }

    .module-count {
        flex-shrink: 0;

        padding: 5px 8px;

        color: var(--text-muted);

        background: var(--bg-panel);

        border: 1px solid var(--border-soft);
        border-radius: 6px;

        font-size: 9px;
        font-weight: 650;
    }

    .module-group {
        display: flex;
        flex-direction: column;

        gap: 8px;
    }

    .module-group-heading {
        color: var(--text-muted);

        font-size: 9px;
        font-weight: 750;

        letter-spacing: 0.65px;
        text-transform: uppercase;
    }

    .module-grid {
        display: grid;

        grid-template-columns: repeat(3, minmax(0, 1fr));

        gap: 8px;
    }

    .module-card {
        display: flex;
        align-items: center;

        gap: 10px;

        min-width: 0;
        min-height: 58px;

        padding: 9px 10px;

        color: var(--text);

        background: var(--bg-panel);

        border: 1px solid var(--border-soft);
        border-radius: 8px;

        text-align: left;

        transition:
            background 0.15s ease,
            border-color 0.15s ease,
            transform 0.15s ease;
    }

    .module-card:hover {
        transform: translateY(-1px);

        background: var(--bg-elevated);

        border-color: var(--border);
    }

    .module-card-icon {
        display: grid;
        place-items: center;

        flex: 0 0 34px;

        width: 34px;
        height: 34px;

        color: var(--accent);

        background: var(--accent-soft);

        border: 1px solid rgba(242, 138, 69, 0.1);
        border-radius: 7px;
    }

    .module-card-info {
        display: flex;
        flex-direction: column;

        flex: 1;

        min-width: 0;

        gap: 4px;
    }

    .module-card-info strong {
        overflow: hidden;

        color: var(--text);

        font-size: 10.5px;
        font-weight: 650;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .module-card-info span {
        overflow: hidden;

        color: var(--text-muted);

        font-size: 9px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .module-badge {
        flex-shrink: 0;

        padding: 3px 5px;

        color: var(--text-muted);

        background: var(--bg-elevated);

        border: 1px solid var(--border-soft);
        border-radius: 4px;

        font-size: 8px;
        font-weight: 800;
    }

    .module-badge.success {
        color: var(--success);
    }

    .module-badge.warning {
        color: var(--warning);
    }

    :global(.module-chevron) {
        flex-shrink: 0;

        color: var(--text-muted);

        transition:
            transform 0.15s ease,
            color 0.15s ease;
    }

    .module-card:hover :global(.module-chevron) {
        color: var(--accent);

        transform: translateX(2px);
    }

    .settings-card {
        width: 100%;

        margin-top: 2px;
    }

    /* =========================================================================
       RECENT PROJECTS
       ========================================================================= */

    .recent-section {
        display: flex;
        flex-direction: column;

        min-width: 0;
    }

    .recent-controls {
        display: flex;
        align-items: center;

        gap: 6px;
    }

    .recent-control {
        display: inline-flex;
        align-items: center;

        gap: 5px;

        min-height: 27px;

        padding: 0 8px;

        color: var(--text-dim);

        background: var(--bg-panel);

        border: 1px solid var(--border);
        border-radius: 6px;

        font-size: 9px;
    }

    .recent-control:hover:not(:disabled) {
        color: var(--text);

        border-color: var(--accent);
    }

    .recent-control.clear:hover:not(:disabled) {
        color: var(--danger);

        border-color: var(--danger);
    }

    .recent-list {
        display: grid;

        grid-template-columns: repeat(2, minmax(0, 1fr));

        gap: 7px;
    }

    .recent-item {
        display: flex;
        align-items: center;

        gap: 10px;

        min-width: 0;

        padding: 10px;

        background: var(--bg-panel);

        border: 1px solid var(--border-soft);
        border-radius: 8px;

        text-align: left;
    }

    .recent-item:hover:not(:disabled) {
        background: var(--bg-elevated);

        border-color: var(--border);
    }

    .recent-item:disabled {
        opacity: 0.5;
        cursor: not-allowed;
    }

    .recent-icon {
        display: grid;
        place-items: center;

        flex: 0 0 32px;

        width: 32px;
        height: 32px;

        color: var(--accent);

        background: var(--accent-soft);

        border-radius: 7px;
    }

    .recent-info {
        display: flex;
        flex-direction: column;

        flex: 1;

        min-width: 0;

        gap: 4px;
    }

    .recent-info strong {
        overflow: hidden;

        color: var(--text);

        font-size: 10.5px;
        font-weight: 650;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .recent-path {
        overflow: hidden;

        color: var(--text-muted);

        font-family: var(--font-mono);
        font-size: 8px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .recent-date {
        display: inline-flex;
        align-items: center;

        gap: 5px;

        color: var(--text-muted);

        font-size: 9px;
    }

    :global(.recent-chevron) {
        flex-shrink: 0;

        color: var(--text-muted);
    }

    /* =========================================================================
       RECOVERY
       ========================================================================= */

    .recovery-panel {
        display: flex;
        align-items: flex-start;

        gap: 12px;

        padding: 14px;

        background: rgba(229, 72, 77, 0.07);

        border: 1px solid rgba(229, 72, 77, 0.25);
        border-radius: 9px;
    }

    .recovery-icon {
        display: grid;
        place-items: center;

        flex: 0 0 32px;

        width: 32px;
        height: 32px;

        color: #ffaaa7;

        background: rgba(229, 72, 77, 0.12);

        border-radius: 7px;
    }

    .recovery-content {
        display: flex;
        flex-direction: column;

        min-width: 0;

        gap: 7px;
    }

    .recovery-content strong {
        color: #ffaaa7;

        font-size: 11px;
    }

    .recovery-content code {
        overflow-wrap: anywhere;

        color: var(--text);

        font-size: 9px;
    }

    .recovery-content p {
        color: var(--text-muted);

        font-size: 10px;
    }

    .recovery-actions {
        display: flex;
        flex-wrap: wrap;

        gap: 7px;

        margin-top: 3px;
    }

    .recovery-actions button {
        min-height: 27px;

        padding: 0 9px;

        color: #fff;

        background: rgba(229, 72, 77, 0.65);

        border-radius: 5px;

        font-size: 9px;
        font-weight: 650;
    }

    .recovery-actions .recovery-forget {
        color: var(--text-dim);

        background: var(--bg-panel);

        border: 1px solid var(--border);
    }

    /* =========================================================================
       ERRORS / FOOTER
       ========================================================================= */

    .home-error {
        padding: 10px 12px;

        color: #ffaaa7;

        background: rgba(229, 72, 77, 0.08);

        border: 1px solid rgba(229, 72, 77, 0.22);
        border-radius: 7px;

        font-size: 10px;

        overflow-wrap: anywhere;
    }

    .home-footer {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 12px;

        padding-top: 13px;

        color: var(--text-muted);

        border-top: 1px solid var(--border-soft);

        font-size: 9px;
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 1050px) {
        .module-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }
    }

    @media (max-width: 760px) {
        .home-content {
            gap: 22px;
            padding: 25px 18px;
        }

        .project-action-grid {
            grid-template-columns: 1fr;
        }

        .project-overview {
            align-items: flex-start;
            flex-direction: column;
        }

        .project-overview-action {
            width: 100%;
        }

        .continue-button {
            width: 100%;
        }

        .recent-list {
            grid-template-columns: 1fr;
        }
    }

    @media (max-width: 520px) {
        .module-grid {
            grid-template-columns: 1fr;
        }

        .welcome-title h1 {
            font-size: 22px;
        }

        .welcome-title p {
            font-size: 10px;
        }

        .home-footer {
            flex-wrap: wrap;
        }

        .section-heading {
            align-items: flex-start;
            flex-direction: column;
        }
    }
</style>