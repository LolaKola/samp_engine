
<script lang="ts">
    import { activeModule } from '$lib/stores/app';
    import Heart from '@lucide/svelte/icons/heart';
    import {
        SAMP_ENGINE_GITHUB_URL,
        SAMP_ENGINE_HELP_URL,
        openSampEngineExternalLink,
        type SampEngineExternalLink
    } from '$lib/utils/external-links';

    import {
        workspaceLayoutState,
        SIDEBAR_COMPACT_THRESHOLD
    } from '$lib/stores/workspace-layout.svelte';

    import {
        openWorkspaceTab
    } from '$lib/stores/workspace-layout.svelte';

    import {
        WORKSPACE_NAV_GROUPS,
        WORKSPACE_SETTINGS_MODULE
    } from '$lib/workspace/modules';

    // Svelte 5 автоматически подписывается на store.
    let active = $derived($activeModule);

    // Компактный режим активируется при сужении Sidebar.
    let compact = $derived(
        workspaceLayoutState.sidebarWidth <= SIDEBAR_COMPACT_THRESHOLD
    );

    // На HomeScreen ни один рабочий модуль не выделяется.
    let hasActiveWorkspaceTab = $derived(
        workspaceLayoutState.openTabs.length > 0
    );

    const SettingsIcon = WORKSPACE_SETTINGS_MODULE.icon;

    /** Открывает внешнюю ссылку в браузере операционной системы. */
    function openExternalLink(url: SampEngineExternalLink): void {
        void openSampEngineExternalLink(url).catch((error: unknown) => {
            console.error('Не удалось открыть внешнюю ссылку Samp Engine:', error);
        });
    }
</script>

<nav
    class="sidebar"
    class:compact={compact}
    aria-label="Основная навигация Samp Engine"
