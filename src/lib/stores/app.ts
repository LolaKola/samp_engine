import { writable } from 'svelte/store';

import { resetWorkspaceNavigation } from '$lib/features/workspace/state/navigation';
export { activeModule, editorMode } from '$lib/features/workspace/state/navigation';
export type { ModuleId, EditorMode } from '$lib/features/workspace/state/navigation';

/** Совместимый фасад сброса навигации Workspace. */
export function resetWorkspaceState(): void {
  resetWorkspaceNavigation();
}

// ============================================================================
// BLUEPRINT WIRES SETTINGS
// ============================================================================

export type BlueprintWireStyle =
  | 'bezier'
  | 'manhattan'
  | 'subway';

export type BlueprintWireSettings = {
  style: BlueprintWireStyle;
  thickness: number;
  cornerRadius: number;
  leadLength: number;
  opacity: number;
};

export const DEFAULT_BLUEPRINT_WIRE_SETTINGS: BlueprintWireSettings = {
  style: 'manhattan',
  thickness: 2,
  cornerRadius: 10,
  leadLength: 32,
  opacity: 0.92
};

// ============================================================================
// BLUEPRINT NODE APPEARANCE SETTINGS
// ============================================================================

/**
 * Вариант оформления Blueprint Node.
 *
 * modern:
 *   Тёмный корпус, контрастная полоса категории.
 *
 * classic:
 *   Цветная шапка, классический Blueprint-подход.
 *
 * minimal:
 *   Минимальная карточка с боковым цветовым акцентом.
 */
export type BlueprintNodeStyle =
  | 'modern'
  | 'classic'
  | 'minimal';

/**
 * Плотность расположения элементов внутри Node.
 */
export type BlueprintNodeDensity =
  | 'comfortable'
  | 'compact';

/**
 * Настраиваемое оформление Blueprint Nodes.
 *
 * Все параметры применяются динамически ко всем открытым графам.
 * Эти настройки не входят в VisualProject и не влияют на Rust IR.
 */
export type BlueprintNodeSettings = {
  style: BlueprintNodeStyle;

  density: BlueprintNodeDensity;

  cornerRadius: number;

  minWidth: number;

  pinSize: number;

  showCategory: boolean;

  showSubtitles: boolean;

  showPinLabels: boolean;

  showShadows: boolean;
};

/**
 * Настройки оформления по умолчанию.
 */
export const DEFAULT_BLUEPRINT_NODE_SETTINGS: BlueprintNodeSettings = {
  style: 'modern',

  density: 'comfortable',

  cornerRadius: 10,

  minWidth: 190,

  pinSize: 12,

  showCategory: true,

  showSubtitles: true,

  showPinLabels: true,

  showShadows: true
};

// ============================================================================
// APPLICATION SETTINGS
// ============================================================================


/**
 * Настройки поведения Blueprint Canvas.
 *
 * Эти параметры являются настройками приложения,
 * а не частью данных VisualProject.
 */
export type BlueprintCanvasSettings = {
  // При включении позиции нод привязываются к координатной сетке.
  snapToGrid: boolean;

  // Размер одного шага сетки в мировых координатах.
  gridSize: number;
};

/**
 * Настройки Canvas по умолчанию.
 *
 * Свободное перемещение включено по умолчанию:
 * snapToGrid = false.
 */
export const DEFAULT_BLUEPRINT_CANVAS_SETTINGS: BlueprintCanvasSettings = {
  snapToGrid: false,
  gridSize: 24
};


/** Сохранённые размеры панелей Map Editor. */
export type MapEditorLayoutSettings = {
  // Ширина левой панели ассетов в пикселях.
  sidebarWidth: number;

  // Высота браузера ассетов в пикселях.
  assetBrowserHeight: number;
};

/** Размеры панелей Map Editor при первом запуске. */
export const DEFAULT_MAP_EDITOR_LAYOUT_SETTINGS: MapEditorLayoutSettings = {
  sidebarWidth: 300,
  assetBrowserHeight: 320
};

