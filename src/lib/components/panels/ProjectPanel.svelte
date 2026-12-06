<script lang="ts">
  import {
    projectInfo,
    projectTree,
    refreshTree,
    type TreeNode
  } from '$lib/stores/project';
  import { appSettings } from '$lib/stores/app';
  import Folder from '@lucide/svelte/icons/folder';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import FileCode from '@lucide/svelte/icons/file-code';
  import File from '@lucide/svelte/icons/file';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { invoke } from '@tauri-apps/api/core';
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
      await invoke('open_path_native', { path });
    } catch (e) {
      console.error(e);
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

<div class="panel">
  <div class="head">
    <div>
      <h2>Проект</h2>
      {#if $projectInfo}
        <span class="path">{$projectInfo.manifest.name}</span>
      {:else}
        <span class="path">Не открыт</span>
      {/if}
    </div>
    <button class="icon" onclick={() => refreshTree()}><RefreshCw size={14} /></button>
  </div>

  {#if $appSettings.gta_sa_path}
    <div class="gta">
      <div class="gta-title">GTA SA</div>
      <button class="row file" onclick={() => openNative($appSettings.gta_sa_path)}>
        <Folder size={14} class="folder" />
        <span class="name">{$appSettings.gta_sa_path}</span>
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
</div>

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
      title="Открыть в системе"
      onclick={() => openNative(node.path)}
    >
      <FileCode size={14} style="color: {colorFor(node.name)}" />
      <span class="name" style="color: {colorFor(node.name)}">{node.name}</span>
      <ExternalLink size={11} class="ext" />
    </button>
  {/if}
{/snippet}

<style>
  .panel { flex: 1; display: flex; flex-direction: column; min-height: 0; padding: 16px; }
  .head { display: flex; justify-content: space-between; margin-bottom: 10px; }
  h2 { font-size: 15px; font-weight: 600; }
  .path { font-size: 11.5px; color: var(--text-muted); }
  .icon { width: 30px; height: 30px; display: grid; place-items: center; border-radius: 8px; border: 1px solid var(--border); }
  .tree { flex: 1; overflow: auto; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 8px; padding: 6px; }
  .row { display: flex; align-items: center; gap: 7px; width: 100%; padding: 5px 8px; border-radius: 6px; font-size: 12.5px; color: var(--text-dim); text-align: left; }
  .row:hover { background: var(--bg-elevated); color: var(--text); }
  :global(.folder) { color: #e8c547; }
  .folder-name { color: var(--text); font-weight: 500; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  :global(.ext) { opacity: 0.4; }
  .empty { color: var(--text-muted); padding: 20px; }
  .gta { margin-bottom: 10px; padding: 8px; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 8px; }
  .gta-title { font-size: 10px; text-transform: uppercase; color: var(--text-muted); margin-bottom: 4px; }
</style>
