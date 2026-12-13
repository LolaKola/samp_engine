
import {
    activeModule,
    editorMode as editorModeStore,
    type ModuleId,
    type EditorMode
} from '$lib/stores/app';

import { WORKSPACE_MODULES } from '$lib/workspace/modules';

// ============================================================================
// WORKSPACE TYPES
// ============================================================================

export type WorkspaceLayoutPreset =
    | 'default'
    | 'blueprint'
    | 'assets'
    | 'focus'
    | 'custom';

export type WorkspacePresetOption =
    Exclude<WorkspaceLayoutPreset, 'custom'>;

type WorkspaceResizeLimits = {
    // Главный Sidebar приложения.
    sidebarMin: number;
    sidebarMax: number;

    // Project Explorer.
    projectMin: number;
    projectMax: number;

    // Нижняя панель Compiler.
    compilerMin: number;
    compilerMax: number;

    // Боковые панели Visual Graph.
    visualPanelMin: number;
    visualPanelMax: number;
};

// ============================================================================
// STORAGE
// ============================================================================

const WORKSPACE_STORAGE_KEY = 'samp_engine_workspace_layout_v2';

const LEGACY_SIDEBAR_STORAGE_KEY =
    'samp_engine_workspace_sidebar_visible';

const RESIZE_LIMITS: WorkspaceResizeLimits = {
    sidebarMin: 68,
    sidebarMax: 420,

    projectMin: 190,
    projectMax: 420,

    compilerMin: 150,
    compilerMax: 430,

    visualPanelMin: 180,
    visualPanelMax: 460
};

// ============================================================================
// MODULE VALIDATION
// ============================================================================

// Не восстанавливаем из localStorage модули, которых больше нет в реестре.
const VALID_MODULE_IDS = new Set<string>(
    WORKSPACE_MODULES.map((module) => module.id)
);

function isModuleId(value: unknown): value is ModuleId {
    return (
        typeof value === 'string' &&
        VALID_MODULE_IDS.has(value)
    );
}


/**
 * Располагает закреплённые вкладки перед обычными.
 *
 * Относительный порядок внутри каждой группы сохраняется.
 */
function orderWorkspaceTabsByPinnedState(
    tabs: readonly ModuleId[],
    pinnedTabs: readonly ModuleId[]
): ModuleId[] {
    const pinnedSet = new Set(pinnedTabs);

    return [
        ...tabs.filter((tabId) => pinnedSet.has(tabId)),
        ...tabs.filter((tabId) => !pinnedSet.has(tabId))
    ];
}


function isEditorMode(value: unknown): value is EditorMode {
    return (
        value === 'code' ||
        value === 'visual' ||
        value === 'pawn'
    );
}

function isWorkspacePreset(
    value: unknown
): value is WorkspaceLayoutPreset {
    return (
        value === 'default' ||
        value === 'blueprint' ||
        value === 'assets' ||
        value === 'focus' ||
        value === 'custom'
    );
}

function isRecord(
    value: unknown
): value is Record<string, unknown> {
    return (
        typeof value === 'object' &&
        value !== null &&
        !Array.isArray(value)
    );
}

function normalizeDimension(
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

    return Math.max(min, Math.min(max, value));
}

// ============================================================================
// DEFAULT WORKSPACE DIMENSIONS
// ============================================================================

// Главный Sidebar.
const DEFAULT_SIDEBAR_WIDTH = 252;

// При ширине ниже этого значения Sidebar показывает только иконки.
export const SIDEBAR_COMPACT_THRESHOLD = 96;

// Project Explorer и Compiler.
const DEFAULT_PROJECT_DOCK_WIDTH = 280;
const DEFAULT_COMPILER_DOCK_HEIGHT = 250;

// Боковые панели Visual Graph.
const DEFAULT_VISUAL_DETAILS_WIDTH = 250;
const DEFAULT_VISUAL_GRAPH_SIDEBAR_WIDTH = 235;