/** Настройки привязки трансформаций в Map Editor при удержании Shift. */
export type MapEditorSnapSettings = {
  enabled: boolean;
  moveStep: number;
  rotateStepDegrees: number;
  scaleStep: number;
};

/** Стандартные шаги привязки: 1 единица, 15 градусов и 0.1 масштаба. */
export const DEFAULT_MAP_EDITOR_SNAP_SETTINGS: MapEditorSnapSettings = {
  enabled: true,
  moveStep: 1,
  rotateStepDegrees: 15,
  scaleStep: 0.1
};

export type AppSettings = {
  gta_sa_path: string;

  language: string;

  blueprintWires: BlueprintWireSettings;

  blueprintNodes: BlueprintNodeSettings;

  // Поведение Blueprint Canvas и перемещение нод.
  blueprintCanvas: BlueprintCanvasSettings;

  // Геометрия панелей редактора карты.
  mapEditorLayout: MapEditorLayoutSettings;

  // Шаги Transform Gizmo, применяемые при удержании Shift.
  mapEditorSnap: MapEditorSnapSettings;
};

const SETTINGS_KEY = 'samp_engine_app_settings';

// ============================================================================
// SETTINGS NORMALIZATION
// ============================================================================

/**
 * Ограничивает числовые настройки допустимым диапазоном.
 *
 * Повреждённые или устаревшие значения заменяются безопасным default.
 */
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
 * Проверяет старые и новые настройки Blueprint Wires.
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

/**
 * Проверяет настройки внешнего вида Blueprint Nodes.
 *
 * Дополняет настройки, сохранённые в старых версиях Samp Engine,
 * поэтому обновление не сбрасывает существующие параметры пользователя.
 */
function normalizeBlueprintNodeSettings(
  value: unknown
): BlueprintNodeSettings {
  const source =
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
      ? value as Partial<BlueprintNodeSettings>
      : {};

  const style: BlueprintNodeStyle =
    source.style === 'modern' ||
    source.style === 'classic' ||
    source.style === 'minimal'
      ? source.style
      : DEFAULT_BLUEPRINT_NODE_SETTINGS.style;

  const density: BlueprintNodeDensity =
    source.density === 'comfortable' ||
    source.density === 'compact'
      ? source.density
      : DEFAULT_BLUEPRINT_NODE_SETTINGS.density;

  return {
    style,

    density,

    cornerRadius: clampSetting(
      source.cornerRadius,
      2,
      20,
      DEFAULT_BLUEPRINT_NODE_SETTINGS.cornerRadius
    ),

    minWidth: clampSetting(
      source.minWidth,
      150,
      300,
      DEFAULT_BLUEPRINT_NODE_SETTINGS.minWidth
    ),

    pinSize: clampSetting(
      source.pinSize,
      8,
      18,
      DEFAULT_BLUEPRINT_NODE_SETTINGS.pinSize
    ),

    showCategory:
      typeof source.showCategory === 'boolean'
        ? source.showCategory
        : DEFAULT_BLUEPRINT_NODE_SETTINGS.showCategory,

    showSubtitles:
      typeof source.showSubtitles === 'boolean'
        ? source.showSubtitles
        : DEFAULT_BLUEPRINT_NODE_SETTINGS.showSubtitles,

    showPinLabels:
      typeof source.showPinLabels === 'boolean'
        ? source.showPinLabels
        : DEFAULT_BLUEPRINT_NODE_SETTINGS.showPinLabels,

    showShadows:
      typeof source.showShadows === 'boolean'
        ? source.showShadows
        : DEFAULT_BLUEPRINT_NODE_SETTINGS.showShadows
  };
}

/**
 * Проверяет настройки поведения Blueprint Canvas.
 *
 * Поддерживает старые версии настроек, в которых blueprintCanvas
 * ещё отсутствовал.
 */
