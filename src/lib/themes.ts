
import type {
    Theme,
    ThemeColors,
    ThemeEffectKind,
    ThemeEffects,
    ThemeGroup,
    ThemeId
} from './types/theme.types';

// ============================================================================
// DEFAULT THEME
// ============================================================================

export const DEFAULT_THEME_ID: ThemeId = 'dark';

// ============================================================================
// THEME FACTORY
// ============================================================================

/**
 * Создаёт настройки визуальных эффектов темы.
 */
function effects(
    kind: ThemeEffectKind = 'solid',
    colorScheme: 'light' | 'dark' = 'dark',
    blur = 0,
    glow = false,
    animated = false
): ThemeEffects {
    return {
        kind,
        colorScheme,
        blur,
        glow,
        animated
    };
}

/**
 * Создаёт полное описание темы.
 */
function defineTheme(
    id: ThemeId,
    name: string,
    description: string,
    group: ThemeGroup,
    colors: ThemeColors,
    themeEffects: ThemeEffects
): Theme {
    return {
        id,
        name,
        description,
        group,
        colors,
        effects: themeEffects
    };
}

// ============================================================================
// ALL THEMES
// ============================================================================

export const THEMES: readonly Theme[] = [

    // ========================================================================
    // 01. LIGHT
    // ========================================================================

    defineTheme(
        'light',
        'Light',
        'Чистая светлая тема с синим акцентом.',
        'classic',
        {
            bgPrimary: '#f3f6fb',
            bgSecondary: '#ffffff',
            bgTertiary: '#e9eef6',

            textPrimary: '#172033',
            textSecondary: '#5d687a',

            accentPrimary: '#2563eb',
            accentSecondary: '#7c3aed',

            borderColor: '#d8e0ec',
            shadowColor: 'rgba(27, 39, 57, 0.13)',

            glassBg: 'rgba(255, 255, 255, 0.36)',
            glassBorder: 'rgba(255, 255, 255, 0.76)'
        },
        effects('solid', 'light')
    ),

    // ========================================================================
    // 02. DARK
    // ========================================================================

    defineTheme(
        'dark',
        'Dark',
        'Классическая тёмная тема с фиолетовым акцентом.',
        'classic',
        {
            bgPrimary: '#1a1a2e',
            bgSecondary: '#20203a',
            bgTertiary: '#292947',

            textPrimary: '#f2f0ff',
            textSecondary: '#b7b5d1',

            accentPrimary: '#9b7bff',
            accentSecondary: '#c084fc',

            borderColor: 'rgba(190, 185, 255, 0.15)',
            shadowColor: 'rgba(0, 0, 0, 0.46)',

            glassBg: 'rgba(30, 30, 52, 0.36)',
            glassBorder: 'rgba(210, 205, 255, 0.13)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 03. GRAY
    // ========================================================================

    defineTheme(
        'gray',
        'Gray',
        'Нейтральная графитовая тема с голубыми акцентами.',
        'classic',
        {
            bgPrimary: '#2d2d2d',
            bgSecondary: '#363636',
            bgTertiary: '#414141',

            textPrimary: '#f0f3f6',
            textSecondary: '#b4bdc8',

            accentPrimary: '#55c9ef',
            accentSecondary: '#8ba8ff',

            borderColor: '#50545c',
            shadowColor: 'rgba(0, 0, 0, 0.42)',

            glassBg: 'rgba(55, 55, 55, 0.34)',
            glassBorder: 'rgba(255, 255, 255, 0.10)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 04. PURPLE
    // ========================================================================

    defineTheme(
        'purple',
        'Purple',
        'Насыщенная фиолетовая тема с ярким Magenta.',
        'neon',
        {
            bgPrimary: '#1a0b2e',
            bgSecondary: '#25113d',
            bgTertiary: '#32154f',

            textPrimary: '#fff0ff',
            textSecondary: '#d0a8dc',

            accentPrimary: '#ff00ff',
            accentSecondary: '#a855f7',
            accentTertiary: '#ff69d2',

            borderColor: 'rgba(255, 0, 255, 0.20)',
            shadowColor: 'rgba(31, 0, 48, 0.62)',

            glassBg: 'rgba(38, 13, 57, 0.30)',
            glassBorder: 'rgba(255, 0, 255, 0.20)'
        },
        effects('neon', 'dark', 0, true)
    ),

    // ========================================================================
    // 05. ORANGE
    // ========================================================================

    defineTheme(
        'orange',
        'Orange',
        'Тёплая оранжевая тема с насыщенными янтарными оттенками.',
        'gradient',
        {
            bgPrimary: '#2d1810',
            bgSecondary: '#3a2117',
            bgTertiary: '#4a2c20',

            textPrimary: '#fff3e8',
            textSecondary: '#d9b8a5',

            accentPrimary: '#ff6b35',
            accentSecondary: '#ffb347',

            borderColor: 'rgba(255, 157, 90, 0.20)',
            shadowColor: 'rgba(20, 7, 2, 0.55)',

            glassBg: 'rgba(65, 34, 20, 0.30)',
            glassBorder: 'rgba(255, 180, 125, 0.18)'
        },
        effects('gradient', 'dark', 0, true)
    ),

    // ========================================================================
    // 06. GREEN
    // ========================================================================

    defineTheme(
        'green',
        'Green',
        'Тёмная природная тема с ярким зелёным акцентом.',
        'nature',
        {
            bgPrimary: '#0d2818',
            bgSecondary: '#123722',
            bgTertiary: '#1b4930',

            textPrimary: '#eafff1',
            textSecondary: '#a5d6b7',

            accentPrimary: '#00ff88',
            accentSecondary: '#8be9a8',

            borderColor: 'rgba(0, 255, 136, 0.17)',
            shadowColor: 'rgba(0, 14, 7, 0.55)',

            glassBg: 'rgba(14, 57, 34, 0.28)',
            glassBorder: 'rgba(0, 255, 136, 0.18)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 07. BLUE
    // ========================================================================

    defineTheme(
        'blue',
        'Blue',
        'Глубокая океанская тема с яркой бирюзой.',
        'nature',
        {
            bgPrimary: '#0a1628',
            bgSecondary: '#10233c',
            bgTertiary: '#183452',

            textPrimary: '#eaf7ff',
            textSecondary: '#a8c6df',

            accentPrimary: '#00d4ff',
            accentSecondary: '#438dff',

            borderColor: 'rgba(0, 212, 255, 0.17)',
            shadowColor: 'rgba(0, 8, 24, 0.58)',

            glassBg: 'rgba(12, 39, 68, 0.30)',
            glassBorder: 'rgba(0, 212, 255, 0.16)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 08. RED
    // ========================================================================

    defineTheme(
        'red',
        'Red',
        'Контрастная тёмная тема с красно-розовым акцентом.',
        'gradient',
        {
            bgPrimary: '#2d0a0a',
            bgSecondary: '#3a1014',
            bgTertiary: '#50171f',

            textPrimary: '#fff0f2',
            textSecondary: '#ddb0b8',

            accentPrimary: '#ff3366',
            accentSecondary: '#ff795e',

            borderColor: 'rgba(255, 74, 112, 0.19)',
            shadowColor: 'rgba(23, 0, 4, 0.58)',

            glassBg: 'rgba(63, 12, 23, 0.30)',
            glassBorder: 'rgba(255, 74, 112, 0.17)'
        },
        effects('gradient', 'dark')
    ),

    // ========================================================================
    // 09. GLASS LIGHT
    // ========================================================================

    defineTheme(
        'glass-light',
        'Glass Light',
        'Светлый glassmorphism с полупрозрачными поверхностями.',
        'glass',
        {
            bgPrimary: '#cbd6e5',
            bgSecondary: 'rgba(255, 255, 255, 0.52)',
            bgTertiary: 'rgba(255, 255, 255, 0.72)',

            textPrimary: '#182337',
            textSecondary: '#56677e',

            accentPrimary: '#3478d4',
            accentSecondary: '#8b5cf6',

            borderColor: 'rgba(255, 255, 255, 0.62)',
            shadowColor: 'rgba(51, 74, 107, 0.19)',

            glassBg: 'rgba(255, 255, 255, 0.22)',
            glassBorder: 'rgba(255, 255, 255, 0.56)'
        },
        effects('glass', 'light', 12, false)
    ),

    // ========================================================================
    // 10. GLASS DARK
    // ========================================================================

    defineTheme(
        'glass-dark',
        'Glass Dark',
        'Тёмное стекло с глубоким фоном и мягким blur.',
        'glass',
        {
            bgPrimary: '#0c111b',
            bgSecondary: 'rgba(23, 31, 46, 0.72)',
            bgTertiary: 'rgba(35, 46, 66, 0.72)',

            textPrimary: '#eef3ff',
            textSecondary: '#aebbd0',

            accentPrimary: '#8b7bff',
            accentSecondary: '#5dc9ff',

            borderColor: 'rgba(205, 218, 255, 0.13)',
            shadowColor: 'rgba(0, 0, 0, 0.55)',

            glassBg: 'rgba(17, 26, 42, 0.26)',
            glassBorder: 'rgba(220, 230, 255, 0.14)'
        },
        effects('glass', 'dark', 14, true)
    ),

    // ========================================================================
    // 11. NEON
    // ========================================================================

    defineTheme(
        'neon',
        'Neon',
        'Чёрный фон с циановыми, Magenta и жёлтыми акцентами.',
        'neon',
        {
            bgPrimary: '#050509',
            bgSecondary: '#0b0b14',
            bgTertiary: '#151523',

            textPrimary: '#eaffff',
            textSecondary: '#9bbec8',

            accentPrimary: '#00ffff',
            accentSecondary: '#ff00ff',
            accentTertiary: '#ffff00',

            borderColor: 'rgba(0, 255, 255, 0.22)',
            shadowColor: 'rgba(0, 0, 0, 0.72)',

            glassBg: 'rgba(7, 10, 21, 0.28)',
            glassBorder: 'rgba(0, 255, 255, 0.25)'
        },
        effects('neon', 'dark', 0, true)
    ),

    // ========================================================================
    // 12. NEON LIGHTS
    // ========================================================================

    defineTheme(
        'neon-lights',
        'Neon Lights',
        'Неоновые градиенты с плавной анимацией свечения.',
        'neon',
        {
            bgPrimary: '#080817',
            bgSecondary: '#101020',
            bgTertiary: '#1a1933',

            textPrimary: '#fff5ff',
            textSecondary: '#b9b3d8',

            accentPrimary: '#00ffff',
            accentSecondary: '#ff00ff',
            accentTertiary: '#ffff00',

            borderColor: 'rgba(255, 0, 255, 0.25)',
            shadowColor: 'rgba(0, 0, 0, 0.70)',

            glassBg: 'rgba(13, 12, 35, 0.32)',
            glassBorder: 'rgba(200, 80, 255, 0.24)'
        },
        effects('neon', 'dark', 0, true, true)
    ),

    // ========================================================================
    // 13. NEON+
    // ========================================================================

    defineTheme(
        'neon-plus',
        'Neon+',
        'Усиленное свечение и контрастная фиолетовая палитра.',
        'neon',
        {
            bgPrimary: '#030306',
            bgSecondary: '#090912',
            bgTertiary: '#12121f',

            textPrimary: '#ffffff',
            textSecondary: '#b4b1d0',

            accentPrimary: '#b026ff',
            accentSecondary: '#00e5ff',
            accentTertiary: '#ff2bd6',

            borderColor: 'rgba(176, 38, 255, 0.31)',
            shadowColor: 'rgba(0, 0, 0, 0.82)',

            glassBg: 'rgba(10, 8, 24, 0.30)',
            glassBorder: 'rgba(176, 38, 255, 0.30)'
        },
        effects('neon', 'dark', 0, true)
    ),

    // ========================================================================
    // 14. GLASS MORPH
    // ========================================================================

    defineTheme(
        'glass-morph',
        'Glass Morph',
        'Продвинутый glassmorphism с мягкими стеклянными слоями.',
        'glass',
        {
            bgPrimary: '#101827',
            bgSecondary: 'rgba(31, 47, 70, 0.64)',
            bgTertiary: 'rgba(52, 70, 98, 0.60)',

            textPrimary: '#f3f7ff',
            textSecondary: '#bbc9dd',

            accentPrimary: '#72a9ff',
            accentSecondary: '#bc8cff',

            borderColor: 'rgba(255, 255, 255, 0.15)',
            shadowColor: 'rgba(0, 0, 0, 0.46)',

            glassBg: 'rgba(255, 255, 255, 0.08)',
            glassBorder: 'rgba(255, 255, 255, 0.20)'
        },
        effects('glass', 'dark', 20, true)
    ),

    // ========================================================================
    // 15. CYBERPUNK
    // ========================================================================

    defineTheme(
        'cyberpunk',
        'Cyberpunk',
        'Футуристическая тема с яркими розовыми и циановыми акцентами.',
        'neon',
        {
            bgPrimary: '#0d0221',
            bgSecondary: '#160832',
            bgTertiary: '#211044',

            textPrimary: '#f9f4ff',
            textSecondary: '#b8a6d8',

            accentPrimary: '#f706cf',
            accentSecondary: '#00fff9',
            accentTertiary: '#f9f871',

            borderColor: 'rgba(247, 6, 207, 0.24)',
            shadowColor: 'rgba(5, 0, 20, 0.78)',

            glassBg: 'rgba(23, 6, 48, 0.32)',
            glassBorder: 'rgba(0, 255, 249, 0.18)'
        },
        effects('neon', 'dark', 0, true)
    ),

    // ========================================================================
    // 16. SUNSET
    // ========================================================================

    defineTheme(
        'sunset',
        'Sunset',
        'Тёплый градиент заката от кораллового до оранжевого.',
        'gradient',
        {
            bgPrimary: '#281327',
            bgSecondary: '#3a1c35',
            bgTertiary: '#50273f',

            textPrimary: '#fff2ee',
            textSecondary: '#dbb6b2',

            accentPrimary: '#ff6b6b',
            accentSecondary: '#ffa500',

            borderColor: 'rgba(255, 130, 120, 0.19)',
            shadowColor: 'rgba(21, 6, 22, 0.58)',

            glassBg: 'rgba(68, 30, 57, 0.30)',
            glassBorder: 'rgba(255, 160, 130, 0.18)'
        },
        effects('gradient', 'dark', 0, true)
    ),

    // ========================================================================
    // 17. OCEAN
    // ========================================================================

    defineTheme(
        'ocean',
        'Ocean',
        'Глубокий океан с бирюзовыми и морскими оттенками.',
        'nature',
        {
            bgPrimary: '#001f3f',
            bgSecondary: '#062b4d',
            bgTertiary: '#0b3c5e',

            textPrimary: '#e8fbff',
            textSecondary: '#9ecbd7',

            accentPrimary: '#00d4ff',
            accentSecondary: '#40e0d0',

            borderColor: 'rgba(0, 212, 255, 0.19)',
            shadowColor: 'rgba(0, 7, 22, 0.64)',

            glassBg: 'rgba(4, 47, 78, 0.31)',
            glassBorder: 'rgba(64, 224, 208, 0.18)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 18. FOREST
    // ========================================================================

    defineTheme(
        'forest',
        'Forest',
        'Лесная палитра с естественными зелёными оттенками.',
        'nature',
        {
            bgPrimary: '#1b3a1b',
            bgSecondary: '#234a25',
            bgTertiary: '#2d5a30',

            textPrimary: '#f0ffe9',
            textSecondary: '#b8d5a9',

            accentPrimary: '#8bd450',
            accentSecondary: '#d0f0a0',

            borderColor: 'rgba(139, 212, 80, 0.20)',
            shadowColor: 'rgba(5, 20, 5, 0.57)',

            glassBg: 'rgba(38, 77, 36, 0.30)',
            glassBorder: 'rgba(180, 235, 135, 0.19)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 19. MIDNIGHT
    // ========================================================================

    defineTheme(
        'midnight',
        'Midnight',
        'Очень тёмная тема с фиолетово-синими акцентами.',
        'classic',
        {
            bgPrimary: '#0a0a0f',
            bgSecondary: '#10101b',
            bgTertiary: '#181827',

            textPrimary: '#eeeeff',
            textSecondary: '#aaaac7',

            accentPrimary: '#8b7bff',
            accentSecondary: '#4f9dff',

            borderColor: 'rgba(139, 123, 255, 0.18)',
            shadowColor: 'rgba(0, 0, 0, 0.76)',

            glassBg: 'rgba(17, 17, 31, 0.30)',
            glassBorder: 'rgba(139, 123, 255, 0.15)'
        },
        effects('solid', 'dark')
    ),

    // ========================================================================
    // 20. MINIMAL
    // ========================================================================

    defineTheme(
        'minimal',
        'Minimal',
        'Светлая минималистичная тема без ярких декоративных цветов.',
        'classic',
        {
            bgPrimary: '#f7f8fa',
            bgSecondary: '#ffffff',
            bgTertiary: '#eef0f3',

            textPrimary: '#222831',
            textSecondary: '#667085',

            accentPrimary: '#526477',
            accentSecondary: '#8393a8',

            borderColor: '#e0e4ea',
            shadowColor: 'rgba(31, 41, 55, 0.10)',

            glassBg: 'rgba(255, 255, 255, 0.44)',
            glassBorder: 'rgba(255, 255, 255, 0.80)'
        },
        effects('solid', 'light')
    )
];

// ============================================================================
// THEME INDEX
// ============================================================================

/**
 * Быстрый поиск темы по идентификатору.
 */
const themeMap = new Map<ThemeId, Theme>(
    THEMES.map((theme) => [theme.id, theme])
);

/**
 * Получает определение темы.
 */
export function findTheme(
    id: ThemeId
): Theme {
    return themeMap.get(id) ?? themeMap.get(DEFAULT_THEME_ID)!;
}

/**
 * Проверяет произвольное значение из localStorage.
 */
export function isThemeId(
    value: unknown
): value is ThemeId {
    return typeof value === 'string' && themeMap.has(value as ThemeId);
}

/**
 * Все темы должны иметь уникальные идентификаторы.
 */
export const THEME_COUNT = THEMES.length;
