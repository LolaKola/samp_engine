
<script lang="ts">
    import {
        THEMES
    } from '$lib/themes';

    import {
        setTheme,
        themeState
    } from '$lib/stores/theme.store.svelte';

    import type {
        ThemeGroup,
        ThemeId
    } from '$lib/types/theme.types';

    import Palette from '@lucide/svelte/icons/palette';
    import Check from '@lucide/svelte/icons/check';
    import Sparkles from '@lucide/svelte/icons/sparkles';

    // =========================================================================
    // FILTERS
    // =========================================================================

    type ThemeFilter = ThemeGroup | 'all';

    const FILTERS: {
        id: ThemeFilter;
        label: string;
    }[] = [
        { id: 'all', label: 'Все' },
        { id: 'classic', label: 'Классические' },
        { id: 'glass', label: 'Glass' },
        { id: 'neon', label: 'Neon' },
        { id: 'nature', label: 'Природа' },
        { id: 'gradient', label: 'Градиенты' }
    ];

    const GROUP_LABELS: Record<ThemeGroup, string> = {
        classic: 'CLASSIC',
        glass: 'GLASS',
        neon: 'NEON',
        nature: 'NATURE',
        gradient: 'GRADIENT'
    };

    // =========================================================================
    // REACTIVE STATE
    // =========================================================================

    let activeFilter = $state<ThemeFilter>('all');

    let filteredThemes = $derived(
        activeFilter === 'all'
            ? THEMES
            : THEMES.filter(
                (theme) => theme.group === activeFilter
            )
    );

    let currentTheme = $derived(
        THEMES.find(
            (theme) => theme.id === themeState.current
        ) ?? THEMES[1]
    );

    // =========================================================================
    // ACTIONS
    // =========================================================================

    function selectTheme(id: ThemeId): void {
        setTheme(id);
    }
</script>