// ============================================================================
// REACTIVE WORKSPACE STATE
// ============================================================================

/**
 * Глобальная раскладка рабочего пространства.
 *
 * Состояние интерфейса принадлежит пользователю и не входит
 * в ProjectManifest или VisualProject.
 *
 * Здесь хранятся:
 * - главный Sidebar;
 * - Project Explorer;
 * - Compiler Dock;
 * - боковые панели Visual Graph;
 * - открытые вкладки Workspace;
 * - активный редактор и пресет раскладки.
 */
export const workspaceLayoutState = $state({
    // =====================================================================
    // APPLICATION SIDEBAR
    // =====================================================================

    sidebarVisible: true,

    sidebarWidth: DEFAULT_SIDEBAR_WIDTH,

    // =====================================================================
    // WORKSPACE DOCKS
    // =====================================================================

    projectDockVisible: true,
    compilerDockVisible: false,

    projectDockWidth: DEFAULT_PROJECT_DOCK_WIDTH,
    compilerDockHeight: DEFAULT_COMPILER_DOCK_HEIGHT,

    // =====================================================================
    // VISUAL GRAPH DOCKS
    // =====================================================================

    visualDetailsVisible: true,
    visualGraphSidebarVisible: true,

    visualDetailsWidth: DEFAULT_VISUAL_DETAILS_WIDTH,
    visualGraphSidebarWidth: DEFAULT_VISUAL_GRAPH_SIDEBAR_WIDTH,

    // =====================================================================
    // WORKSPACE TABS
    // =====================================================================

    // Открытые вкладки Workspace.
    openTabs: [] as ModuleId[],

    // Закреплённые вкладки всегда располагаются в начале списка.
    pinnedTabs: [] as ModuleId[],

    activeTab: 'editor' as ModuleId,


    // =====================================================================
    // EDITOR
    // =====================================================================

    editorMode: 'code' as EditorMode,

    // =====================================================================
    // LAYOUT PRESET
    // =====================================================================

    layoutPreset: 'default' as WorkspaceLayoutPreset,

    // =====================================================================
    // INITIALIZATION
    // =====================================================================

    initialized: false
});

// ============================================================================
// PERSISTENCE
// ============================================================================

/**
 * Сохраняет полное состояние Workspace.
 *
 * localStorage используется только для пользовательской раскладки.
 * Данные проекта и Visual Graph здесь не хранятся.
 */
export function persistWorkspaceLayout(): void {
    if (typeof window === 'undefined') {
        return;
    }

    const snapshot = {
        // Главный Sidebar.
        sidebarVisible: workspaceLayoutState.sidebarVisible,
        sidebarWidth: workspaceLayoutState.sidebarWidth,

        // Project Explorer и Compiler.
        projectDockVisible:
            workspaceLayoutState.projectDockVisible,

        compilerDockVisible:
            workspaceLayoutState.compilerDockVisible,

        projectDockWidth:
            workspaceLayoutState.projectDockWidth,

        compilerDockHeight:
            workspaceLayoutState.compilerDockHeight,

        // Visual Graph.
        visualDetailsVisible:
            workspaceLayoutState.visualDetailsVisible,

        visualGraphSidebarVisible:
            workspaceLayoutState.visualGraphSidebarVisible,

        visualDetailsWidth:
            workspaceLayoutState.visualDetailsWidth,

        visualGraphSidebarWidth:
            workspaceLayoutState.visualGraphSidebarWidth,

        // Открытые вкладки.
        openTabs: [...workspaceLayoutState.openTabs],

        // Закреплённые вкладки.
        pinnedTabs: [...workspaceLayoutState.pinnedTabs],

        activeTab: workspaceLayoutState.activeTab,

        // Режим редактора.
        editorMode: workspaceLayoutState.editorMode,

        // Пресет.
        layoutPreset: workspaceLayoutState.layoutPreset
    };

    try {
        window.localStorage.setItem(
            WORKSPACE_STORAGE_KEY,
            JSON.stringify(snapshot)
        );
    } catch (error) {
        console.warn(
            'Не удалось сохранить раскладку Workspace:',
            error
        );
    }
}

