<script lang="ts">
    import {
        projectInfo,
        generatedArtifactsValidation,
        lastCompile,
        saveStatus,
        projectTree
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

    import type {
        TreeNode
    } from '$lib/stores/project';

    import Box from '@lucide/svelte/icons/box';
    import ChevronRight from '@lucide/svelte/icons/chevron-right';
    import Clock from '@lucide/svelte/icons/clock';
    import FolderOpen from '@lucide/svelte/icons/folder-open';
    import RefreshCw from '@lucide/svelte/icons/refresh-cw';
    import SettingsIcon from '@lucide/svelte/icons/settings';

    // =========================================================================
    // WORKSPACE NAVIGATION
    // =========================================================================

    /**
     * Открывает инструмент во вкладке Workspace.
     *
     * Store самостоятельно предотвращает появление дубликатов вкладок.
     */
    function openModule(id: ModuleId): void {
        openWorkspaceTab(id);
    }

    /**
     * Быстрый переход к основному редактору.
     */
    function openEditor(): void {
        openModule('editor');
    }

    // =========================================================================
    // PROJECT TREE STATISTICS
    // =========================================================================

    type ProjectTreeStats = {
        files: number;
        directories: number;
    };

    /**
     * Подсчитывает файлы и папки во всём дереве проекта.
     *
     * Вложенные каталоги обходятся рекурсивно.
     */
    function countProjectTree(nodes: TreeNode[]): ProjectTreeStats {
        const stats: ProjectTreeStats = {
            files: 0,
            directories: 0
        };

        const visit = (items: TreeNode[]): void => {
            for (const item of items) {
                if (item.is_dir) {
                    stats.directories += 1;
                    visit(item.children);
                } else {
                    stats.files += 1;
                }
            }
        };

        visit(nodes);

        return stats;
    }

    let projectTreeStats = $derived.by(() =>
        countProjectTree($projectTree)
    );

    // =========================================================================
    // GENERATED ARTIFACT STATUS
    // =========================================================================

    /**
     * Формирует понятное состояние сгенерированных файлов.
     *
     * Статус берётся из Backend Validation, а не вычисляется
     * на Frontend по косвенным признакам.
     */
    let artifactStatus = $derived.by(() => {
        if (!$projectInfo) {
            return {
                label: 'Нет активного проекта',
                description: 'Проверка артефактов недоступна.',
                tone: 'neutral'
            };
        }

        const validation = $generatedArtifactsValidation;

        if (!validation) {
            return {
                label: 'Ожидает проверки',
                description: 'Состояние Generated Artifact Bundle ещё не получено.',
                tone: 'neutral'
            };
        }

        switch (validation.status) {
            case 'current':
                return {
                    label: 'Актуален',
                    description: 'Граф, Pawn Source и SourceMap согласованы.',
                    tone: 'success'
                };

            case 'stale':
                return {
                    label: 'Требует обновления',
                    description: 'Обнаружено расхождение между исходными и сгенерированными файлами.',
                    tone: 'warning'
                };

            case 'missing':
                return {
                    label: 'Файлы отсутствуют',
                    description: 'Не найден полный набор сгенерированных артефактов.',
                    tone: 'danger'
                };

            case 'untracked':
                return {
                    label: 'Не зарегистрирован',
                    description: 'Состояние артефактов ещё не подтверждено.',
                    tone: 'warning'
                };

            default:
                return {
                    label: 'Неизвестное состояние',
                    description: 'Backend вернул неподдерживаемый статус.',
                    tone: 'neutral'
                };
        }
    });

    // =========================================================================
    // COMPILER STATUS
    // =========================================================================

    /**
     * Представляет последнюю компиляцию в виде краткой сводки.
     */
    let compileStatus = $derived.by(() => {
        const result = $lastCompile;

        if (!result) {
            return {
                label: 'Не запускалась',
                description: 'Результат компиляции ещё не получен.',
                tone: 'neutral'
            };
        }

        const errors = result.diagnostics.filter(
            (diagnostic) => diagnostic.severity === 'error'
        ).length;

        const warnings = result.diagnostics.filter(
            (diagnostic) => diagnostic.severity === 'warning'
        ).length;

        if (result.success) {
            return {
                label: 'Успешно',
                description: warnings > 0
                    ? `Ошибок нет, предупреждений: ${warnings}.`
                    : 'Компиляция завершилась без ошибок.',
                tone: 'success'
            };
        }

        return {
            label: 'Ошибка компиляции',
            description: errors > 0
                ? `Ошибок: ${errors}, предупреждений: ${warnings}.`
                : `Код завершения: ${result.exit_code}.`,
            tone: 'danger'
        };
    });

    // =========================================================================
    // PROJECT SUMMARY
    // =========================================================================

    let projectName = $derived(
        $projectInfo?.manifest.name ?? 'Проект не открыт'
    );

    let projectRoot = $derived(
        $projectInfo?.root ?? ''
    );

    let mainScript = $derived(
        $projectInfo?.manifest.main_script ?? ''
    );

    let projectIsOpen = $derived(
        $projectInfo !== null
    );

    let saveStatusLabel = $derived(
        $saveStatus.trim() || 'Нет недавних операций сохранения'
    );
</script>

<!-- =========================================================================
     WORKSPACE DASHBOARD
     ========================================================================= -->

<div class="home-dashboard">
    <div class="dashboard-background"></div>

    <div class="dashboard-content">

        <!-- ================================================================= -->
        <!-- DASHBOARD HEADER                                                  -->
        <!-- ================================================================= -->

        <header class="dashboard-header">
            <div class="header-copy">
                <div class="header-eyebrow">
                    <span class="eyebrow-line"></span>
                    WORKSPACE / OVERVIEW
                </div>

                <h1>Рабочая панель</h1>

                <p>
                    Управляй инструментами разработки и следи за состоянием проекта.
                </p>
            </div>

            <div class="header-actions">
                <div class="workspace-state">
                    <span
                        class="state-indicator"
                        class:online={projectIsOpen}
                    ></span>

                    <span>
                        {projectIsOpen ? 'PROJECT CONNECTED' : 'WORKSPACE READY'}
                    </span>
                </div>

                <button
                    type="button"
                    class="primary-action"
                    onclick={openEditor}
                >
                    <Box size={16} strokeWidth={1.9} />

                    <span>Открыть редактор</span>

                    <ChevronRight size={15} strokeWidth={2} />
                </button>
            </div>
        </header>

        <!-- ================================================================= -->
        <!-- PROJECT OVERVIEW                                                   -->
        <!-- ================================================================= -->

        <section class="project-overview">
            <div class="overview-main">
                <div class="overview-heading">
                    <div class="overview-icon">
                        <FolderOpen size={19} strokeWidth={1.8} />
                    </div>

                    <div>
                        <span class="section-eyebrow">
                            ACTIVE PROJECT
                        </span>

                        <span class="overview-caption">
                            Текущее рабочее пространство
                        </span>
                    </div>
                </div>

                {#if projectIsOpen}
                    <h2>{projectName}</h2>

                    <p class="project-path" title={projectRoot}>
                        {projectRoot}
                    </p>

                    {#if mainScript}
                        <div class="main-script">
                            <span class="script-label">MAIN SCRIPT</span>

                            <code>{mainScript}</code>
                        </div>
                    {/if}
                {:else}
                    <h2>Рабочее пространство готово</h2>

                    <p class="project-path empty-project">
                        Сейчас нет активного проекта. Инструменты Workspace
                        доступны, а проектные операции появятся после его открытия.
                    </p>
                {/if}
            </div>

            <div class="overview-side">
                {#if projectIsOpen}
                    <div class="project-badge connected">
                        <span></span>
                        Проект открыт
                    </div>

                    <button
                        type="button"
                        class="text-action"
                        onclick={() => openModule('project')}
                    >
                        Управление проектом

                        <ChevronRight size={14} />
                    </button>
                {:else}
                    <div class="project-badge disconnected">
                        <span></span>
                        Без проекта
                    </div>

                    <button
                        type="button"
                        class="text-action"
                        onclick={() => openModule('project')}
                    >
                        Открыть Project Explorer

                        <ChevronRight size={14} />
                    </button>
                {/if}
            </div>
        </section>

        <!-- ================================================================= -->
        <!-- WORKSPACE METRICS                                                  -->
        <!-- ================================================================= -->

        <section class="metrics-grid">
            <article class="metric-card">
                <div class="metric-top">
                    <span class="metric-label">ФАЙЛЫ ПРОЕКТА</span>

                    <span class="metric-icon">
                        <FolderOpen size={16} />
                    </span>
                </div>

                <strong class="metric-value">
                    {projectIsOpen ? projectTreeStats.files : '—'}
                </strong>

                <span class="metric-description">
                    {projectIsOpen
                        ? `${projectTreeStats.directories} папок в дереве проекта`
                        : 'Нет данных активного проекта'}
                </span>
            </article>

            <article class="metric-card">
                <div class="metric-top">
                    <span class="metric-label">GENERATED ARTIFACTS</span>

                    <span class="metric-icon">
                        <RefreshCw size={16} />
                    </span>
                </div>

                <strong
                    class="metric-value metric-status"
                    class:success={artifactStatus.tone === 'success'}
                    class:warning={artifactStatus.tone === 'warning'}
                    class:danger={artifactStatus.tone === 'danger'}
                >
                    {artifactStatus.label}
                </strong>

                <span class="metric-description">
                    {artifactStatus.description}
                </span>
            </article>

            <article class="metric-card">
                <div class="metric-top">
                    <span class="metric-label">PAWN COMPILER</span>

                    <span class="metric-icon">
                        <Box size={16} />
                    </span>
                </div>

                <strong
                    class="metric-value metric-status"
                    class:success={compileStatus.tone === 'success'}
                    class:warning={compileStatus.tone === 'warning'}
                    class:danger={compileStatus.tone === 'danger'}
                >
                    {compileStatus.label}
                </strong>

                <span class="metric-description">
                    {compileStatus.description}
                </span>
            </article>

            <article class="metric-card">
                <div class="metric-top">
                    <span class="metric-label">СОХРАНЕНИЕ</span>

                    <span class="metric-icon">
                        <Clock size={16} />
                    </span>
                </div>

                <strong class="metric-value metric-save">
                    {projectIsOpen ? 'PROJECT' : 'WORKSPACE'}
                </strong>

                <span class="metric-description" title={saveStatusLabel}>
                    {saveStatusLabel}
                </span>
            </article>
        </section>

        <!-- ================================================================= -->
        <!-- MAIN DASHBOARD CONTENT                                             -->
        <!-- ================================================================= -->

        <div class="dashboard-columns">

            <!-- ============================================================= -->
            <!-- TOOL LAUNCHER                                                  -->
            <!-- ============================================================= -->

            <section class="tools-section">
                <div class="section-heading">
                    <div>
                        <span class="section-eyebrow">YOUR WORKSPACE</span>

                        <h2>Инструменты</h2>

                        <p>
                            Открывай рабочие панели в отдельных вкладках Workspace.
                        </p>
                    </div>

                    <span class="section-count">
                        {WORKSPACE_NAV_GROUPS.reduce(
                            (total, group) => total + group.items.length,
                            0
                        ) + 1}
                        MODULES
                    </span>
                </div>

                {#each WORKSPACE_NAV_GROUPS as group (group.title)}
                    <div class="tool-group">
                        <div class="tool-group-heading">
                            <span>{group.title}</span>

                            <span class="group-line"></span>

                            <span class="group-count">
                                {group.items.length}
                            </span>
                        </div>

                        <div class="tool-grid">
                            {#each group.items as item (item.id)}
                                {@const ModuleIcon = item.icon}

                                <button
                                    type="button"
                                    class="tool-card"
                                    onclick={() => openModule(item.id)}
                                    title={`Открыть: ${item.label}`}
                                >
                                    <span class="tool-icon">
                                        <ModuleIcon
                                            size={19}
                                            strokeWidth={1.8}
                                        />
                                    </span>

                                    <span class="tool-copy">
                                        <strong>{item.label}</strong>

                                        <small>
                                            {item.id === 'editor'
                                                ? 'Pawn и Visual Scripting'
                                                : item.id === 'compiler'
                                                    ? 'Сборка и диагностика'
                                                    : item.id === 'assets'
                                                        ? 'Модели, текстуры и ресурсы'
                                                        : item.id === 'map'
                                                            ? 'Работа с игровой картой'
                                                            : item.id === 'project'
                                                                ? 'Файлы и структура проекта'
                                                                : item.id === 'server'
                                                                    ? 'Управление SA-MP сервером'
                                                                    : item.id === 'cfg'
                                                                        ? 'Конфигурация сервера'
                                                                        : item.id === 'dialogs'
                                                                            ? 'Редактор игровых диалогов'
                                                                            : item.id === 'ui_builder'
                                                                                ? 'TextDraw и интерфейс'
                                                                                : item.id === 'accessories'
                                                                                    ? 'Аксессуары персонажей'
                                                                                    : 'Рабочий инструмент'}
                                        </small>
                                    </span>

                                    {#if item.badge}
                                        <span
                                            class="tool-badge"
                                            class:success={item.badgeTone === 'success'}
                                            class:warning={item.badgeTone === 'warning'}
                                        >
                                            {item.badge}
                                        </span>
                                    {/if}

                                    <ChevronRight
                                        class="tool-chevron"
                                        size={15}
                                        strokeWidth={1.9}
                                    />
                                </button>
                            {/each}
                        </div>
                    </div>
                {/each}

                <!-- SETTINGS -->

                <div class="tool-group settings-group">
                    <div class="tool-group-heading">
                        <span>ПЕРСОНАЛИЗАЦИЯ</span>

                        <span class="group-line"></span>
                    </div>

                    <button
                        type="button"
                        class="tool-card settings-card"
                        onclick={() => openModule(WORKSPACE_SETTINGS_MODULE.id)}
                    >
                        <span class="tool-icon">
                            <SettingsIcon size={19} strokeWidth={1.8} />
                        </span>

                        <span class="tool-copy">
                            <strong>Настройки приложения</strong>

                            <small>
                                Темы, параметры редактора и конфигурация
                            </small>
                        </span>

                        <ChevronRight
                            class="tool-chevron"
                            size={15}
                            strokeWidth={1.9}
                        />
                    </button>
                </div>
            </section>

            <!-- ============================================================= -->
            <!-- PROJECT HEALTH                                                 -->
            <!-- ============================================================= -->

            <aside class="dashboard-sidebar">

                <section class="health-panel">
                    <div class="panel-heading">
                        <div>
                            <span class="section-eyebrow">PROJECT HEALTH</span>

                            <h2>Состояние проекта</h2>
                        </div>

                        <span
                            class="health-indicator"
                            class:healthy={projectIsOpen && artifactStatus.tone === 'success'}
                        ></span>
                    </div>

                    {#if projectIsOpen}
                        <div class="health-row">
                            <div class="health-row-copy">
                                <strong>Generated Artifact Bundle</strong>

                                <small>
                                    Graph / Pawn Source / SourceMap
                                </small>
                            </div>

                            <span
                                class="health-state"
                                class:success={artifactStatus.tone === 'success'}
                                class:warning={artifactStatus.tone === 'warning'}
                                class:danger={artifactStatus.tone === 'danger'}
                            >
                                {artifactStatus.label}
                            </span>
                        </div>

                        <div class="health-divider"></div>

                        <div class="health-row">
                            <div class="health-row-copy">
                                <strong>Последняя компиляция</strong>

                                <small>
                                    Результат Pawn Compiler
                                </small>
                            </div>

                            <span
                                class="health-state"
                                class:success={compileStatus.tone === 'success'}
                                class:warning={compileStatus.tone === 'warning'}
                                class:danger={compileStatus.tone === 'danger'}
                            >
                                {compileStatus.label}
                            </span>
                        </div>

                        <div class="health-divider"></div>

                        <div class="health-row">
                            <div class="health-row-copy">
                                <strong>Структура проекта</strong>

                                <small>
                                    Индексированное дерево файлов
                                </small>
                            </div>

                            <span class="health-value">
                                {projectTreeStats.files + projectTreeStats.directories}
                            </span>
                        </div>

                        <div class="health-divider"></div>

                        <div class="health-row">
                            <div class="health-row-copy">
                                <strong>Последнее сохранение</strong>

                                <small>
                                    Состояние Project Store
                                </small>
                            </div>

                            <span class="health-save">
                                {saveStatusLabel}
                            </span>
                        </div>
                    {:else}
                        <div class="health-empty">
                            <div class="empty-indicator"></div>

                            <strong>Проект не подключён</strong>

                            <p>
                                Здесь появится информация о Generated Artifacts,
                                компиляции и файлах после открытия проекта.
                            </p>

                            <button
                                type="button"
                                onclick={() => openModule('project')}
                            >
                                Project Explorer

                                <ChevronRight size={14} />
                            </button>
                        </div>
                    {/if}
                </section>

                <!-- ========================================================= -->
                <!-- WORKSPACE NOTE                                             -->
                <!-- ========================================================= -->

                <section class="workspace-note">
                    <div class="note-topline">
                        <span class="note-mark"></span>

                        <span>WORKSPACE SESSION</span>
                    </div>

                    <h3>Твоя рабочая среда</h3>

                    <p>
                        HomeScreen — центральная панель Workspace.
                        Открывай инструменты, переключайся между вкладками
                        и возвращайся сюда после закрытия всех вкладок.
                    </p>

                    <div class="note-footer">
                        <span>SESSION READY</span>

                        <span class="note-version">SAMP ENGINE</span>
                    </div>
                </section>

            </aside>
        </div>

        <!-- ================================================================= -->
        <!-- FOOTER                                                             -->
        <!-- ================================================================= -->

        <footer class="dashboard-footer">
            <span>
                <span class="footer-dot"></span>
                WORKSPACE OPERATIONAL
            </span>

            <span>
                {projectIsOpen ? projectName : 'Без активного проекта'}
            </span>
        </footer>
    </div>
</div>

<style>
    /* =========================================================================
       DASHBOARD ROOT
       ========================================================================= */

    .home-dashboard {
        position: relative;

        display: block;

        width: 100%;
        height: 100%;
        min-width: 0;
        min-height: 0;

        overflow: auto;

        background: var(--bg-primary);

        scrollbar-width: thin;
        scrollbar-color: var(--border-strong) transparent;
    }

    .dashboard-background {
        position: absolute;

        top: 0;
        left: 0;
        right: 0;

        height: 390px;

        pointer-events: none;

        background:
            radial-gradient(
                ellipse at 12% 0%,
                color-mix(in srgb, var(--accent-primary) 10%, transparent),
                transparent 48%
            ),
            radial-gradient(
                ellipse at 88% 8%,
                color-mix(in srgb, var(--accent-primary) 5%, transparent),
                transparent 42%
            );

        opacity: 0.9;
    }

    .dashboard-content {
        position: relative;

        display: flex;
        flex-direction: column;

        width: min(1480px, 100%);

        min-height: 100%;

        margin: 0 auto;

        padding: 31px 34px 22px;

        gap: 23px;
    }

    /* =========================================================================
       HEADER
       ========================================================================= */

    .dashboard-header {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;

        gap: 24px;
    }

    .header-copy {
        min-width: 0;
    }

    .header-eyebrow {
        display: flex;
        align-items: center;

        gap: 9px;

        margin-bottom: 12px;

        color: var(--text-muted);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 1.25px;
    }

    .eyebrow-line {
        width: 20px;
        height: 2px;

        border-radius: 2px;

        background: var(--accent-primary);

        box-shadow: 0 0 10px var(--accent-glow);
    }

    .dashboard-header h1 {
        margin: 0;

        color: var(--text-primary);

        font-size: clamp(24px, 3vw, 33px);
        font-weight: 750;

        letter-spacing: -0.9px;
        line-height: 1.16;
    }

    .dashboard-header p {
        margin: 9px 0 0;

        color: var(--text-secondary);

        font-size: 12px;
        line-height: 1.6;
    }

    .header-actions {
        display: flex;
        align-items: flex-end;

        gap: 13px;
        flex-shrink: 0;
    }

    .workspace-state {
        display: flex;
        align-items: center;

        gap: 7px;

        height: 34px;

        padding: 0 10px;

        color: var(--text-muted);

        background: var(--bg-secondary);

        border: 1px solid var(--border-color);
        border-radius: 7px;

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.55px;
    }

    .state-indicator,
    .project-badge > span,
    .footer-dot {
        width: 7px;
        height: 7px;

        flex-shrink: 0;

        border-radius: 50%;

        background: var(--text-muted);
    }

    .state-indicator.online,
    .project-badge.connected > span,
    .footer-dot {
        background: #42bd83;

        box-shadow: 0 0 9px rgba(66, 189, 131, 0.35);
    }

    .primary-action {
        display: flex;
        align-items: center;
        justify-content: center;

        gap: 9px;

        min-width: 174px;
        height: 36px;

        padding: 0 12px;

        color: #14100c;

        background: var(--gradient-accent);

        border: 1px solid transparent;
        border-radius: 7px;

        box-shadow: 0 4px 16px var(--accent-glow);

        font-size: 11px;
        font-weight: 750;

        transition:
            transform 0.16s ease,
            box-shadow 0.16s ease,
            filter 0.16s ease;
    }

    .primary-action:hover {
        transform: translateY(-1px);

        filter: brightness(1.05);

        box-shadow: 0 6px 21px var(--accent-glow);
    }

    .primary-action:active {
        transform: translateY(0);
    }

    /* =========================================================================
       PROJECT OVERVIEW
       ========================================================================= */

    .project-overview {
        position: relative;

        display: flex;
        align-items: center;
        justify-content: space-between;

        min-height: 152px;

        padding: 21px 24px;

        overflow: hidden;

        background:
            linear-gradient(
                112deg,
                color-mix(in srgb, var(--accent-primary) 8%, var(--bg-secondary)),
                var(--bg-secondary) 55%
            );

        border: 1px solid var(--border-color);
        border-radius: 12px;

        box-shadow: 0 8px 26px rgba(0, 0, 0, 0.09);
    }

    .project-overview::after {
        position: absolute;

        top: -105px;
        right: 17%;

        width: 270px;
        height: 270px;

        content: '';

        border: 1px solid color-mix(in srgb, var(--accent-primary) 11%, transparent);
        border-radius: 50%;

        pointer-events: none;
    }

    .overview-main {
        position: relative;
        z-index: 1;

        min-width: 0;
        max-width: 75%;
    }

    .overview-heading {
        display: flex;
        align-items: center;

        gap: 11px;

        margin-bottom: 15px;
    }

    .overview-icon {
        display: grid;
        place-items: center;

        width: 37px;
        height: 37px;

        flex-shrink: 0;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border: 1px solid color-mix(in srgb, var(--accent-primary) 18%, transparent);
        border-radius: 9px;
    }

    .overview-heading > div:last-child {
        display: flex;
        flex-direction: column;

        gap: 3px;
    }

    .section-eyebrow {
        color: var(--accent-primary);

        font-size: 8px;
        font-weight: 850;

        letter-spacing: 1.05px;
    }

    .overview-caption {
        color: var(--text-muted);

        font-size: 10px;
    }

    .project-overview h2 {
        max-width: 100%;

        margin: 0;

        overflow: hidden;

        color: var(--text-primary);

        font-size: 20px;
        font-weight: 750;

        letter-spacing: -0.45px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .project-path {
        max-width: 100%;

        margin: 7px 0 0;

        overflow: hidden;

        color: var(--text-muted);

        font-family: var(--font-mono, monospace);
        font-size: 10px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .empty-project {
        max-width: 650px;

        white-space: normal;

        line-height: 1.6;
    }

    .main-script {
        display: flex;
        align-items: center;

        gap: 9px;

        margin-top: 12px;
    }

    .script-label {
        color: var(--text-muted);

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.65px;
    }

    .main-script code {
        max-width: min(520px, 55vw);

        overflow: hidden;

        color: var(--text-secondary);

        font-size: 10px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .overview-side {
        position: relative;
        z-index: 1;

        display: flex;
        flex-direction: column;
        align-items: flex-end;

        gap: 16px;

        flex-shrink: 0;
    }

    .project-badge {
        display: flex;
        align-items: center;

        gap: 7px;

        min-height: 26px;

        padding: 0 9px;

        border-radius: 6px;

        font-size: 9px;
        font-weight: 750;
    }

    .project-badge.connected {
        color: #64d49b;

        background: rgba(66, 189, 131, 0.09);

        border: 1px solid rgba(66, 189, 131, 0.18);
    }

    .project-badge.disconnected {
        color: var(--text-muted);

        background: var(--bg-elevated);

        border: 1px solid var(--border-color);
    }

    .text-action {
        display: flex;
        align-items: center;

        gap: 6px;

        padding: 6px 0;

        color: var(--accent-primary);

        background: transparent;

        font-size: 10px;
        font-weight: 700;

        transition: gap 0.15s ease;
    }

    .text-action:hover {
        gap: 10px;
    }

    /* =========================================================================
       METRICS
       ========================================================================= */

    .metrics-grid {
        display: grid;

        grid-template-columns: repeat(4, minmax(0, 1fr));

        gap: 11px;
    }

    .metric-card {
        display: flex;
        flex-direction: column;

        min-width: 0;
        min-height: 112px;

        padding: 14px 15px;

        background: var(--bg-secondary);

        border: 1px solid var(--border-color);
        border-radius: 9px;

        transition:
            border-color 0.15s ease,
            transform 0.15s ease;
    }

    .metric-card:hover {
        transform: translateY(-2px);

        border-color: var(--border-strong);
    }

    .metric-top {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 9px;
    }

    .metric-label {
        color: var(--text-muted);

        font-size: 8px;
        font-weight: 850;

        letter-spacing: 0.6px;
    }

    .metric-icon {
        display: grid;
        place-items: center;

        width: 27px;
        height: 27px;

        flex-shrink: 0;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border-radius: 7px;
    }

    .metric-value {
        display: block;

        margin-top: 9px;

        overflow: hidden;

        color: var(--text-primary);

        font-size: 21px;
        font-weight: 750;

        letter-spacing: -0.5px;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .metric-status {
        font-size: 14px;
        letter-spacing: -0.2px;
    }

    .metric-status.success {
        color: #55c98c;
    }

    .metric-status.warning {
        color: #e2b45e;
    }

    .metric-status.danger {
        color: #e67878;
    }

    .metric-save {
        font-size: 16px;
    }

    .metric-description {
        display: block;

        margin-top: 5px;

        overflow: hidden;

        color: var(--text-muted);

        font-size: 9px;
        line-height: 1.45;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* =========================================================================
       DASHBOARD COLUMNS
       ========================================================================= */

    .dashboard-columns {
        display: grid;

        grid-template-columns: minmax(0, 1.55fr) minmax(270px, 0.82fr);

        align-items: start;

        gap: 20px;
    }

    .tools-section,
    .dashboard-sidebar {
        min-width: 0;
    }

    .tools-section {
        display: flex;
        flex-direction: column;

        gap: 20px;
    }

    .section-heading {
        display: flex;
        align-items: flex-end;
        justify-content: space-between;

        gap: 12px;

        margin-bottom: 2px;
    }

    .section-heading h2 {
        margin: 5px 0 0;

        color: var(--text-primary);

        font-size: 17px;
        font-weight: 750;

        letter-spacing: -0.3px;
    }

    .section-heading p {
        margin: 5px 0 0;

        color: var(--text-muted);

        font-size: 10px;
        line-height: 1.5;
    }

    .section-count {
        padding: 5px 7px;

        color: var(--text-muted);

        background: var(--bg-secondary);

        border: 1px solid var(--border-color);
        border-radius: 5px;

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.5px;
    }

    /* =========================================================================
       TOOL GROUPS
       ========================================================================= */

    .tool-group {
        display: flex;
        flex-direction: column;

        gap: 9px;
    }

    .tool-group-heading {
        display: flex;
        align-items: center;

        gap: 9px;

        color: var(--text-muted);

        font-size: 8px;
        font-weight: 850;

        letter-spacing: 0.85px;
    }

    .group-line {
        height: 1px;

        flex: 1;

        background: var(--border-color);
    }

    .group-count {
        color: var(--text-muted);

        font-size: 8px;
        font-weight: 700;

        font-variant-numeric: tabular-nums;
    }

    .tool-grid {
        display: grid;

        grid-template-columns: repeat(2, minmax(0, 1fr));

        gap: 8px;
    }

    .tool-card {
        display: flex;
        align-items: center;

        min-width: 0;
        min-height: 62px;

        gap: 11px;

        padding: 10px 11px;

        color: var(--text-primary);

        background: var(--bg-secondary);

        border: 1px solid var(--border-color);
        border-radius: 8px;

        text-align: left;

        transition:
            background 0.15s ease,
            border-color 0.15s ease,
            transform 0.15s ease,
            box-shadow 0.15s ease;
    }

    .tool-card:hover {
        transform: translateY(-1px);

        background: var(--bg-elevated);

        border-color: color-mix(in srgb, var(--accent-primary) 43%, var(--border-color));

        box-shadow: 0 5px 15px rgba(0, 0, 0, 0.08);
    }

    .tool-card:focus-visible,
    .primary-action:focus-visible,
    .text-action:focus-visible,
    .health-empty button:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .tool-icon {
        display: grid;
        place-items: center;

        width: 38px;
        height: 38px;

        flex-shrink: 0;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border: 1px solid color-mix(in srgb, var(--accent-primary) 13%, transparent);
        border-radius: 8px;

        transition:
            background 0.15s ease,
            color 0.15s ease;
    }

    .tool-card:hover .tool-icon {
        color: var(--text-primary);

        background: color-mix(in srgb, var(--accent-primary) 19%, var(--bg-elevated));
    }

    .tool-copy {
        display: flex;
        flex-direction: column;

        min-width: 0;
        flex: 1;

        gap: 4px;
    }

    .tool-copy strong {
        overflow: hidden;

        color: var(--text-primary);

        font-size: 10px;
        font-weight: 750;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .tool-copy small {
        overflow: hidden;

        color: var(--text-muted);

        font-size: 9px;
        line-height: 1.35;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .tool-badge {
        flex-shrink: 0;

        padding: 4px 5px;

        border-radius: 4px;

        font-size: 7px;
        font-weight: 850;

        letter-spacing: 0.45px;
    }

    .tool-badge.success {
        color: #63d49c;

        background: rgba(66, 189, 131, 0.1);
    }

    .tool-badge.warning {
        color: #e1b45e;

        background: rgba(226, 180, 94, 0.11);
    }

    .tool-chevron {
        flex-shrink: 0;

        color: var(--text-muted);

        opacity: 0.55;

        transition:
            color 0.15s ease,
            transform 0.15s ease,
            opacity 0.15s ease;
    }

    .tool-card:hover .tool-chevron {
        transform: translateX(2px);

        color: var(--accent-primary);

        opacity: 1;
    }

    .settings-group {
        margin-top: 1px;
    }

    .settings-card {
        width: 100%;
    }

    /* =========================================================================
       PROJECT HEALTH PANEL
       ========================================================================= */

    .dashboard-sidebar {
        display: flex;
        flex-direction: column;

        gap: 13px;
    }

    .health-panel {
        padding: 16px;

        background: var(--bg-secondary);

        border: 1px solid var(--border-color);
        border-radius: 10px;
    }

    .panel-heading {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 10px;

        margin-bottom: 17px;
    }

    .panel-heading h2 {
        margin: 5px 0 0;

        color: var(--text-primary);

        font-size: 14px;
        font-weight: 750;
    }

    .health-indicator {
        width: 9px;
        height: 9px;

        flex-shrink: 0;

        background: var(--text-muted);

        border-radius: 50%;
    }

    .health-indicator.healthy {
        background: #42bd83;

        box-shadow: 0 0 10px rgba(66, 189, 131, 0.45);
    }

    .health-row {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 12px;

        min-width: 0;

        padding: 4px 0;
    }

    .health-row-copy {
        display: flex;
        flex-direction: column;

        min-width: 0;

        gap: 4px;
    }

    .health-row-copy strong {
        color: var(--text-primary);

        font-size: 10px;
        font-weight: 700;
    }

    .health-row-copy small {
        color: var(--text-muted);

        font-size: 8px;
        line-height: 1.4;
    }

    .health-state {
        max-width: 115px;

        flex-shrink: 0;

        overflow: hidden;

        color: var(--text-muted);

        font-size: 8px;
        font-weight: 800;

        text-align: right;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .health-state.success {
        color: #55c98c;
    }

    .health-state.warning {
        color: #e2b45e;
    }

    .health-state.danger {
        color: #e67878;
    }

    .health-value {
        color: var(--text-primary);

        font-size: 12px;
        font-weight: 800;

        font-variant-numeric: tabular-nums;
    }

    .health-save {
        max-width: 110px;

        overflow: hidden;

        color: var(--text-secondary);

        font-size: 8px;

        text-align: right;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .health-divider {
        height: 1px;

        margin: 10px 0;

        background: var(--border-color);
    }

    .health-empty {
        display: flex;
        flex-direction: column;
        align-items: flex-start;

        padding: 9px 0 2px;

        gap: 10px;
    }

    .empty-indicator {
        width: 28px;
        height: 3px;

        border-radius: 3px;

        background: var(--border-strong);
    }

    .health-empty strong {
        color: var(--text-primary);

        font-size: 11px;
        font-weight: 750;
    }

    .health-empty p {
        margin: 0;

        color: var(--text-muted);

        font-size: 9px;
        line-height: 1.6;
    }

    .health-empty button {
        display: flex;
        align-items: center;

        gap: 6px;

        margin-top: 3px;
        padding: 7px 9px;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border: 1px solid color-mix(in srgb, var(--accent-primary) 17%, transparent);
        border-radius: 6px;

        font-size: 9px;
        font-weight: 750;
    }

    .health-empty button:hover {
        background: color-mix(in srgb, var(--accent-primary) 16%, var(--bg-elevated));
    }

    /* =========================================================================
       WORKSPACE NOTE
       ========================================================================= */

    .workspace-note {
        position: relative;

        display: flex;
        flex-direction: column;

        min-height: 176px;

        padding: 17px;

        overflow: hidden;

        background:
            linear-gradient(
                145deg,
                color-mix(in srgb, var(--accent-primary) 9%, var(--bg-secondary)),
                var(--bg-secondary) 66%
            );

        border: 1px solid color-mix(in srgb, var(--accent-primary) 18%, var(--border-color));
        border-radius: 10px;
    }

    .workspace-note::after {
        position: absolute;

        right: -32px;
        bottom: -72px;

        width: 160px;
        height: 160px;

        content: '';

        border: 1px solid color-mix(in srgb, var(--accent-primary) 13%, transparent);
        border-radius: 50%;

        pointer-events: none;
    }

    .note-topline {
        display: flex;
        align-items: center;

        gap: 7px;

        color: var(--text-muted);

        font-size: 8px;
        font-weight: 850;

        letter-spacing: 0.75px;
    }

    .note-mark {
        width: 6px;
        height: 6px;

        background: var(--accent-primary);

        border-radius: 2px;

        box-shadow: 0 0 9px var(--accent-glow);
    }

    .workspace-note h3 {
        margin: 17px 0 7px;

        color: var(--text-primary);

        font-size: 14px;
        font-weight: 750;
    }

    .workspace-note p {
        max-width: 340px;

        margin: 0;

        color: var(--text-secondary);

        font-size: 9px;
        line-height: 1.65;
    }

    .note-footer {
        position: relative;
        z-index: 1;

        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 10px;

        margin-top: auto;
        padding-top: 18px;

        color: var(--text-muted);

        font-size: 7px;
        font-weight: 850;

        letter-spacing: 0.75px;
    }

    .note-version {
        color: var(--accent-primary);
    }

    /* =========================================================================
       FOOTER
       ========================================================================= */

    .dashboard-footer {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 12px;

        margin-top: auto;
        padding-top: 13px;

        color: var(--text-muted);

        border-top: 1px solid var(--border-color);

        font-size: 8px;
        font-weight: 750;

        letter-spacing: 0.55px;
    }

    .dashboard-footer > span:first-child {
        display: flex;
        align-items: center;

        gap: 7px;
    }

    .dashboard-footer > span:last-child {
        max-width: 45%;

        overflow: hidden;

        font-weight: 550;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 1120px) {
        .dashboard-content {
            padding: 25px 22px 18px;
        }

        .dashboard-columns {
            grid-template-columns: minmax(0, 1.3fr) minmax(245px, 0.8fr);
            gap: 14px;
        }

        .tool-grid {
            grid-template-columns: 1fr;
        }

        .metrics-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }
    }

    @media (max-width: 780px) {
        .dashboard-content {
            gap: 17px;
            padding: 20px 15px 15px;
        }

        .dashboard-header {
            align-items: flex-start;
            flex-direction: column;
        }

        .header-actions {
            width: 100%;

            align-items: center;
            justify-content: space-between;
        }

        .dashboard-columns {
            grid-template-columns: 1fr;
        }

        .tool-grid {
            grid-template-columns: repeat(2, minmax(0, 1fr));
        }

        .dashboard-sidebar {
            display: grid;
            grid-template-columns: repeat(2, minmax(0, 1fr));
            align-items: stretch;
        }
    }

    @media (max-width: 540px) {
        .project-overview {
            align-items: flex-start;
            flex-direction: column;

            gap: 17px;

            padding: 17px;
        }

        .overview-main {
            max-width: 100%;
        }

        .overview-side {
            width: 100%;

            align-items: flex-start;
            flex-direction: row;
            justify-content: space-between;
        }

        .tool-grid,
        .metrics-grid,
        .dashboard-sidebar {
            grid-template-columns: 1fr;
        }

        .workspace-state {
            display: none;
        }

        .header-actions {
            justify-content: flex-end;
        }

        .main-script code {
            max-width: 55vw;
        }

        .dashboard-footer {
            align-items: flex-start;
            flex-direction: column;
        }

        .dashboard-footer > span:last-child {
            max-width: 100%;
        }
    }

    @media (prefers-reduced-motion: reduce) {
        .primary-action,
        .metric-card,
        .tool-card,
        .tool-icon,
        .tool-chevron,
        .text-action {
            transition-duration: 0.01ms;
        }

        .primary-action:hover,
        .metric-card:hover,
        .tool-card:hover {
            transform: none;
        }
    }
</style>