<section class="theme-selector">
    <!-- ================================================================= -->
    <!-- HEADER                                                            -->
    <!-- ================================================================= -->

    <div class="selector-header">
        <div class="selector-icon">
            <Palette size={18} strokeWidth={1.8} />
        </div>

        <div class="selector-heading">
            <div class="heading-line">
                <h3>Оформление приложения</h3>

                <span class="theme-count">
                    {THEMES.length} THEMES
                </span>
            </div>

            <p>
                Выбери визуальную тему для всего Samp Engine.
                Изменения применяются сразу.
            </p>
        </div>
    </div>

    <!-- ================================================================= -->
    <!-- CURRENT THEME                                                     -->
    <!-- ================================================================= -->

    <div class="current-theme">
        <div
            class="current-preview"
            style={`
                --preview-bg: ${currentTheme.colors.bgPrimary};
                --preview-surface: ${currentTheme.colors.bgSecondary};
                --preview-accent: ${currentTheme.colors.accentPrimary};
                --preview-secondary: ${currentTheme.colors.accentSecondary};
            `}
        >
            <div class="preview-topbar">
                <span></span>
                <span></span>
                <span></span>
            </div>

            <div class="preview-content">
                <div class="preview-sidebar"></div>

                <div class="preview-main">
                    <div class="preview-line"></div>
                    <div class="preview-line short"></div>

                    <div class="preview-action"></div>
                </div>
            </div>
        </div>

        <div class="current-meta">
            <span class="current-label">
                ТЕКУЩАЯ ТЕМА
            </span>

            <strong>
                {currentTheme.name}
            </strong>

            <span class="current-description">
                {currentTheme.description}
            </span>
        </div>

        <div class="current-mark">
            <Check size={17} />
        </div>
    </div>

    <!-- ================================================================= -->
    <!-- FILTERS                                                           -->
    <!-- ================================================================= -->

    <div class="filter-header">
        <span>Библиотека тем</span>

        <span class="filter-count">
            {filteredThemes.length} доступно
        </span>
    </div>

    <div class="filters" aria-label="Категории тем">
        {#each FILTERS as filter (filter.id)}
            <button
                type="button"
                class="filter-button"
                class:active={activeFilter === filter.id}
                aria-pressed={activeFilter === filter.id}
                onclick={() => (activeFilter = filter.id)}
            >
                {filter.label}
            </button>
        {/each}
    </div>

    <!-- ================================================================= -->
    <!-- THEME GRID                                                        -->
    <!-- ================================================================= -->

    <div class="theme-grid">
        {#each filteredThemes as theme (theme.id)}
            <button
                type="button"
                class="theme-card"
                class:active={themeState.current === theme.id}
                aria-pressed={themeState.current === theme.id}
                aria-label={`Выбрать тему ${theme.name}`}
                onclick={() => selectTheme(theme.id)}
            >
                <div
                    class="theme-preview"
                    style={`
                        --preview-bg: ${theme.colors.bgPrimary};
                        --preview-surface: ${theme.colors.bgSecondary};
                        --preview-tertiary: ${theme.colors.bgTertiary};
                        --preview-text: ${theme.colors.textPrimary};
                        --preview-accent: ${theme.colors.accentPrimary};
                        --preview-secondary: ${theme.colors.accentSecondary};
                    `}
                >
                    <div class="mini-window">
                        <div class="mini-topbar">
                            <span></span>
                            <span></span>
                            <span></span>
                        </div>

                        <div class="mini-body">
                            <div class="mini-sidebar">
                                <span></span>
                                <span></span>
                                <span></span>
                            </div>

                            <div class="mini-content">
                                <div class="mini-heading"></div>

                                <div class="mini-row"></div>
                                <div class="mini-row short"></div>

                                <div class="mini-button"></div>
                            </div>
                        </div>
                    </div>

                    <div class="preview-swatches">
                        <span class="swatch-primary"></span>
                        <span class="swatch-secondary"></span>
                        <span class="swatch-tertiary"></span>
                    </div>

                    {#if themeState.current === theme.id}
                        <div class="selected-indicator">
                            <Check size={13} strokeWidth={2.5} />
                        </div>
                    {/if}

                    {#if theme.effects.kind === 'neon'}
                        <div class="effect-mark neon-mark">
                            <Sparkles size={11} />
                        </div>
                    {:else if theme.effects.kind === 'glass'}
                        <div class="effect-mark glass-mark">
                            GLASS
                        </div>
                    {:else if theme.effects.kind === 'gradient'}
                        <div class="effect-mark gradient-mark">
                            GRADIENT
                        </div>
                    {/if}
                </div>

                <div class="theme-card-info">
                    <div class="theme-name-row">
                        <strong>{theme.name}</strong>

                        <span class="theme-group">
                            {GROUP_LABELS[theme.group]}
                        </span>
                    </div>

                    <span class="theme-description">
                        {theme.description}
                    </span>
                </div>
            </button>
        {/each}
    </div>

    <!-- ================================================================= -->
    <!-- FOOTER                                                            -->
    <!-- ================================================================= -->

    <div class="selector-footer">
        <span class="footer-dot"></span>

        <span>
            Выбор сохраняется автоматически
        </span>

        <span class="footer-storage">
            LOCAL
        </span>
    </div>
</section>

<style>
    /* =========================================================================
       MAIN CONTAINER
       ========================================================================= */

    .theme-selector {
        display: flex;
        flex-direction: column;

        gap: 16px;

        min-width: 0;
        padding: 18px;

        background:
            linear-gradient(
                145deg,
                color-mix(in srgb, var(--bg-secondary) 94%, var(--accent-primary)),
                var(--bg-secondary)
            );

        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);

        box-shadow: var(--shadow-sm);
    }

    /* =========================================================================
       HEADER
       ========================================================================= */

    .selector-header {
        display: flex;
        align-items: flex-start;

        gap: 12px;
    }

    .selector-icon {
        display: grid;
        place-items: center;

        width: 38px;
        height: 38px;

        flex-shrink: 0;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border: 1px solid var(--glass-border);
        border-radius: 10px;
    }

    .selector-heading {
        flex: 1;
        min-width: 0;
    }

    .heading-line {
        display: flex;
        align-items: center;
        flex-wrap: wrap;

        gap: 8px;
    }

    .selector-heading h3 {
        color: var(--text-primary);

        font-size: 13px;
        font-weight: 700;
    }

    .selector-heading p {
        margin-top: 4px;

        color: var(--text-secondary);

        font-size: 11px;
        line-height: 1.5;
    }

    .theme-count {
        padding: 2px 6px;

        color: var(--accent-primary);

        background: var(--accent-soft);

        border-radius: 4px;

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.5px;
    }

    /* =========================================================================
       CURRENT THEME PREVIEW
       ========================================================================= */

    .current-theme {
        position: relative;

        display: flex;
        align-items: center;

        gap: 14px;

        min-width: 0;
        padding: 11px;

        background: var(--bg-tertiary);

        border: 1px solid var(--border-color);
        border-radius: var(--radius);

    }

    .current-preview {
        width: 94px;
        height: 62px;

        flex-shrink: 0;

        overflow: hidden;

        background: var(--preview-bg);

        border: 1px solid var(--preview-accent);
        border-radius: 7px;
    }

    .preview-topbar {
        display: flex;
        align-items: center;

        gap: 3px;

        height: 12px;
        padding: 0 5px;

        background: var(--preview-surface);
    }

    .preview-topbar span,
    .mini-topbar span {
        width: 4px;
        height: 4px;

        background: var(--preview-accent);
        border-radius: 50%;
    }

    .preview-content {
        display: flex;
        height: calc(100% - 12px);
    }

    .preview-sidebar {
        width: 22px;
        background: var(--preview-surface);
    }

    .preview-main {
        display: flex;
        flex: 1;
        flex-direction: column;

        gap: 4px;

        padding: 7px;
    }

    .preview-line {
        width: 75%;
        height: 3px;

        background: var(--preview-text);
        opacity: 0.56;

        border-radius: 3px;
    }

    .preview-line.short {
        width: 47%;
        opacity: 0.3;
    }

    .preview-action {
        width: 24px;
        height: 7px;

        margin-top: auto;

        background: var(--preview-accent);

        border-radius: 3px;
    }

    .current-meta {
        display: flex;
        flex-direction: column;

        gap: 3px;

        flex: 1;
        min-width: 0;
    }

    .current-label {
        color: var(--text-muted);

        font-size: 8px;
        font-weight: 800;

        letter-spacing: 0.8px;
    }

    .current-meta strong {
        color: var(--text-primary);

        font-size: 13px;
        font-weight: 700;
    }

    .current-description {
        display: -webkit-box;

        overflow: hidden;

        color: var(--text-secondary);

        font-size: 10px;
        line-height: 1.4;

        -webkit-box-orient: vertical;
        line-clamp: 2;
        -webkit-line-clamp: 2;
    }

    .current-mark {
        display: grid;
        place-items: center;

        width: 27px;
        height: 27px;

        flex-shrink: 0;

        color: var(--success);

        background: var(--success-soft);

        border-radius: 50%;
    }

    /* =========================================================================
       FILTERS
       ========================================================================= */

    .filter-header {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 10px;
    }

    .filter-header > span:first-child {
        color: var(--text-primary);

        font-size: 11px;
        font-weight: 700;
    }

    .filter-count {
        color: var(--text-muted);
        font-size: 10px;
    }

    .filters {
        display: flex;
        flex-wrap: wrap;

        gap: 5px;
    }

    .filter-button {
        padding: 5px 9px;

        color: var(--text-secondary);

        background: var(--bg-tertiary);

        border: 1px solid var(--border-color);
        border-radius: 6px;

        font-size: 10px;
        font-weight: 600;
    }

    .filter-button:hover {
        color: var(--text-primary);

        border-color: var(--accent-primary);
    }

    .filter-button.active {
        color: var(--accent-primary);

        background: var(--accent-soft);

        border-color: var(--accent-primary);
    }

    /* =========================================================================
       THEME GRID
       ========================================================================= */

    .theme-grid {
        display: grid;

        grid-template-columns:
            repeat(auto-fill, minmax(175px, 1fr));

        gap: 10px;

        min-width: 0;
    }

    .theme-card {
        display: flex;
        flex-direction: column;

        min-width: 0;
        overflow: hidden;

        padding: 6px;

        text-align: left;

        background: var(--bg-primary);

        border: 1px solid var(--border-color);
        border-radius: var(--radius);

    }

    .theme-card:hover {
        border-color: var(--accent-primary);

        transform: translateY(-2px);
    }

    .theme-card.active {
        border-color: var(--accent-primary);

        box-shadow:
            inset 0 0 0 1px var(--accent-primary),
            0 4px 18px var(--accent-glow);
    }

    /* =========================================================================
       MINI APPLICATION PREVIEW
       ========================================================================= */

    .theme-preview {
        position: relative;

        height: 86px;

        overflow: hidden;

        background: var(--preview-bg);

        border: 1px solid var(--preview-accent);
        border-radius: 6px;
    }

    .mini-window {
        position: absolute;

        inset: 7px 8px;

        overflow: hidden;

        background: var(--preview-bg);

        border: 1px solid color-mix(
            in srgb,
            var(--preview-accent) 26%,
            transparent
        );

        border-radius: 4px;

        box-shadow: 0 3px 12px rgba(0, 0, 0, 0.18);
    }

    .mini-topbar {
        display: flex;
        align-items: center;

        gap: 3px;

        height: 10px;
        padding: 0 5px;

        background: var(--preview-surface);
    }

    .mini-body {
        display: flex;

        height: calc(100% - 10px);
    }

    .mini-sidebar {
        display: flex;
        flex-direction: column;

        gap: 5px;

        width: 22px;
        padding: 7px 4px;

        background: var(--preview-surface);

        border-right: 1px solid var(--preview-tertiary);
    }

    .mini-sidebar span {
        height: 3px;

        background: var(--preview-text);
        opacity: 0.25;

        border-radius: 3px;
    }

    .mini-sidebar span:first-child {
        background: var(--preview-accent);
        opacity: 1;
    }

    .mini-content {
        display: flex;
        flex-direction: column;

        flex: 1;

        gap: 5px;
        padding: 8px;
    }

    .mini-heading {
        width: 42%;
        height: 4px;

        margin-bottom: 3px;

        background: var(--preview-text);
        opacity: 0.75;

        border-radius: 3px;
    }

    .mini-row {
        width: 85%;
        height: 3px;

        background: var(--preview-text);
        opacity: 0.2;

        border-radius: 3px;
    }

    .mini-row.short {
        width: 57%;
    }

    .mini-button {
        width: 25px;
        height: 8px;

        margin-top: auto;

        background:
            linear-gradient(
                135deg,
                var(--preview-accent),
                var(--preview-secondary)
            );

        border-radius: 3px;
    }

    /* =========================================================================
       SWATCHES AND MARKERS
       ========================================================================= */

    .preview-swatches {
        position: absolute;

        right: 6px;
        bottom: 6px;

        display: flex;
        gap: 3px;
    }

    .preview-swatches span {
        width: 10px;
        height: 10px;

        border: 1px solid rgba(255, 255, 255, 0.25);
        border-radius: 50%;
    }

    .swatch-primary {
        background: var(--preview-accent);
    }

    .swatch-secondary {
        background: var(--preview-secondary);
    }

    .swatch-tertiary {
        background: var(--preview-tertiary);
    }

    .selected-indicator {
        position: absolute;

        top: 5px;
        right: 5px;

        display: grid;
        place-items: center;

        width: 19px;
        height: 19px;

        color: white;

        background: var(--preview-accent);

        border: 1px solid rgba(255, 255, 255, 0.25);
        border-radius: 50%;
    }

    .effect-mark {
        position: absolute;

        top: 5px;
        left: 5px;

        padding: 2px 4px;

        border-radius: 3px;

        font-size: 7px;
        font-weight: 800;
        letter-spacing: 0.4px;
    }

    .neon-mark {
        display: grid;
        place-items: center;

        width: 17px;
        height: 17px;

        color: var(--preview-accent);

        background: var(--preview-bg);

        border: 1px solid var(--preview-accent);
        box-shadow: 0 0 7px var(--preview-accent);
    }

    .glass-mark {
        color: var(--preview-text);

        background: rgba(255, 255, 255, 0.14);

        border: 1px solid rgba(255, 255, 255, 0.28);
    }

    .gradient-mark {
        color: white;

        background:
            linear-gradient(
                120deg,
                var(--preview-accent),
                var(--preview-secondary)
            );
    }

    /* =========================================================================
       CARD INFORMATION
       ========================================================================= */

    .theme-card-info {
        display: flex;
        flex-direction: column;

        gap: 4px;

        padding: 8px 3px 4px;
    }

    .theme-name-row {
        display: flex;
        align-items: center;
        justify-content: space-between;

        gap: 5px;
    }

    .theme-name-row strong {
        overflow: hidden;

        color: var(--text-primary);

        font-size: 11px;
        font-weight: 700;

        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .theme-group {
        flex-shrink: 0;

        color: var(--text-muted);

        font-size: 7px;
        font-weight: 800;

        letter-spacing: 0.45px;
    }

    .theme-description {
        display: -webkit-box;

        min-height: 27px;

        overflow: hidden;

        color: var(--text-secondary);

        font-size: 9px;
        line-height: 1.45;

        -webkit-box-orient: vertical;
        line-clamp: 2;
        -webkit-line-clamp: 2;
    }

    /* =========================================================================
       FOOTER
       ========================================================================= */

    .selector-footer {
        display: flex;
        align-items: center;

        gap: 8px;

        padding-top: 12px;

        border-top: 1px solid var(--border-color);

        color: var(--text-muted);

        font-size: 9px;
    }

    .footer-dot {
        width: 6px;
        height: 6px;

        flex-shrink: 0;

        background: var(--success);

        border-radius: 50%;

        box-shadow: 0 0 8px var(--success);
    }

    .footer-storage {
        margin-left: auto;

        font-family: var(--font-mono);
        font-size: 8px;

        opacity: 0.7;
    }

    /* =========================================================================
       RESPONSIVE
       ========================================================================= */

    @media (max-width: 700px) {
        .theme-selector {
            padding: 13px;
        }

        .theme-grid {
            grid-template-columns:
                repeat(2, minmax(0, 1fr));
        }

        .current-preview {
            width: 75px;
        }
    }

    @media (max-width: 420px) {
        .theme-grid {
            grid-template-columns: 1fr;
        }

        .current-theme {
            align-items: flex-start;
        }
    }
</style>