// ============================================================================
// WORKSPACE INITIALIZATION
// ============================================================================

/**
 * Восстанавливает Workspace после загрузки приложения.
 *
 * Поддерживает предыдущий ключ сохранения Sidebar.
 * Повреждённые или устаревшие значения нормализуются.
 */
export function initializeWorkspaceLayout(): void {
    if (
        typeof window === 'undefined' ||
        workspaceLayoutState.initialized
    ) {
        return;
    }

    try {
        const raw = window.localStorage.getItem(
            WORKSPACE_STORAGE_KEY
        );

        if (raw) {
            const parsed: unknown = JSON.parse(raw);

            if (isRecord(parsed)) {
                // ---------------------------------------------------------
                // APPLICATION SIDEBAR
                // ---------------------------------------------------------

                if (typeof parsed.sidebarVisible === 'boolean') {
                    workspaceLayoutState.sidebarVisible =
                        parsed.sidebarVisible;
                }

                workspaceLayoutState.sidebarWidth =
                    normalizeDimension(
                        parsed.sidebarWidth,
                        RESIZE_LIMITS.sidebarMin,
                        RESIZE_LIMITS.sidebarMax,
                        DEFAULT_SIDEBAR_WIDTH
                    );

                // ---------------------------------------------------------
                // VISUAL GRAPH DOCK VISIBILITY
                // ---------------------------------------------------------

                if (typeof parsed.visualDetailsVisible === 'boolean') {
                    workspaceLayoutState.visualDetailsVisible =
                        parsed.visualDetailsVisible;
                }

                if (typeof parsed.visualGraphSidebarVisible === 'boolean') {
                    workspaceLayoutState.visualGraphSidebarVisible =
                        parsed.visualGraphSidebarVisible;
                }

                // ---------------------------------------------------------
                // DOCK VISIBILITY
                // ---------------------------------------------------------

                if (typeof parsed.projectDockVisible === 'boolean') {
                    workspaceLayoutState.projectDockVisible =
                        parsed.projectDockVisible;
                }

                if (typeof parsed.compilerDockVisible === 'boolean') {
                    workspaceLayoutState.compilerDockVisible =
                        parsed.compilerDockVisible;
                }

                // ---------------------------------------------------------
                // APPLICATION SIDEBAR GEOMETRY
                // ---------------------------------------------------------

                workspaceLayoutState.sidebarWidth =
                    normalizeDimension(
                        parsed.sidebarWidth,
                        RESIZE_LIMITS.sidebarMin,
                        RESIZE_LIMITS.sidebarMax,
                        DEFAULT_SIDEBAR_WIDTH
                    );

                // ---------------------------------------------------------
                // VISUAL GRAPH DOCK GEOMETRY
                // ---------------------------------------------------------

                workspaceLayoutState.visualDetailsWidth =
                    normalizeDimension(
                        parsed.visualDetailsWidth,
                        RESIZE_LIMITS.visualPanelMin,
                        RESIZE_LIMITS.visualPanelMax,
                        DEFAULT_VISUAL_DETAILS_WIDTH
                    );

                workspaceLayoutState.visualGraphSidebarWidth =
                    normalizeDimension(
                        parsed.visualGraphSidebarWidth,
                        RESIZE_LIMITS.visualPanelMin,
                        RESIZE_LIMITS.visualPanelMax,
                        DEFAULT_VISUAL_GRAPH_SIDEBAR_WIDTH
                    );

                // ---------------------------------------------------------
                // DOCK GEOMETRY
                // ---------------------------------------------------------

                workspaceLayoutState.projectDockWidth =
                    normalizeDimension(
                        parsed.projectDockWidth,
                        RESIZE_LIMITS.projectMin,
                        RESIZE_LIMITS.projectMax,
                        DEFAULT_PROJECT_DOCK_WIDTH
                    );

                workspaceLayoutState.compilerDockHeight =
                    normalizeDimension(
                        parsed.compilerDockHeight,
                        RESIZE_LIMITS.compilerMin,
                        RESIZE_LIMITS.compilerMax,
                        DEFAULT_COMPILER_DOCK_HEIGHT
                    );

                // ---------------------------------------------------------
                // OPEN TABS
                // ---------------------------------------------------------

                // Восстанавливаем только существующие модули.
                // Пустой массив намеренно сохраняем: это состояние главного меню.
                const restoredTabs = Array.isArray(parsed.openTabs)
                    ? parsed.openTabs.filter(isModuleId)
                    : [];

                const uniqueTabs = [...new Set(restoredTabs)];

                // Восстанавливаем закреплённые вкладки.
                // Неизвестные модули и закрытые вкладки отбрасываем.
                const restoredPinnedTabs = Array.isArray(parsed.pinnedTabs)
                    ? parsed.pinnedTabs.filter(
                        (tabId): tabId is ModuleId =>
                            isModuleId(tabId) &&
                            uniqueTabs.includes(tabId)
                    )
                    : [];

                workspaceLayoutState.pinnedTabs = [
                    ...new Set(restoredPinnedTabs)
                ];

                // Закреплённые вкладки всегда располагаются первыми.
                workspaceLayoutState.openTabs =
                    orderWorkspaceTabsByPinnedState(
                        uniqueTabs,
                        workspaceLayoutState.pinnedTabs
                    );

                // ---------------------------------------------------------
                // ACTIVE TAB
                // ---------------------------------------------------------

                const savedActiveTab = isModuleId(parsed.activeTab)
                    ? parsed.activeTab
                    : null;

                const firstRestoredTab = uniqueTabs[0];

                // Не добавляем старую активную вкладку обратно в пустой список.
                // При наличии вкладок восстанавливаем именно последнюю активную.
                workspaceLayoutState.activeTab =
                    savedActiveTab && uniqueTabs.includes(savedActiveTab)
                        ? savedActiveTab
                        : firstRestoredTab ?? savedActiveTab ?? 'editor';

                // ---------------------------------------------------------
                // EDITOR MODE
                // ---------------------------------------------------------

                if (isEditorMode(parsed.editorMode)) {
                    workspaceLayoutState.editorMode =
                        parsed.editorMode;
                }

                // ---------------------------------------------------------
                // LAYOUT PRESET
                // ---------------------------------------------------------

                if (isWorkspacePreset(parsed.layoutPreset)) {
                    workspaceLayoutState.layoutPreset =
                        parsed.layoutPreset;
                }
            }
        } else {
            // Поддержка старой версии Sidebar Store.
            const legacyVisibility =
                window.localStorage.getItem(
                    LEGACY_SIDEBAR_STORAGE_KEY
                );

            if (legacyVisibility === 'true') {
                workspaceLayoutState.sidebarVisible = true;
            } else if (legacyVisibility === 'false') {
                workspaceLayoutState.sidebarVisible = false;
            }
        }
    } catch (error) {
        console.warn(
            'Не удалось восстановить Workspace:',
            error
        );
    }

    // =====================================================================
    // RESTORE ACTIVE WORKSPACE
    // =====================================================================

    // Восстанавливаем активный модуль только тогда,
    // когда сохранён хотя бы один открытый документ.
    //
    // Пустой список означает HomeScreen.
    // Не устанавливаем activeModule в этом состоянии,
    // чтобы не провоцировать автоматическое открытие Editor.
    if (workspaceLayoutState.openTabs.length > 0) {
        const restoredActiveTab =
            workspaceLayoutState.openTabs.includes(
                workspaceLayoutState.activeTab
            )
                ? workspaceLayoutState.activeTab
                : workspaceLayoutState.openTabs[0] ?? 'editor';

        workspaceLayoutState.activeTab = restoredActiveTab;

        activeModule.set(restoredActiveTab);
    }

    // Режим редактора сохраняем даже при отображении HomeScreen.
    editorModeStore.set(workspaceLayoutState.editorMode);

    workspaceLayoutState.initialized = true;

    // Мигрируем старый формат в новый.
    persistWorkspaceLayout();
}

