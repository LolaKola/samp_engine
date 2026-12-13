
/**
 * Идентификаторы всех поддерживаемых тем Samp Engine.
 */
export type ThemeId =
    | 'light'
    | 'dark'
    | 'gray'
    | 'purple'
    | 'orange'
    | 'green'
    | 'blue'
    | 'red'
    | 'glass-light'
    | 'glass-dark'
    | 'neon'
    | 'neon-lights'
    | 'neon-plus'
    | 'glass-morph'
    | 'cyberpunk'
    | 'sunset'
    | 'ocean'
    | 'forest'
    | 'midnight'
    | 'minimal';

/**
 * Категории для группировки тем в Theme Selector.
 */
export type ThemeGroup =
    | 'classic'
    | 'glass'
    | 'neon'
    | 'nature'
    | 'gradient';

/**
 * Тип визуальных эффектов темы.
 */
export type ThemeEffectKind =
    | 'solid'
    | 'glass'
    | 'neon'
    | 'gradient';

/**
 * Цветовая палитра темы.
 *
 * Все основные цвета описываются централизованно.
 * Это позволяет менять оформление через CSS Custom Properties.
 */
export interface ThemeColors {
    /** Основной фон приложения. */
    bgPrimary: string;

    /** Вторичный фон и поверхности панелей. */
    bgSecondary: string;

    /** Третичный фон, поля ввода и вложенные поверхности. */
    bgTertiary: string;

    /** Основной цвет текста. */
    textPrimary: string;

    /** Вторичный цвет текста. */
    textSecondary: string;

    /** Основной фирменный акцент. */
    accentPrimary: string;

    /** Второй акцент для градиентов и дополнительных элементов. */
    accentSecondary: string;

    /** Третий акцент, в основном для Neon-тем. */
    accentTertiary?: string;

    /** Цвет границ элементов. */
    borderColor: string;

    /** Цвет теней. */
    shadowColor: string;

    /** Полупрозрачный фон стеклянных поверхностей. */
    glassBg: string;

    /** Полупрозрачная граница стеклянных поверхностей. */
    glassBorder: string;
}

/**
 * Дополнительные визуальные параметры темы.
 *
 * Здесь находятся эффекты, которые не относятся непосредственно
 * к цветовой палитре.
 */
export interface ThemeEffects {
    /** Тип оформления. */
    kind: ThemeEffectKind;

    /** Сила backdrop-filter blur в пикселях. */
    blur: number;

    /** Включение дополнительных свечений. */
    glow: boolean;

    /** Включение анимированных акцентов. */
    animated: boolean;

    /** Предпочитаемая цветовая схема браузера. */
    colorScheme: 'light' | 'dark';
}

/**
 * Полное определение темы Samp Engine.
 */
export interface Theme {
    /** Уникальный идентификатор. */
    id: ThemeId;

    /** Название для пользовательского интерфейса. */
    name: string;

    /** Краткое описание. */
    description: string;

    /** Группа в Theme Selector. */
    group: ThemeGroup;

    /** Основные цвета. */
    colors: ThemeColors;

    /** Визуальные эффекты. */
    effects: ThemeEffects;
}
