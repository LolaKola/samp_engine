import type { Component } from 'svelte';
import type { ModuleId } from '$lib/stores/app';

// Иконки навигации.
import FileCode from '@lucide/svelte/icons/file-code';
import Hammer from '@lucide/svelte/icons/hammer';
import Map from '@lucide/svelte/icons/map';
import FolderOpen from '@lucide/svelte/icons/folder-open';
import Settings from '@lucide/svelte/icons/settings';
import Server from '@lucide/svelte/icons/server';
import FileCog from '@lucide/svelte/icons/file-cog';
import MessageSquare from '@lucide/svelte/icons/message-square';
import LayoutDashboard from '@lucide/svelte/icons/layout-dashboard';
import Shirt from '@lucide/svelte/icons/shirt';
import Package from '@lucide/svelte/icons/package';
import BookOpen from '@lucide/svelte/icons/book-open';


// Рабочие панели.
import EditorPanel from '$lib/components/panels/EditorPanel.svelte';
import CompilerPanel from '$lib/components/panels/CompilerPanel.svelte';
import MapPanel from '$lib/components/map-editor/MapEditor.svelte';
import ProjectPanel from '$lib/components/panels/ProjectPanel.svelte';
import ServerPanel from '$lib/components/panels/ServerPanel.svelte';
import SettingsPanel from '$lib/components/panels/SettingsPanel.svelte';
import CfgEditorPanel from '$lib/components/panels/CfgEditorPanel.svelte';
import DialogEditorPanel from '$lib/components/panels/DialogEditorPanel.svelte';
import TextDrawEditorPanel from '$lib/components/panels/TextDrawEditorPanel.svelte';
import AccessoriesPanel from '$lib/components/panels/AccessoriesPanel.svelte';
import AssetBrowserPanel from '$lib/components/panels/AssetBrowserPanel.svelte';
import IncludesPanel from '$lib/components/panels/IncludesPanel.svelte';

// ============================================================================
// WORKSPACE MODULE CONTRACT
// ============================================================================

export type WorkspaceModule = {
    /** Уникальный идентификатор модуля. */
    id: ModuleId;

    /** Название для Sidebar, вкладок и Dashboard. */
    label: string;

    /** Краткое описание назначения модуля. */
    description: string;

    /** Иконка навигации. */
    icon: Component;

    /** Основная рабочая панель. */
    panel: Component;

    /** Необязательная метка состояния. */
    badge?: string;

    /** Цвет метки состояния. */
    badgeTone?: 'success' | 'warning';
};

export type WorkspaceNavigationGroup = {
    title: string;
    items: readonly WorkspaceModule[];
};

// ============================================================================
// MODULE DEFINITIONS
// ============================================================================

// Pawn Editor и Visual Blueprint.
const editorModule = {
    id: 'editor',
    label: 'Редактор',
    description: 'Pawn Source и визуальное программирование',
    icon: FileCode,
    panel: EditorPanel
} satisfies WorkspaceModule;

// Компиляция и диагностика.
const compilerModule = {
    id: 'compiler',
    label: 'Компилятор',
    description: 'Сборка, ошибки и предупреждения',
    icon: Hammer,
    panel: CompilerPanel
} satisfies WorkspaceModule;

// Библиотека функций, Native и символов из Pawn Include Index.
const includesModule = {
    id: 'includes',
    label: 'Includes',
    description: 'Функции и символы подключённых Pawn .inc',
    icon: BookOpen,
    panel: IncludesPanel
} satisfies WorkspaceModule;

// Единый менеджер ресурсов.
const assetsModule = {
    id: 'assets',
    label: 'Ресурсы',
    description: 'Модели, текстуры и игровые файлы',
    icon: Package,
    panel: AssetBrowserPanel
} satisfies WorkspaceModule;

// Редактор игровой карты.
const mapModule = {
    id: 'map',
    label: 'Map Editor',
    description: 'Пространство сцены и игровые объекты',
    icon: Map,
    panel: MapPanel,
    badge: 'VK',
    badgeTone: 'success'
} satisfies WorkspaceModule;

// Управление файлами и структурой проекта.
const projectModule = {
    id: 'project',
    label: 'Проект',
    description: 'Файлы, каталоги и структура проекта',
    icon: FolderOpen,
    panel: ProjectPanel
} satisfies WorkspaceModule;

// Управление SA-MP сервером.
const serverModule = {
    id: 'server',
    label: 'Сервер',
    description: 'Запуск, остановка и состояние сервера',
    icon: Server,
    panel: ServerPanel
} satisfies WorkspaceModule;

// Редактор server.cfg.
const configModule = {
    id: 'cfg',
    label: 'server.cfg',
    description: 'Параметры и конфигурация сервера',
    icon: FileCog,
    panel: CfgEditorPanel
} satisfies WorkspaceModule;

// Редактор игровых диалогов.
const dialogsModule = {
    id: 'dialogs',
    label: 'Диалоги',
    description: 'Создание и настройка игровых диалогов',
    icon: MessageSquare,
    panel: DialogEditorPanel
} satisfies WorkspaceModule;

// Конструктор TextDraw и HUD.
const uiBuilderModule = {
    id: 'ui_builder',
    label: 'UI / HUD',
    description: 'TextDraw, интерфейс и игровые элементы',
    icon: LayoutDashboard,
    panel: TextDrawEditorPanel
} satisfies WorkspaceModule;

// Аксессуары персонажей.
const accessoriesModule = {
    id: 'accessories',
    label: 'Аксессуары',
    description: 'Аксессуары и настройки персонажей',
    icon: Shirt,
    panel: AccessoriesPanel,
    badge: 'WIP',
    badgeTone: 'warning'
} satisfies WorkspaceModule;

// Настройки приложения.
const settingsModule = {
    id: 'settings',
    label: 'Настройки',
    description: 'Темы, интерфейс и параметры приложения',
    icon: Settings,
    panel: SettingsPanel
} satisfies WorkspaceModule;

// ============================================================================
// COMPLETE MODULE REGISTRY
// ============================================================================

// Единый источник истины для всех инструментов Workspace.
export const WORKSPACE_MODULES: readonly WorkspaceModule[] = [
    editorModule,
    compilerModule,
    includesModule,
    assetsModule,
    mapModule,
    projectModule,
    serverModule,
    configModule,
    dialogsModule,
    uiBuilderModule,
    accessoriesModule,
    settingsModule
];

// ============================================================================
// NAVIGATION GROUPS
// ============================================================================

export const WORKSPACE_NAV_GROUPS: readonly WorkspaceNavigationGroup[] = [
    {
        title: 'Разработка',
        items: [
            editorModule,
            compilerModule,
            includesModule
        ]
    },
    {
        title: '3D и визуал',
        items: [
            assetsModule,
            mapModule,
            dialogsModule,
            uiBuilderModule,
            accessoriesModule
        ]
    },
    {
        title: 'Проект',
        items: [
            projectModule,
            serverModule,
            configModule
        ]
    }
];

// Настройки располагаются отдельно в нижней части Sidebar.
export const WORKSPACE_SETTINGS_MODULE = settingsModule;

// ============================================================================
// MODULE LOOKUP
// ============================================================================

/**
 * Возвращает описание модуля по идентификатору.
 *
 * При неизвестном идентификаторе используется основной редактор.
 */
export function findWorkspaceModule(
    id: ModuleId
): WorkspaceModule {
    return WORKSPACE_MODULES.find(
        (module) => module.id === id
    ) ?? editorModule;
}