// ============================================================================
// MODULE TABS
// ============================================================================

/**
 * Открывает модуль во вкладке и делает его активным.
 *
 * Повторное открытие существующего модуля не создаёт дубликат.
 */
export function openWorkspaceTab(id: ModuleId): void {
    if (!isModuleId(id)) {
        return;
    }

    if (!workspaceLayoutState.openTabs.includes(id)) {
        workspaceLayoutState.openTabs = [
            ...workspaceLayoutState.openTabs,
            id
        ];
    }

    workspaceLayoutState.activeTab = id;

    activeModule.set(id);

    persistWorkspaceLayout();
}

/**
 * Переключается на уже открытую вкладку.
 */
export function activateWorkspaceTab(id: ModuleId): void {
    openWorkspaceTab(id);
}

/**
 * Синхронизирует вкладки с изменениями activeModule из других компонентов.
 *
 * Например, переход из Compiler Diagnostics к проблемному Visual Node.
 */
export function syncWorkspaceActiveModule(id: ModuleId): void {
    if (!isModuleId(id)) {
        return;
    }

    let changed = false;

    if (!workspaceLayoutState.openTabs.includes(id)) {
        workspaceLayoutState.openTabs = [
            ...workspaceLayoutState.openTabs,
            id
        ];

        changed = true;
    }

    if (workspaceLayoutState.activeTab !== id) {
        workspaceLayoutState.activeTab = id;

        changed = true;
    }

    if (changed) {
        persistWorkspaceLayout();
    }
}

