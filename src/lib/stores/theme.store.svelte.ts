
import type { Theme, ThemeId } from '$lib/types/theme.types';

import {
    DEFAULT_THEME_ID,
    findTheme,
    isThemeId,
    THEMES
} from '$lib/themes';

// ============================================================================
// STORAGE
// ============================================================================

const THEME_STORAGE_KEY = 'samp_engine_selected_theme';

// ============================================================================
// SVELTE 5 STATE
// ============================================================================

/**
 * Реактивное состояние выбранной темы.
 *
 * Используется напрямую в Svelte-компонентах.
 * Изменение current не заставляет перерисовывать всё приложение:
 * основные визуальные изменения выполняются через CSS-переменные.
 */
export const themeState = $state<{
    current: ThemeId;
    initialized: boolean;
}>({
    current: DEFAULT_THEME_ID,
    initialized: false
});

// Защита от повторной инициализации.
let initializationStarted = false;

// ============================================================================
// CSS VARIABLE APPLICATION
// ============================================================================

/**
 * Применяет цветовую палитру и эффекты темы к document.documentElement.
 *
 * Использование CSS Custom Properties позволяет обновлять
 * внешний вид всех панелей без пересоздания компонентов.
 */
function applyThemeToDocument(theme: Theme): void {
    if (typeof document === 'undefined') {
        return;
    }

    const root = document.documentElement;

    const { colors, effects } = theme;

    // CSS-атрибуты темы используются для специальных Glass / Neon эффектов.
    root.dataset.themeId = theme.id;
    root.dataset.themeEffects = effects.kind;

    // Базовая палитра.
    root.style.setProperty('--bg-primary', colors.bgPrimary);
    root.style.setProperty('--bg-secondary', colors.bgSecondary);
    root.style.setProperty('--bg-tertiary', colors.bgTertiary);

    root.style.setProperty('--text-primary', colors.textPrimary);
    root.style.setProperty('--text-secondary', colors.textSecondary);

    root.style.setProperty('--accent-primary', colors.accentPrimary);
    root.style.setProperty('--accent-secondary', colors.accentSecondary);

    root.style.setProperty(
        '--accent-tertiary',
        colors.accentTertiary ?? colors.accentSecondary
    );

    root.style.setProperty('--border-color', colors.borderColor);
    root.style.setProperty('--shadow-color', colors.shadowColor);

    root.style.setProperty('--glass-bg', colors.glassBg);
    root.style.setProperty('--glass-border', colors.glassBorder);

    // Параметры эффектов.
    root.style.setProperty(
        '--theme-backdrop-blur',
        `${effects.blur}px`
    );

    root.style.setProperty(
        '--theme-glow-strength',
        effects.glow ? '1' : '0'
    );

    root.style.setProperty(
        '--theme-animation-enabled',
        effects.animated ? '1' : '0'
    );

    root.style.setProperty(
        'color-scheme',
        effects.colorScheme
    );
}

// ============================================================================
// PERSISTENCE
// ============================================================================

/**
 * Сохраняет выбранную тему.
 *
 * Ошибка localStorage не должна ломать работу приложения:
 * тема останется применённой до перезапуска.
 */
function persistTheme(id: ThemeId): void {
    if (typeof window === 'undefined') {
        return;
    }

    try {
        window.localStorage.setItem(
            THEME_STORAGE_KEY,
            id
        );
    } catch (error) {
        console.warn(
            'Не удалось сохранить выбранную тему Samp Engine:',
            error
        );
    }
}

// ============================================================================
// PUBLIC API
// ============================================================================

/**
 * Устанавливает тему приложения.
 */
export function setTheme(id: ThemeId): void {
    const theme = findTheme(id);

    // Состояние изменяется один раз.
    themeState.current = theme.id;

    // Применяем новые CSS Custom Properties.
    applyThemeToDocument(theme);

    // Сохраняем выбор пользователя.
    persistTheme(theme.id);
}

/**
 * Возвращает идентификатор активной темы.
 */
export function getTheme(): ThemeId {
    return themeState.current;
}

/**
 * Возвращает список всех доступных тем.
 */
export function getAvailableThemes(): readonly Theme[] {
    return THEMES;
}

/**
 * Возвращает полное описание текущей темы.
 */
export function getCurrentTheme(): Theme {
    return findTheme(themeState.current);
}

/**
 * Инициализирует тему при запуске frontend.
 *
 * Выполняется один раз после загрузки приложения.
 * При первом запуске используется DEFAULT_THEME_ID.
 */
export function initializeTheme(): void {
    if (initializationStarted) {
        return;
    }

    initializationStarted = true;

    if (typeof window === 'undefined') {
        return;
    }

    let storedTheme: unknown = null;

    try {
        storedTheme = window.localStorage.getItem(
            THEME_STORAGE_KEY
        );
    } catch (error) {
        console.warn(
            'Не удалось прочитать сохранённую тему Samp Engine:',
            error
        );
    }

    const selectedTheme = isThemeId(storedTheme)
        ? storedTheme
        : DEFAULT_THEME_ID;

    themeState.current = selectedTheme;

    // Применяем палитру до первого отображения Workspace.
    applyThemeToDocument(
        findTheme(selectedTheme)
    );

    // Исправляем отсутствующее или устаревшее сохранённое значение.
    if (!isThemeId(storedTheme)) {
        persistTheme(DEFAULT_THEME_ID);
    }

    themeState.initialized = true;
}

/**
 * Возвращает приложение к стандартной теме.
 */
export function resetTheme(): void {
    setTheme(DEFAULT_THEME_ID);
}
