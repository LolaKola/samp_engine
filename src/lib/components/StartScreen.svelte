<script lang="ts">
  import { goto } from '$app/navigation';
  import { open } from '@tauri-apps/plugin-dialog';
  import Box from '@lucide/svelte/icons/box';
  import FilePlus2 from '@lucide/svelte/icons/file-plus-2';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Clock from '@lucide/svelte/icons/clock';
  import ArrowUpDown from '@lucide/svelte/icons/arrow-up-down';
  import {
    createProject,
    openProject,
    projectInfo,
    recentProjects,
    sortRecent,
    clearRecent
  } from '$lib/stores/project';

  let name = $state('MyGamemode');
  let busy = $state(false);
  let error = $state('');
  let sortBy = $state<'date' | 'name'>('date');

  async function onNew() {
    error = '';
    busy = true;
    try {
      const parent = await open({ directory: true, multiple: false, title: 'Куда создать проект?' });
      if (!parent || typeof parent !== 'string') return;
      await createProject(parent, name.trim() || 'MyGamemode');
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function onOpen() {
    error = '';
    busy = true;
    try {
      const root = await open({
        directory: true,
        multiple: false,
        title: 'Папка проекта (samp_engine.project.json)'
      });
      if (!root || typeof root !== 'string') return;
      await openProject(root);
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function openRecent(root: string) {
    error = '';
    busy = true;
    try {
      await openProject(root);
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function toggleSort() {
    sortBy = sortBy === 'date' ? 'name' : 'date';
    sortRecent(sortBy);
  }

  function fmtDate(ts: number) {
    const d = new Date(ts);
    return d.toLocaleString();
  }
</script>

<div class="start">
  <div class="left">
    <header class="hero">
      <div class="logo"><Box size={28} strokeWidth={1.5} /></div>
      <div>
        <h1>Samp Engine</h1>
        <p>Проект · визуал · Pawn · сервер</p>
      </div>
    </header>

    <label class="name-field">
      <span>Имя нового проекта</span>
      <input bind:value={name} placeholder="MyGamemode" />
    </label>

    <h2>Начать работу</h2>
    <div class="actions">
      <button class="action primary" onclick={onNew} disabled={busy}>
        <div class="icon-box"><FilePlus2 size={18} /></div>
        <span class="text"><b>Новый проект</b><small>Папка + pawno + includes</small></span>
        <ChevronRight size={16} class="chev" />
      </button>
      <button class="action" onclick={onOpen} disabled={busy}>
        <div class="icon-box"><FolderOpen size={18} /></div>
        <span class="text"><b>Открыть проект</b><small>samp_engine.project.json</small></span>
        <ChevronRight size={16} class="chev" />
      </button>
      <button class="action" onclick={() => goto('/workspace')} disabled={busy}>
        <div class="icon-box"><Box size={18} /></div>
        <span class="text"><b>Быстрый старт</b><small>Без папки на диске</small></span>
        <ChevronRight size={16} class="chev" />
      </button>
    </div>

    {#if error}<div class="err">{error}</div>{/if}
    {#if $projectInfo}<div class="ok">{$projectInfo.manifest.name}</div>{/if}
  </div>

  <div class="right">
    <div class="recent-head">
      <h2><Clock size={14} /> Недавние проекты</h2>
      <div class="rh-actions">
        <button class="icon-btn" title="Сортировка" onclick={toggleSort}>
          <ArrowUpDown size={14} /> {sortBy === 'date' ? 'дата' : 'имя'}
        </button>
        {#if $recentProjects.length}
          <button class="icon-btn" onclick={clearRecent}>очистить</button>
        {/if}
      </div>
    </div>
    {#if $recentProjects.length === 0}
      <div class="empty">Пока пусто — открой или создай проект</div>
    {:else}
      <div class="recent-list">
        {#each $recentProjects as r}
          <button class="recent" onclick={() => openRecent(r.root)} disabled={busy}>
            <div class="r-top">
              <b>{r.name}</b>
              <span>{fmtDate(r.openedAt)}</span>
            </div>
            <small>{r.root}</small>
          </button>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .start {
    flex: 1; display: grid; grid-template-columns: 1fr 1fr; gap: 24px;
    padding: 36px 40px; max-width: 1100px; margin: 0 auto; width: 100%;
    align-content: center;
  }
  @media (max-width: 900px) {
    .start { grid-template-columns: 1fr; }
  }
  .hero { display: flex; gap: 14px; align-items: center; margin-bottom: 18px; }
  .logo {
    width: 52px; height: 52px; border-radius: 14px; display: grid; place-items: center;
    background: linear-gradient(135deg, #ff7a2f, #ff9a5a); color: #0c0e12;
  }
  h1 { font-size: 24px; font-weight: 700; }
  .hero p, h2 { font-size: 12px; color: var(--text-muted); }
  h2 { text-transform: uppercase; letter-spacing: 0.5px; margin: 12px 0 10px; display: flex; align-items: center; gap: 6px; }
  .name-field { display: flex; flex-direction: column; gap: 6px; }
  .name-field span { font-size: 12px; color: var(--text-muted); }
  .name-field input {
    padding: 10px 12px; border-radius: 8px; background: var(--bg-panel);
    border: 1px solid var(--border); color: var(--text);
  }
  .actions { display: flex; flex-direction: column; gap: 8px; }
  .action {
    display: flex; align-items: center; gap: 12px; padding: 14px;
    border-radius: 12px; background: var(--bg-panel); border: 1px solid var(--border); text-align: left;
  }
  .action:hover:not(:disabled) { border-color: var(--accent); }
  .action.primary {
    background: color-mix(in srgb, var(--accent) 14%, var(--bg-panel));
    border-color: color-mix(in srgb, var(--accent) 35%, var(--border));
  }
  .icon-box {
    width: 36px; height: 36px; border-radius: 10px; display: grid; place-items: center;
    background: var(--accent-soft); color: var(--accent);
  }
  .text { display: flex; flex-direction: column; gap: 2px; flex: 1; }
  .text b { font-size: 14px; }
  .text small { font-size: 12px; color: var(--text-muted); }
  :global(.chev) { color: var(--text-muted); }
  .err { margin-top: 10px; padding: 10px; border-radius: 8px; background: rgba(229,72,77,0.12); color: #ffb4b0; font-size: 13px; }
  .ok { margin-top: 10px; padding: 10px; border-radius: 8px; background: rgba(61,214,140,0.1); color: #3dd68c; font-size: 12.5px; }

  .right {
    background: var(--bg-panel); border: 1px solid var(--border); border-radius: 16px;
    padding: 16px; min-height: 320px; display: flex; flex-direction: column;
  }
  .recent-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .recent-head h2 { margin: 0; }
  .rh-actions { display: flex; gap: 6px; }
  .icon-btn {
    padding: 4px 8px; border-radius: 6px; font-size: 11.5px; color: var(--text-dim);
    border: 1px solid var(--border); display: flex; align-items: center; gap: 4px;
  }
  .recent-list { margin-top: 12px; display: flex; flex-direction: column; gap: 6px; overflow: auto; }
  .recent {
    text-align: left; padding: 10px 12px; border-radius: 10px;
    border: 1px solid var(--border-soft); background: var(--bg-elevated);
  }
  .recent:hover { border-color: var(--accent); }
  .r-top { display: flex; justify-content: space-between; gap: 8px; margin-bottom: 2px; }
  .r-top b { font-size: 13px; }
  .r-top span { font-size: 11px; color: var(--text-muted); white-space: nowrap; }
  .recent small { font-size: 11px; color: var(--text-muted); word-break: break-all; }
  .empty { margin-top: 24px; text-align: center; color: var(--text-muted); font-size: 13px; }
</style>
