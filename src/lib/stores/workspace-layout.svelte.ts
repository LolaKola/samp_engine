
const SIDEBAR_STORAGE_KEY = 'samp_engine_workspace_sidebar_visible';

// ============================================================================
// WORKSPACE LAYOUT STATE
// ============================================================================

/**
 * Глобальное состояние расположения Workspace.
 *
 * Sidebar не относится к VisualProject или ProjectManifest:
 * это пользовательская настройка интерфейса.
 */
export const workspaceLayoutState = $state({
    sidebarVisible: true
});

// Защита от повторной инициализации.
let initialized = false;

// ============================================================================
// PERSISTENCE
// ============================================================================

/**
 * Сохраняет видимость Sidebar.
 *
 * Если localStorage недоступен, приложение продолжает работать
 * с текущим состоянием до завершения сессии.
 */
function persistSidebarVisibility(visible: boolean): void {
    if (typeof window === 'undefined') {
        return;
    }

    try {
        window.localStorage.setItem(
            SIDEBAR_STORAGE_KEY,
            String(visible)
        );
    } catch (error) {
        console.warn(
            'Не удалось сохранить состояние Workspace Sidebar:',
            error
        );
    }
}

// ============================================================================
// INITIALIZATION
// ============================================================================

/**
 * Восстанавливает настройки Workspace после запуска приложения.
 *
 * По умолчанию Sidebar открыт.
 * Ранее выбранное пользователем состояние имеет приоритет.
 */
export function initializeWorkspaceLayout(): void {
    if (typeof window === 'undefined' || initialized) {
        return;
    }

    initialized = true;

    try {
        const savedVisibility = window.localStorage.getItem(
            SIDEBAR_STORAGE_KEY
        );

        if (savedVisibility === 'true') {
            workspaceLayoutState.sidebarVisible = true;
        } else if (savedVisibility === 'false') {
            workspaceLayoutState.sidebarVisible = false;
        }
    } catch (error) {
        console.warn(
            'Не удалось восстановить состояние Workspace:',
            error
        );
    }
}

// ============================================================================
// PUBLIC API
// ============================================================================

/**
 * Устанавливает видимость Sidebar.
 */
export function setSidebarVisible(visible: boolean): void {
    workspaceLayoutState.sidebarVisible = visible;

    persistSidebarVisibility(visible);
}

/**
 * Переключает Sidebar между открытым и закрытым состоянием.
 */
export function toggleSidebar(): void {
    setSidebarVisible(
        !workspaceLayoutState.sidebarVisible
    );
}

/**
 * Показывает Sidebar.
 */
export function showSidebar(): void {
    setSidebarVisible(true);
}

/**
 * Скрывает Sidebar.
 */
export function hideSidebar(): void {
    setSidebarVisible(false);
}