/**
 * Закрывает вкладку Workspace.
 *
 * При закрытии:
 * - удаляет вкладку из списка;
 * - снимает с неё закрепление;
 * - активирует соседнюю вкладку, если закрыта активная;
 * - допускает пустое состояние Workspace с HomeScreen.
 *
 * При закрытии последней вкладки сохраняет activeTab,
 * чтобы не нарушать механизм восстановления сессии.
 */
export function closeWorkspaceTab(id: ModuleId): void {
    const currentTabs = workspaceLayoutState.openTabs;
    const index = currentTabs.indexOf(id);

    if (index < 0) {
        return;
    }

    const nextTabs = currentTabs.filter(
        (tabId) => tabId !== id
    );

    workspaceLayoutState.openTabs = nextTabs;

    // Закрытая вкладка больше не считается закреплённой.
    workspaceLayoutState.pinnedTabs =
        workspaceLayoutState.pinnedTabs.filter(
            (pinnedId) => pinnedId !== id
        );

    if (workspaceLayoutState.activeTab === id) {
        if (nextTabs.length > 0) {
            // Сначала активируем предыдущую вкладку.
            const nextIndex = Math.max(
                0,
                Math.min(index - 1, nextTabs.length - 1)
            );

            const nextActiveTab =
                nextTabs[nextIndex] ?? nextTabs[0] ?? 'editor';

            workspaceLayoutState.activeTab = nextActiveTab;

            activeModule.set(nextActiveTab);
        }

        // При пустом списке последнее значение activeTab сохраняется.
    }

    persistWorkspaceLayout();
}


/**
 * Закрывает все вкладки, кроме выбранной.
 *
 * Закрепление сохраняется только у оставшейся вкладки.
 */
