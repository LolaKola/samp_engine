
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

// Рабочие панели.
import EditorPanel from '$lib/components/panels/EditorPanel.svelte';
import CompilerPanel from '$lib/components/panels/CompilerPanel.svelte';
import MapPanel from '$lib/components/panels/MapPanel.svelte';
import ProjectPanel from '$lib/components/panels/ProjectPanel.svelte';
import ServerPanel from '$lib/components/panels/ServerPanel.svelte';
import SettingsPanel from '$lib/components/panels/SettingsPanel.svelte';
import CfgEditorPanel from '$lib/components/panels/CfgEditorPanel.svelte';
import DialogEditorPanel from '$lib/components/panels/DialogEditorPanel.svelte';
import TextDrawEditorPanel from '$lib/components/panels/TextDrawEditorPanel.svelte';
import AccessoriesPanel from '$lib/components/panels/AccessoriesPanel.svelte';
import AssetBrowserPanel from '$lib/components/panels/AssetBrowserPanel.svelte';

// ============================================================================
// WORKSPACE MODULE CONTRACT
// ============================================================================

export type WorkspaceModule = {
    id: ModuleId;

    label: string;

    icon: Component;

    panel: Component;

    badge?: string;

    badgeTone?: 'success' | 'warning';
};

export type WorkspaceNavigationGroup = {
    title: string;

    items: readonly WorkspaceModule[];
};

// ============================================================================
// MODULE DEFINITIONS
// ============================================================================

// Редактор Pawn и Visual Blueprint.
const editorModule = {
    id: 'editor',
    label: 'Редактор',
    icon: FileCode,
    panel: EditorPanel
} satisfies WorkspaceModule;

// Компиляция и диагностика.
const compilerModule = {
    id: 'compiler',
    label: 'Компилятор',
    icon: Hammer,
    panel: CompilerPanel
} satisfies WorkspaceModule;

// Единый Asset Browser.
const assetsModule = {
    id: 'assets',
    label: 'Ресурсы',
    icon: Package,
    panel: AssetBrowserPanel
} satisfies WorkspaceModule;

// Редактор карты.
const mapModule = {
    id: 'map',
    label: 'Map Editor',
    icon: Map,
    panel: MapPanel,
    badge: 'VK',
    badgeTone: 'success'
} satisfies WorkspaceModule;

// Управление проектом.
const projectModule = {
    id: 'project',
    label: 'Проект',
    icon: FolderOpen,
    panel: ProjectPanel
} satisfies WorkspaceModule;

// SA-MP Server.
const serverModule = {
    id: 'server',
    label: 'Сервер',
    icon: Server,
    panel: ServerPanel
} satisfies WorkspaceModule;

// Конфигурация сервера.
const configModule = {
    id: 'cfg',
    label: 'server.cfg',
    icon: FileCog,
    panel: CfgEditorPanel
} satisfies WorkspaceModule;

// Диалоги.
const dialogsModule = {
    id: 'dialogs',
    label: 'Диалоги',
    icon: MessageSquare,
    panel: DialogEditorPanel
} satisfies WorkspaceModule;

// UI и HUD.
const uiBuilderModule = {
    id: 'ui_builder',
    label: 'UI / HUD',
    icon: LayoutDashboard,
    panel: TextDrawEditorPanel
} satisfies WorkspaceModule;

// Аксессуары персонажей.
const accessoriesModule = {
    id: 'accessories',
    label: 'Аксессуары',
    icon: Shirt,
    panel: AccessoriesPanel,
    badge: 'WIP',
    badgeTone: 'warning'
} satisfies WorkspaceModule;

// Настройки приложения.
const settingsModule = {
    id: 'settings',
    label: 'Настройки',
    icon: Settings,
    panel: SettingsPanel
} satisfies WorkspaceModule;

// ============================================================================
// COMPLETE MODULE REGISTRY
// ============================================================================

// Реестр является единым источником истины для Workspace.
export const WORKSPACE_MODULES: readonly WorkspaceModule[] = [
    editorModule,
    compilerModule,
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
            compilerModule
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

export function findWorkspaceModule(
    id: ModuleId
): WorkspaceModule {
    return WORKSPACE_MODULES.find(
        (module) => module.id === id
    ) ?? editorModule;
}
