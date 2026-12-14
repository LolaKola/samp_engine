<script lang="ts">
  import {
    projectInfo,
    projectTree,
    refreshTree,
    type TreeNode
  } from '$lib/stores/project';
  import { appSettings } from '$lib/stores/app';
  import { activeModule, editorMode } from '$lib/stores/app';
  import { openPawnDocument } from '$lib/stores/pawnEditor';
  import Folder from '@lucide/svelte/icons/folder';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import FileCode from '@lucide/svelte/icons/file-code';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import PanelShell from '$lib/components/PanelShell.svelte';
  import { projectClient } from '$lib/features/workspace/application/project-client';
  import { onMount } from 'svelte';

  let openPaths = $state<Set<string>>(new Set());

  onMount(() => {
    refreshTree();
  });

  function toggle(path: string) {
    const n = new Set(openPaths);
    if (n.has(path)) n.delete(path);
    else n.add(path);
    openPaths = n;
  }

  async function openNative(path: string) {
    try {
      await projectClient.openNativePath(path);
    } catch (e) {
      console.error(e);
    }
  }

function isPawnFile(name: string): boolean {
  return /\.(pwn|inc)$/i.test(name);
}

async function openFile(path: string, name: string) {
  try {
    if (isPawnFile(name)) {
      await openPawnDocument(path);

      activeModule.set('editor');
      editorMode.set('pawn');

      return;
    }

    await openNative(path);
  } catch (error) {
    console.error('Не удалось открыть файл:', error);
    window.alert(String(error));
  }
}

  function colorFor(name: string) {
    if (name.endsWith('.pwn')) return '#ff7a2f';
    if (name.endsWith('.inc')) return '#5b9cff';
    if (name.endsWith('.cfg')) return '#3dd68c';
    if (name.endsWith('.json')) return '#c586c0';
    if (name.endsWith('.amx')) return '#e8c547';
    if (name.endsWith('.exe') || name.endsWith('.dll')) return '#8f96a3';
    return '#b0b6c0';
  }
</script>

<PanelShell
  icon={FolderOpen}
  title="Проект"
  subtitle={$projectInfo ? $projectInfo.manifest.name : 'Не открыт'}
>
  {#snippet actions()}
    <button class="icon-btn" onclick={() => refreshTree()} title="Обновить дерево">
      <RefreshCw size={15} />
    </button>
  {/snippet}

  {#if $appSettings.gta_sa_path}
    <div class="gta">
      <div class="gta-head">GTA San Andreas</div>
      <button class="gta-row" onclick={() => openNative($appSettings.gta_sa_path)}>
        <Folder size={14} class="folder" />
        <span class="gta-path">{$appSettings.gta_sa_path}</span>
        <ExternalLink size={12} />
      </button>
    </div>
  {/if}

  {#if !$projectInfo}
    <div class="empty">Создай или открой проект</div>
  {:else}
    <div class="tree">
      {#each $projectTree as node}
        {@render treeNode(node, 0)}
      {/each}
    </div>
  {/if}
</PanelShell>

{#snippet treeNode(node: TreeNode, depth: number)}
  {#if node.is_dir}
    <div class="dir">
      <button class="row" style="padding-left: {8 + depth * 14}px" onclick={() => toggle(node.path)}>
        {#if openPaths.has(node.path)}
          <ChevronDown size={14} />
          <FolderOpen size={15} class="folder" />
        {:else}
          <ChevronRight size={14} />
          <Folder size={15} class="folder" />
        {/if}
        <span class="name folder-name">{node.name}</span>
      </button>
      {#if openPaths.has(node.path)}
        {#each node.children as child}
          {@render treeNode(child, depth + 1)}
        {/each}
      {/if}
    </div>
  {:else}
    <button
      class="row file"
      style="padding-left: {8 + depth * 14 + 14}px"
      title={isPawnFile(node.name) ? 'Открыть в Pawn Editor' : 'Открыть в системе'}
      onclick={() => openFile(node.path, node.name)}
    >
      <FileCode size={14} style="color: {colorFor(node.name)}" />
      <span class="name" style="color: {colorFor(node.name)}">{node.name}</span>

      {#if !isPawnFile(node.name)}
        <ExternalLink size={11} class="ext" />
      {/if}
    </button>
  {/if}
{/snippet}

<style>
  .icon-btn {
    width: 32px; height: 32px;
    display: grid; place-items: center;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--text-dim);
  }
  .icon-btn:hover { border-color: var(--accent); color: var(--accent); transform: translateY(-1px); }

  .gta {
    padding: 10px 12px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius);
  }
  .gta-head {
    font-size: 10px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.6px; color: var(--text-muted); margin-bottom: 6px;
  }
  .gta-row {
    display: flex; align-items: center; gap: 8px; width: 100%;
    padding: 6px 8px; border-radius: var(--radius-sm);
    font-size: 12px; color: var(--text-dim); text-align: left;
  }
  .gta-row:hover { background: var(--bg-elevated); color: var(--text); }
  .gta-path { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }

  .tree {
    flex: 1; overflow: auto; min-height: 200px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius); padding: 6px;
  }
  .row {
    display: flex; align-items: center; gap: 7px; width: 100%;
    padding: 5px 8px; border-radius: 6px;
    font-size: 12.5px; color: var(--text-dim); text-align: left;
  }
  .row:hover { background: var(--bg-elevated); color: var(--text); }
  :global(.folder) { color: #e8c547; }
  .folder-name { color: var(--text); font-weight: 500; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  :global(.ext) { opacity: 0.4; }

  .empty {
    padding: 40px 20px; text-align: center;
    color: var(--text-muted); font-size: 13px;
  }
</style>