export function closeOtherWorkspaceTabs(id: ModuleId): void {
    if (
        !isModuleId(id) ||
        !workspaceLayoutState.openTabs.includes(id)
    ) {
        return;
    }

    workspaceLayoutState.openTabs = [id];

    workspaceLayoutState.pinnedTabs =
        workspaceLayoutState.pinnedTabs.includes(id)
            ? [id]
            : [];

    workspaceLayoutState.activeTab = id;

    activeModule.set(id);

    persistWorkspaceLayout();
}

/**
 * Закрывает все вкладки правее выбранной.
 *
 * Выбранная вкладка и вкладки слева остаются открытыми.
 */
export function closeWorkspaceTabsToRight(id: ModuleId): void {
    const currentTabs = workspaceLayoutState.openTabs;
    const index = currentTabs.indexOf(id);

    if (index < 0 || index >= currentTabs.length - 1) {
        return;
    }

    const remainingTabs = currentTabs.slice(0, index + 1);
    const remainingSet = new Set(remainingTabs);

    workspaceLayoutState.openTabs = remainingTabs;

    // Удаляем закрепления закрытых вкладок.
    workspaceLayoutState.pinnedTabs =
        workspaceLayoutState.pinnedTabs.filter(
            (pinnedId) => remainingSet.has(pinnedId)
        );

    // Если активная вкладка была закрыта, выбираем целевую.
    if (!remainingTabs.includes(workspaceLayoutState.activeTab)) {
        workspaceLayoutState.activeTab = id;
        activeModule.set(id);
    }

    persistWorkspaceLayout();
}

/**
 * Закрывает абсолютно все вкладки.
 *
 * Не меняет activeTab и activeModule:
 * это сохраняет последнее состояние редактора,
 * пока пользователь находится на HomeScreen.
 */
export function closeAllWorkspaceTabs(): void {
    if (
        workspaceLayoutState.openTabs.length === 0 &&
        workspaceLayoutState.pinnedTabs.length === 0
    ) {
        return;
    }

    workspaceLayoutState.openTabs = [];
    workspaceLayoutState.pinnedTabs = [];

    persistWorkspaceLayout();
}

/**
 * Закрепляет или открепляет вкладку.
 *
 * Закреплённые вкладки автоматически перемещаются в начало.
 * Внутри закреплённой и обычной групп сохраняется порядок.
 */
export function toggleWorkspaceTabPinned(id: ModuleId): void {
    if (
        !isModuleId(id) ||
        !workspaceLayoutState.openTabs.includes(id)
    ) {
        return;
    }

    const isPinned = workspaceLayoutState.pinnedTabs.includes(id);

    const nextPinnedTabs = isPinned
        ? workspaceLayoutState.pinnedTabs.filter(
            (pinnedId) => pinnedId !== id
        )
        : [...workspaceLayoutState.pinnedTabs, id];

    workspaceLayoutState.pinnedTabs = nextPinnedTabs;

    workspaceLayoutState.openTabs =
        orderWorkspaceTabsByPinnedState(
            workspaceLayoutState.openTabs,
            nextPinnedTabs
        );

    persistWorkspaceLayout();
}

/**
 * Меняет порядок открытых вкладок.
 */
export function reorderWorkspaceTabs(
    sourceId: ModuleId,
    targetId: ModuleId
): void {
    if (sourceId === targetId) {
        return;
    }

    const tabs = [...workspaceLayoutState.openTabs];

    const sourceIndex = tabs.indexOf(sourceId);
    const targetIndex = tabs.indexOf(targetId);

    if (sourceIndex < 0 || targetIndex < 0) {
        return;
    }

    const [movedTab] = tabs.splice(sourceIndex, 1);

    tabs.splice(targetIndex, 0, movedTab);

    // Не позволяем обычным вкладкам перемещаться перед закреплёнными.
    workspaceLayoutState.openTabs =
        orderWorkspaceTabsByPinnedState(
            tabs,
            workspaceLayoutState.pinnedTabs
        );

    persistWorkspaceLayout();
}

// ============================================================================
// EDITOR MODE
// ============================================================================

