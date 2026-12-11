<script lang="ts">
  import SideBar from '$lib/components/SideBar.svelte';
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
  import { activeModule, type ModuleId } from '$lib/stores/app';

  let { children } = $props();
  let active = $state<ModuleId>('editor');
  activeModule.subscribe((v) => (active = v));

  const labels: Record<string, string> = {
    assets: 'Ресурсы',
    editor: 'Редактор', compiler: 'Компилятор', map: 'Map Editor', project: 'Проект',
    server: 'Сервер', cfg: 'server.cfg', settings: 'Настройки', dialogs: 'Диалоги',
    ui_builder: 'UI / HUD', accessories: 'Аксессуары'
  };
</script>

<div class="body">
  <SideBar />
  <main class="workspace">
    {#if active === 'editor'}<EditorPanel />
    {:else if active === 'compiler'}<CompilerPanel />
    {:else if active === 'assets'}<AssetBrowserPanel />
    {:else if active === 'map'}<MapPanel />
    {:else if active === 'project'}<ProjectPanel />
    {:else if active === 'server'}<ServerPanel />
    {:else if active === 'cfg'}<CfgEditorPanel />
    {:else if active === 'dialogs'}<DialogEditorPanel />
    {:else if active === 'ui_builder'}<TextDrawEditorPanel />
    {:else if active === 'accessories'}<AccessoriesPanel />
    {:else if active === 'settings'}<SettingsPanel />
    {:else}{@render children()}{/if}
  </main>
</div>
<footer class="statusbar">
  <div class="left"><span class="pill">Samp Engine v0.1.0</span><span class="sep">·</span><span>{labels[active] ?? active}</span></div>
  <div class="right"><span class="dot online"></span><span>Готов</span></div>
</footer>
<style>
  .body { flex: 1; display: flex; min-height: 0; }
  .workspace { flex: 1; overflow: hidden; display: flex; flex-direction: column; background: var(--bg); }
  .statusbar { height: var(--statusbar-h); display: flex; align-items: center; justify-content: space-between; padding: 0 14px; font-size: 11.5px; color: var(--text-dim); background: var(--bg-panel); border-top: 1px solid var(--border); flex-shrink: 0; }
  .left, .right { display: flex; align-items: center; gap: 8px; }
  .pill { font-weight: 500; color: var(--text-muted); }
  .sep { opacity: 0.35; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--text-muted); }
  .dot.online { background: var(--success); box-shadow: 0 0 8px rgba(61, 214, 140, 0.55); }
</style>