function normalizeBlueprintCanvasSettings(
  value: unknown
): BlueprintCanvasSettings {
  const source =
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
      ? value as Partial<BlueprintCanvasSettings>
      : {};

  // Размер задаётся непрерывным ползунком с шагом 4 px.
  // Допустимый диапазон: 12–64 px.
  const isValidGridSize =
    typeof source.gridSize === 'number' &&
    Number.isFinite(source.gridSize) &&
    source.gridSize >= 12 &&
    source.gridSize <= 64 &&
    Number.isInteger(source.gridSize) &&
    (source.gridSize - 12) % 4 === 0;

  const gridSize = isValidGridSize
    ? source.gridSize!
    : DEFAULT_BLUEPRINT_CANVAS_SETTINGS.gridSize;

  return {
    // Старые настройки приложения сохраняют свободное перемещение.
    snapToGrid:
      typeof source.snapToGrid === 'boolean'
        ? source.snapToGrid
        : DEFAULT_BLUEPRINT_CANVAS_SETTINGS.snapToGrid,

    gridSize
  };
}

/** Нормализует настройки Shift-привязки, не затрагивая остальные параметры приложения. */
function normalizeMapEditorSnapSettings(value: unknown): MapEditorSnapSettings {
  const source =
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
      ? value as Partial<MapEditorSnapSettings>
      : {};

  return {
    enabled:
      typeof source.enabled === 'boolean'
        ? source.enabled
        : DEFAULT_MAP_EDITOR_SNAP_SETTINGS.enabled,
    moveStep: clampSetting(
      source.moveStep,
      0.001,
      1000,
      DEFAULT_MAP_EDITOR_SNAP_SETTINGS.moveStep
    ),
    rotateStepDegrees: clampSetting(
      source.rotateStepDegrees,
      0.1,
      180,
      DEFAULT_MAP_EDITOR_SNAP_SETTINGS.rotateStepDegrees
    ),
    scaleStep: clampSetting(
      source.scaleStep,
      0.001,
      10,
      DEFAULT_MAP_EDITOR_SNAP_SETTINGS.scaleStep
    )
  };
}

/**
 * Проверяет сохранённые размеры панелей Map Editor.
 * Ограничения защищают интерфейс от некорректных значений в localStorage.
 */
function normalizeMapEditorLayoutSettings(
  value: unknown
): MapEditorLayoutSettings {
  const source =
    typeof value === 'object' &&
    value !== null &&
    !Array.isArray(value)
      ? value as Partial<MapEditorLayoutSettings>
      : {};

  return {
    sidebarWidth: clampSetting(
      source.sidebarWidth,
      220,
      420,
      DEFAULT_MAP_EDITOR_LAYOUT_SETTINGS.sidebarWidth
    ),

    assetBrowserHeight: clampSetting(
      source.assetBrowserHeight,
      110,
      600,
      DEFAULT_MAP_EDITOR_LAYOUT_SETTINGS.assetBrowserHeight
    )
  };
}

// ============================================================================
// LOAD SETTINGS
// ============================================================================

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
          ),

          blueprintNodes: normalizeBlueprintNodeSettings(
            stored.blueprintNodes
          ),

          blueprintCanvas: normalizeBlueprintCanvasSettings(
            stored.blueprintCanvas
          ),

          mapEditorLayout: normalizeMapEditorLayoutSettings(
            stored.mapEditorLayout
          ),

          mapEditorSnap: normalizeMapEditorSnapSettings(
            stored.mapEditorSnap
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
    },

    blueprintNodes: {
      ...DEFAULT_BLUEPRINT_NODE_SETTINGS
    },

    blueprintCanvas: {
      ...DEFAULT_BLUEPRINT_CANVAS_SETTINGS
    },

    mapEditorLayout: {
      ...DEFAULT_MAP_EDITOR_LAYOUT_SETTINGS
    },

    mapEditorSnap: {
      ...DEFAULT_MAP_EDITOR_SNAP_SETTINGS
    }
  };
}

// ============================================================================
// SETTINGS STORE
// ============================================================================

export const appSettings = writable<AppSettings>(
  loadSettings()
);

/**
 * Сохраняет параметры приложения после каждого изменения.
 *
 * Включая новые настройки Blueprint Nodes.
 */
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