/**
 * Записывает режим редактора в сохранённую раскладку.
 */
export function syncWorkspaceEditorMode(
    mode: EditorMode
): void {
    if (workspaceLayoutState.editorMode === mode) {
        return;
    }

    workspaceLayoutState.editorMode = mode;

    persistWorkspaceLayout();
}

// ============================================================================
// SIDEBAR
// ============================================================================

export function setSidebarVisible(visible: boolean): void {
    workspaceLayoutState.sidebarVisible = visible;

    workspaceLayoutState.layoutPreset = 'custom';

    persistWorkspaceLayout();
}

export function toggleSidebar(): void {
    setSidebarVisible(
        !workspaceLayoutState.sidebarVisible
    );
}

export function showSidebar(): void {
    setSidebarVisible(true);
}

export function hideSidebar(): void {
    setSidebarVisible(false);
}

// ============================================================================
// APPLICATION SIDEBAR WIDTH
// ============================================================================

/**
 * Изменяет ширину главного Sidebar.
 *
 * persist=false используется при перетаскивании мышью:
 * localStorage обновляется только после завершения resize.
 */
export function setSidebarWidth(
    width: number,
    persist = true
): void {
    workspaceLayoutState.sidebarWidth =
        normalizeDimension(
            width,
            RESIZE_LIMITS.sidebarMin,
            RESIZE_LIMITS.sidebarMax,
            DEFAULT_SIDEBAR_WIDTH
        );

    workspaceLayoutState.layoutPreset = 'custom';

    if (persist) {
        persistWorkspaceLayout();
    }
}

// ============================================================================
// VISUAL DETAILS PANEL
// ============================================================================

/**
 * Управляет видимостью панели свойств Visual Graph.
 */
export function setVisualDetailsVisible(
    visible: boolean
): void {
    workspaceLayoutState.visualDetailsVisible = visible;

    workspaceLayoutState.layoutPreset = 'custom';

    persistWorkspaceLayout();
}

export function toggleVisualDetailsVisible(): void {
    setVisualDetailsVisible(
        !workspaceLayoutState.visualDetailsVisible
    );
}

/**
 * Изменяет ширину Details Panel.
 */
export function setVisualDetailsWidth(
    width: number,
    persist = true
): void {
    workspaceLayoutState.visualDetailsWidth =
        normalizeDimension(
            width,
            RESIZE_LIMITS.visualPanelMin,
            RESIZE_LIMITS.visualPanelMax,
            DEFAULT_VISUAL_DETAILS_WIDTH
        );

    workspaceLayoutState.layoutPreset = 'custom';

    if (persist) {
        persistWorkspaceLayout();
    }
}

// ============================================================================
// VISUAL GRAPH SIDEBAR
// ============================================================================

/**
 * Управляет видимостью панели графов, функций и переменных.
 */
export function setVisualGraphSidebarVisible(
    visible: boolean
): void {
    workspaceLayoutState.visualGraphSidebarVisible = visible;

    workspaceLayoutState.layoutPreset = 'custom';

    persistWorkspaceLayout();
}

export function toggleVisualGraphSidebarVisible(): void {
    setVisualGraphSidebarVisible(
        !workspaceLayoutState.visualGraphSidebarVisible
    );
}

/**
 * Изменяет ширину Graph Sidebar.
 */
export function setVisualGraphSidebarWidth(
    width: number,
    persist = true
): void {
    workspaceLayoutState.visualGraphSidebarWidth =
        normalizeDimension(
            width,
            RESIZE_LIMITS.visualPanelMin,
            RESIZE_LIMITS.visualPanelMax,
            DEFAULT_VISUAL_GRAPH_SIDEBAR_WIDTH
        );

    workspaceLayoutState.layoutPreset = 'custom';

    if (persist) {
        persistWorkspaceLayout();
    }
}

// ============================================================================
// PROJECT EXPLORER DOCK
// ============================================================================

