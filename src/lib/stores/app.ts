import { writable } from 'svelte/store';

// ============================================================================
// APPLICATION MODULES
// ============================================================================

export type ModuleId =
  | 'assets'
  | 'editor'
  | 'compiler'
  | 'map'
  | 'project'
  | 'server'
  | 'settings'
  | 'cfg'
  | 'dialogs'
  | 'ui_builder'
  | 'accessories';

export type EditorMode = 'code' | 'visual' | 'pawn';

export const activeModule = writable<ModuleId>('editor');
export const editorMode = writable<EditorMode>('code');

export function resetWorkspaceState() {
  activeModule.set('editor');
  editorMode.set('code');
}

// ============================================================================
// BLUEPRINT WIRES SETTINGS
// ============================================================================

/**
 * Алгоритм построения соединений между Blueprint Nodes.
 */
export type BlueprintWireStyle =
  | 'bezier'
  | 'manhattan'
  | 'subway';

/**
 * Визуальные параметры соединений Blueprint.
 *
 * Значения толщины, радиуса и выноса задаются в экранных пикселях.
 */
export type BlueprintWireSettings = {
  style: BlueprintWireStyle;

  thickness: number;

  cornerRadius: number;

  leadLength: number;

  opacity: number;
};

/**
 * Настройки по умолчанию.
 *
 * Manhattan выбран как основной стиль:
 * он обеспечивает хорошо читаемую структуру связей.
 */
export const DEFAULT_BLUEPRINT_WIRE_SETTINGS: BlueprintWireSettings = {
  style: 'manhattan',

  thickness: 2,

  cornerRadius: 10,

  leadLength: 32,

  opacity: 0.92
};

// ============================================================================
// APPLICATION SETTINGS
// ============================================================================

export type AppSettings = {
  gta_sa_path: string;

  language: string;

  blueprintWires: BlueprintWireSettings;
};

const SETTINGS_KEY = 'samp_engine_app_settings';

function clampSetting(
  value: unknown,
  min: number,
  max: number,
  fallback: number
): number {
  if (
    typeof value !== 'number' ||
    !Number.isFinite(value)
  ) {
    return fallback;
  }

  return Math.min(max, Math.max(min, value));
}

/**
 * Проверяет старые и новые настройки перед использованием.
 *
 * Это важно при обновлении приложения: ранее сохранённые настройки
 * не обязаны содержать поля Blueprint Wires.
 */
function normalizeBlueprintWireSettings(
  value: unknown
): BlueprintWireSettings {
  const source =
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
      ? value as Partial<BlueprintWireSettings>
      : {};

  const style: BlueprintWireStyle =
    source.style === 'bezier' ||
    source.style === 'manhattan' ||
    source.style === 'subway'
      ? source.style
      : DEFAULT_BLUEPRINT_WIRE_SETTINGS.style;

  return {
    style,

    thickness: clampSetting(
      source.thickness,
      1,
      5,
      DEFAULT_BLUEPRINT_WIRE_SETTINGS.thickness
    ),

    cornerRadius: clampSetting(
      source.cornerRadius,
      0,
      24,
      DEFAULT_BLUEPRINT_WIRE_SETTINGS.cornerRadius
    ),

    leadLength: clampSetting(
      source.leadLength,
      8,
      80,
      DEFAULT_BLUEPRINT_WIRE_SETTINGS.leadLength
    ),

    opacity: clampSetting(
      source.opacity,
      0.25,
      1,
      DEFAULT_BLUEPRINT_WIRE_SETTINGS.opacity
    )
  };
}

function loadSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY);

    if (raw) {
      const parsed: unknown = JSON.parse(raw);

      if (
        typeof parsed === 'object' &&
        parsed !== null &&
        !Array.isArray(parsed)
      ) {
        const stored = parsed as Partial<AppSettings>;

        return {
          ...stored,

          gta_sa_path:
            typeof stored.gta_sa_path === 'string'
              ? stored.gta_sa_path
              : '',

          language:
            typeof stored.language === 'string'
              ? stored.language
              : 'ru',

          blueprintWires: normalizeBlueprintWireSettings(
            stored.blueprintWires
          )
        };
      }
    }
  } catch (error) {
    console.warn(
      'Не удалось прочитать настройки Samp Engine:',
      error
    );
  }

  return {
    gta_sa_path: '',

    language: 'ru',

    blueprintWires: {
      ...DEFAULT_BLUEPRINT_WIRE_SETTINGS
    }
  };
}

export const appSettings = writable<AppSettings>(
  loadSettings()
);

appSettings.subscribe((value) => {
  try {
    localStorage.setItem(
      SETTINGS_KEY,
      JSON.stringify(value)
    );
  } catch (error) {
    console.warn(
      'Не удалось сохранить настройки Samp Engine:',
      error
    );
  }
});