>
    <div class="navigation-heading">
        <span class="navigation-indicator"></span>

        <span>WORKSPACE</span>
    </div>

    {#each WORKSPACE_NAV_GROUPS as group (group.title)}
        <section class="group" aria-label={group.title}>
            <div class="section-label">
                <span>{group.title}</span>
            </div>

            <div class="navigation-items">
                {#each group.items as item (item.id)}
                    {@const Icon = item.icon}

                    <button
                        type="button"
                        class="nav-item"
                        class:active={hasActiveWorkspaceTab && active === item.id}
                        aria-label={item.label}
                        title={item.label}
                        aria-current={
                            hasActiveWorkspaceTab && active === item.id
                                ? 'page'
                                : undefined
                        }
                        onclick={() => openWorkspaceTab(item.id)}
                    >
                        <span class="icon-wrap">
                            <Icon
                                size={17}
                                strokeWidth={1.8}
                            />
                        </span>

                        <span class="label">
                            {item.label}
                        </span>

                        {#if item.badge}
                            <span
                                class="badge"
                                class:success={item.badgeTone === 'success'}
                                class:warning={item.badgeTone === 'warning'}
                            >
                                {item.badge}
                            </span>
                        {/if}
                    </button>
                {/each}
            </div>
        </section>
    {/each}

    <div class="sidebar-spacer"></div>

    <div class="sidebar-bottom">
        <div class="bottom-divider"></div>

        <button
            type="button"
            class="nav-item settings-item"
            class:active={
                workspaceLayoutState.openTabs.length > 0 &&
                active === WORKSPACE_SETTINGS_MODULE.id
            }
            aria-label={WORKSPACE_SETTINGS_MODULE.label}
            title={WORKSPACE_SETTINGS_MODULE.label}
            aria-current={
                workspaceLayoutState.openTabs.length > 0 &&
                active === WORKSPACE_SETTINGS_MODULE.id
                    ? 'page'
                    : undefined
            }
            onclick={() => openWorkspaceTab(WORKSPACE_SETTINGS_MODULE.id)}
        >
            <span class="icon-wrap">
                <SettingsIcon
                    size={17}
                    strokeWidth={1.8}
                />
            </span>

            <span class="label">
                {WORKSPACE_SETTINGS_MODULE.label}
            </span>
        </button>

        <!-- Только GitHub и Помочь располагаются в одной горизонтальной строке. -->
        <div class="social-actions" aria-label="Ссылки на проект">
            <button
                type="button"
                class="nav-item social-item"
                aria-label="GitHub"
                title="Открыть GitHub репозиторий"
                onclick={() => openExternalLink(SAMP_ENGINE_GITHUB_URL)}
            >
                <span class="social-icon github-icon">
<svg
                    class="github-icon"
                    width="16"
                    height="16"
                    viewBox="0 0 24 24"
                    fill="currentColor"
                    aria-hidden="true"
                >
                    <path d="M12 .297a12 12 0 0 0-3.79 23.385c.6.111.82-.261.82-.577v-2.234c-3.338.726-4.043-1.416-4.043-1.416-.546-1.387-1.333-1.756-1.333-1.756-1.089-.745.083-.729.083-.729 1.205.084 1.839 1.237 1.839 1.237 1.07 1.834 2.807 1.304 3.492.997.108-.776.418-1.305.762-1.605-2.665-.304-5.467-1.333-5.467-5.931 0-1.311.469-2.381 1.236-3.221-.124-.303-.536-1.524.117-3.176 0 0 1.008-.322 3.301 1.23A11.5 11.5 0 0 1 12 5.8c1.02.005 2.047.138 3.006.404 2.291-1.552 3.297-1.23 3.297-1.23.655 1.652.243 2.873.12 3.176.77.84 1.235 1.91 1.235 3.221 0 4.61-2.807 5.624-5.479 5.921.43.372.823 1.102.823 2.222v3.293c0 .319.216.694.825.576A12.005 12.005 0 0 0 12 .297z" />
                </svg>
                </span>
                <span class="label">GitHub</span>
            </button>

            <button
                type="button"
                class="nav-item social-item"
                aria-label="Помочь"
                title="Как помочь проекту"
                onclick={() => openExternalLink(SAMP_ENGINE_HELP_URL)}
            >
                <span class="social-icon heart-icon">
                    <Heart size={16} strokeWidth={2.2} />
                </span>
                <span class="label">Помочь</span>
            </button>
        </div>

        <div class="sidebar-footer">
            <span class="footer-dot"></span>
            <span>Samp Engine</span>
            <span class="footer-version">0.1.4</span>
        </div>
    </div>
</nav>

<style>
    .sidebar {
        display: flex;
        flex-direction: column;

        /* Размером управляет внешний Workspace Sidebar Viewport. */
        flex: 1 1 auto;

        width: 100%;
        min-width: 0;
        min-height: 0;

        padding: 14px 10px 9px;

        overflow-x: hidden;
        overflow-y: auto;

        background:
            linear-gradient(
                180deg,
                rgba(19, 26, 36, 0.98),
                rgba(15, 21, 29, 0.98)
            );

        border-right: 1px solid var(--border-soft);
    }

    /* -------------------------------------------------------------------------
       NAVIGATION HEADER
       ------------------------------------------------------------------------- */

    .navigation-heading {
        display: flex;
        align-items: center;

        gap: 9px;

        padding: 3px 11px 16px;

        color: var(--text-muted);

        font-size: 9px;
        font-weight: 800;

        letter-spacing: 1.25px;
    }

    .navigation-indicator {
        width: 7px;
        height: 7px;

        background: var(--accent);

        border-radius: 50%;

        box-shadow:
            0 0 0 3px var(--accent-soft),
            0 0 12px var(--accent-glow);
    }

    /* -------------------------------------------------------------------------
       NAVIGATION GROUPS
       ------------------------------------------------------------------------- */

    .group {
        margin-bottom: 19px;
    }

    .section-label {
        display: flex;
        align-items: center;

        padding: 0 11px 8px;

        color: var(--text-muted);

        font-size: 10px;
        font-weight: 650;

        letter-spacing: 0.25px;
    }

    .navigation-items {
        display: flex;
        flex-direction: column;

        gap: 3px;
    }

    /* -------------------------------------------------------------------------
       NAVIGATION ITEM
       ------------------------------------------------------------------------- */

    .nav-item {
        position: relative;

        display: flex;
        align-items: center;

        gap: 10px;

        width: 100%;
        min-height: 37px;

        padding: 0 10px;

        color: var(--text-dim);

        background: transparent;

        border: 1px solid transparent;
        border-radius: 8px;

        text-align: left;
    }

    .nav-item:hover {
        color: var(--text);

        background: rgba(255, 255, 255, 0.045);

        border-color: rgba(255, 255, 255, 0.035);

        transform: none;
    }

    .nav-item.active {
        color: #fff;

        background:
            linear-gradient(
                100deg,
                rgba(242, 138, 69, 0.16),
                rgba(242, 138, 69, 0.055)
            );

        border-color: rgba(242, 138, 69, 0.19);
    }

    .nav-item.active::before {
        position: absolute;

        top: 8px;
        bottom: 8px;
        left: -1px;

        width: 3px;

        content: '';

        background: var(--gradient-accent);

        border-radius: 0 4px 4px 0;

        box-shadow: 0 0 12px var(--accent-glow);
    }

    .icon-wrap {
        display: grid;
        place-items: center;

        width: 20px;
        height: 20px;

        flex-shrink: 0;

        color: var(--text-muted);
    }

    .nav-item:hover .icon-wrap {
        color: var(--text);
    }

    .nav-item.active .icon-wrap {
        color: var(--accent);
    }

    .icon-wrap :global(svg) {
        flex-shrink: 0;
    }

    .label {
        flex: 1;

        min-width: 0;

        overflow: hidden;

        font-size: 12px;
        font-weight: 550;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    /* -------------------------------------------------------------------------
       BADGES
       ------------------------------------------------------------------------- */

    .badge {
        display: inline-flex;
        align-items: center;
        justify-content: center;

        flex-shrink: 0;

        padding: 2px 6px;

        border: 1px solid transparent;
        border-radius: 999px;

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.45px;
    }

    .badge.success {
        color: var(--success);
        background: var(--success-soft);
        border-color: rgba(69, 214, 160, 0.22);
    }

    .badge.warning {
        color: var(--warning);
        background: var(--warning-soft);
        border-color: rgba(232, 173, 80, 0.22);
    }

    /* -------------------------------------------------------------------------
       BOTTOM AREA
       ------------------------------------------------------------------------- */

    .sidebar-spacer {
        flex: 1;
        min-height: 20px;
    }

    .sidebar-bottom {
        display: flex;
        flex-direction: column;

        gap: 8px;
    }

    .bottom-divider {
        height: 1px;
        margin: 0 5px 5px;

        background:
            linear-gradient(
                90deg,
                transparent,
                var(--border),
                transparent
            );
    }

    .settings-item {
        min-height: 39px;
    }

    /* Две внешние кнопки всегда образуют одну горизонтальную строку. */
    .social-actions {
        display: flex;
        align-items: stretch;
        gap: 6px;
        min-width: 0;
    }

    .social-item {
        display: flex;
        flex: 1 1 0;
        align-items: center;
        justify-content: center;
        gap: 6px;
        min-width: 0;
        min-height: 35px;
        padding: 0 6px;
        color: var(--text-dim);
        border-color: var(--border-soft);
        background: rgba(255, 255, 255, 0.025);
    }

    .social-item .label {
        flex: 0 1 auto;
        font-size: 10px;
    }

    .social-icon {
        display: grid;
        flex: 0 0 17px;
        place-items: center;
        width: 17px;
        height: 17px;
    }

    .github-icon {
        color: #ffffff;
    }

    .heart-icon {
        color: #ef4444;
    }

    .sidebar-footer {
        display: flex;
        align-items: center;

        gap: 7px;

        padding: 10px 11px 3px;

        color: var(--text-muted);

        font-size: 9px;
        font-weight: 550;
    }

    .footer-dot {
        width: 6px;
        height: 6px;

        background: var(--success);

        border-radius: 50%;

        box-shadow: 0 0 8px rgba(69, 214, 160, 0.4);
    }

    .footer-version {
        margin-left: auto;

        color: var(--text-disabled);

        font-family: var(--font-mono);
        font-size: 9px;
    }

    /* =========================================================================
    COMPACT SIDEBAR
    ========================================================================= */

    /*
    * При ширине до SIDEBAR_COMPACT_THRESHOLD:
    * - скрываются подписи;
    * - скрываются названия секций;
    * - скрываются бейджи;
    * - навигация превращается в вертикальную колонку иконок.
    *
    * Кнопки сохраняют доступность через aria-label и title.
    */

    .sidebar.compact {
        padding: 14px 5px 9px;
    }

    /* Заголовок превращается в небольшой индикатор. */
    .sidebar.compact .navigation-heading {
        justify-content: center;

        gap: 0;

        padding: 3px 0 16px;
    }

    .sidebar.compact .navigation-heading > span:last-child {
        display: none;
    }

    /* Названия групп больше не занимают место. */
    .sidebar.compact .section-label {
        display: none;
    }

    .sidebar.compact .group {
        margin-bottom: 14px;
    }

    /* Все кнопки выравниваются по центру. */
    .sidebar.compact .nav-item {
        justify-content: center;

        gap: 0;

        width: 100%;
        min-height: 42px;

        padding: 0;
    }

    /* Подписи и бейджи скрываются. */
    .sidebar.compact .label,
    .sidebar.compact .badge {
        display: none;
    }

    /* Иконки центрируются. */
    .sidebar.compact .icon-wrap {
        display: grid;

        width: 20px;
        height: 20px;

        margin: 0 auto;
    }

    /* Активный индикатор остаётся видимым. */
    .sidebar.compact .nav-item.active::before {
        left: -5px;
    }

    /* Settings остаётся полноценной кнопкой. */
    .sidebar.compact .settings-item {
        justify-content: center;

        min-height: 42px;
    }

    /* GitHub и Помочь остаются горизонтальной парой и в компактном режиме. */
    .sidebar.compact .social-actions {
        flex-direction: row;
        gap: 4px;
    }

    .sidebar.compact .social-item {
        flex: 1 1 0;
        justify-content: center;
        min-height: 39px;
        padding: 0;
    }

    .sidebar.compact .social-item .social-icon {
        margin: 0;
    }

    /* Нижний статус превращается в один индикатор. */
    .sidebar.compact .sidebar-footer {
        justify-content: center;

        padding: 10px 0 3px;
    }

    .sidebar.compact .sidebar-footer > span:not(.footer-dot) {
        display: none;
    }

    .sidebar.compact .sidebar-bottom {
        gap: 8px;
    }

    /* -------------------------------------------------------------------------
       RESPONSIVE
       ------------------------------------------------------------------------- */

    @media (max-width: 900px) {
        .sidebar {
            flex-basis: 190px;
            width: 190px;
        }
    }
</style>