export function setProjectDockVisible(visible: boolean): void {
    workspaceLayoutState.projectDockVisible = visible;

    workspaceLayoutState.layoutPreset = 'custom';

    persistWorkspaceLayout();
}

export function toggleProjectDock(): void {
    setProjectDockVisible(
        !workspaceLayoutState.projectDockVisible
    );
}

export function setProjectDockWidth(
    width: number,
    persist = true
): void {
    workspaceLayoutState.projectDockWidth =
        normalizeDimension(
            width,
            RESIZE_LIMITS.projectMin,
            RESIZE_LIMITS.projectMax,
            DEFAULT_PROJECT_DOCK_WIDTH
        );

    workspaceLayoutState.layoutPreset = 'custom';

    if (persist) {
        persistWorkspaceLayout();
    }
}

// ============================================================================
// COMPILER DOCK
// ============================================================================

export function setCompilerDockVisible(visible: boolean): void {
    workspaceLayoutState.compilerDockVisible = visible;

    workspaceLayoutState.layoutPreset = 'custom';

    persistWorkspaceLayout();
}

export function toggleCompilerDock(): void {
    setCompilerDockVisible(
        !workspaceLayoutState.compilerDockVisible
    );
}

export function setCompilerDockHeight(
    height: number,
    persist = true
): void {
    workspaceLayoutState.compilerDockHeight =
        normalizeDimension(
            height,
            RESIZE_LIMITS.compilerMin,
            RESIZE_LIMITS.compilerMax,
            DEFAULT_COMPILER_DOCK_HEIGHT
        );

    workspaceLayoutState.layoutPreset = 'custom';

    if (persist) {
        persistWorkspaceLayout();
    }
}

// ============================================================================
// WORKSPACE PRESETS
// ============================================================================

/**
 * Применяет готовую раскладку рабочего пространства.
 *
 * Default:
 *   Project Explorer открыт.
 *
 * Blueprint:
 *   Editor открыт в режиме Visual.
 *
 * Assets:
 *   Открывается Asset Browser.
 *
 * Focus:
 *   Все дополнительные панели скрываются.
 */
export function setWorkspacePreset(
    preset: WorkspacePresetOption
): void {
    workspaceLayoutState.layoutPreset = preset;

    switch (preset) {
        case 'default': {
            workspaceLayoutState.sidebarVisible = true;
            workspaceLayoutState.projectDockVisible = true;
            workspaceLayoutState.compilerDockVisible = false;

            workspaceLayoutState.projectDockWidth =
                DEFAULT_PROJECT_DOCK_WIDTH;

            workspaceLayoutState.compilerDockHeight =
                DEFAULT_COMPILER_DOCK_HEIGHT;

            break;
        }

        case 'blueprint': {
            workspaceLayoutState.sidebarVisible = true;
            workspaceLayoutState.projectDockVisible = true;
            workspaceLayoutState.compilerDockVisible = false;

            workspaceLayoutState.projectDockWidth =
                DEFAULT_PROJECT_DOCK_WIDTH;

            workspaceLayoutState.editorMode = 'visual';

            editorModeStore.set('visual');

            openWorkspaceTab('editor');

            break;
        }

        case 'assets': {
            workspaceLayoutState.sidebarVisible = true;
            workspaceLayoutState.projectDockVisible = true;
            workspaceLayoutState.compilerDockVisible = false;

            workspaceLayoutState.projectDockWidth = 250;

            openWorkspaceTab('assets');

            break;
        }

        case 'focus': {
            workspaceLayoutState.sidebarVisible = false;
            workspaceLayoutState.projectDockVisible = false;
            workspaceLayoutState.compilerDockVisible = false;

            break;
        }
    }

    persistWorkspaceLayout();
}

/**
 * Возвращает Workspace к стандартной раскладке.
 */
export function resetWorkspaceLayout(): void {
    setWorkspacePreset('default');
}
