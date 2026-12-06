<script lang="ts">
  import Play from '@lucide/svelte/icons/play';
  import FolderSearch from '@lucide/svelte/icons/folder-search';
  import Package from '@lucide/svelte/icons/package';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import {
    projectInfo,
    includeIndex,
    compileLog,
    lastCompile,
    compileMain,
    detectPawncc,
    refreshIncludes,
    saveManifest
  } from '$lib/stores/project';
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';

  let busy = $state(false);
  let err = $state('');

  onMount(() => {
    if ($projectInfo) refreshIncludes().catch(console.warn);
  });

  async function pickPawncc() {
    const f = await open({ multiple: false, title: 'pawncc.exe' });
    if (!f || typeof f !== 'string' || !$projectInfo) return;
    $projectInfo.manifest.settings.pawncc_path = f;
    projectInfo.set($projectInfo);
    await saveManifest();
  }

  async function autoDetect() {
    const list = await detectPawncc();
    if (list.length && $projectInfo) {
      const root = $projectInfo.root.replace(/\\/g, '/');
      const hit = list[0].replace(/\\/g, '/');
      $projectInfo.manifest.settings.pawncc_path = hit.startsWith(root)
        ? hit.slice(root.length).replace(/^\//, '')
        : list[0];
      projectInfo.set($projectInfo);
      await saveManifest();
      err = '';
    } else {
      err = 'pawncc не найден — положи pawno/ в проект или укажи путь';
    }
  }

  async function run() {
    err = '';
    busy = true;
    try {
      await compileMain();
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }

  function clearLog() {
    compileLog.set('');
  }

  // unique files by name
  const uniqueFiles = $derived.by(() => {
    const files = $includeIndex?.files ?? [];
    const map = new Map<string, (typeof files)[0]>();
    for (const f of files) {
      const key = f.name.toLowerCase();
      if (!map.has(key) || f.natives.length > (map.get(key)?.natives.length ?? 0)) {
        map.set(key, f);
      }
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  });
</script>

<div class="panel">
  <header>
    <h2>Компилятор Pawn</h2>
    <p>pawncc из <code>pawno/</code> · includes из <code>pawno/include/</code></p>
  </header>

  {#if !$projectInfo}
    <div class="warn">Открой проект — компиляция идёт в папку проекта.</div>
  {:else}
    <div class="grid">
      <div class="card"><span class="label">Проект</span><b>{$projectInfo.manifest.name}</b></div>
      <div class="card"><span class="label">Скрипт</span><b>{$projectInfo.manifest.main_script}</b></div>
      <div class="card">
        <span class="label">Natives</span>
        <b>{$includeIndex?.natives.length ?? 0}</b>
        <small>{uniqueFiles.length} .inc</small>
      </div>
    </div>

    <div class="row">
      <label>
        pawncc
        <input
          value={$projectInfo.manifest.settings.pawncc_path}
          oninput={(e) => {
            if (!$projectInfo) return;
            $projectInfo.manifest.settings.pawncc_path = e.currentTarget.value;
            projectInfo.set($projectInfo);
          }}
          placeholder="pawno/pawncc.exe"
        />
      </label>
      <button class="btn" onclick={pickPawncc}><FolderSearch size={15} /> Обзор</button>
      <button class="btn" onclick={autoDetect}>Авто</button>
      <button class="btn" onclick={() => refreshIncludes()}><Package size={15} /> Index</button>
      <button class="btn primary" onclick={run} disabled={busy}>
        <Play size={15} /> {busy ? '…' : 'Собрать'}
      </button>
    </div>

    {#if err}<div class="warn">{err}</div>{/if}
    {#if $lastCompile}
      <div class="result" class:ok={$lastCompile.success}>
        {$lastCompile.success ? 'OK' : 'FAIL'} · {$lastCompile.exit_code}
        {#if $lastCompile.output_amx} · {$lastCompile.output_amx}{/if}
      </div>
    {/if}

    <div class="log-head">
      <span>Консоль</span>
      <button class="btn sm" onclick={clearLog}><Trash2 size={13} /> Очистить</button>
    </div>
    <pre class="log">{$compileLog || 'Лог компиляции…'}</pre>

    <div class="incs">
      <div class="log-head">
        <span>Найденные includes ({uniqueFiles.length})</span>
        <button class="btn sm" onclick={() => refreshIncludes()}><Package size={13} /> Обновить</button>
      </div>
      {#if uniqueFiles.length === 0}
        <div class="empty">Нажми Index — просканировать pawno/include</div>
      {:else}
        <div class="inc-list">
          {#each uniqueFiles as f}
            <div class="inc">
              <b>{f.name}</b>
              <span>{f.natives.length} natives · {f.defines.length} defines · {f.includes.length} #include</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .panel { flex: 1; overflow: auto; padding: 18px; display: flex; flex-direction: column; gap: 12px; }
  h2 { font-size: 16px; font-weight: 650; }
  header p { font-size: 12px; color: var(--text-muted); }
  code { color: var(--accent); }
  .warn { padding: 10px 12px; border-radius: 8px; background: rgba(229,72,77,0.1); color: #ffb4b0; font-size: 13px; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
  .card { padding: 10px 12px; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 8px; }
  .label { font-size: 10px; text-transform: uppercase; color: var(--text-muted); }
  .card b { display: block; font-size: 13px; margin-top: 2px; }
  .card small { font-size: 11px; color: var(--text-muted); }
  .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: end; }
  label { flex: 1; min-width: 200px; display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--text-muted); }
  input { padding: 8px 10px; }
  .btn { display: flex; align-items: center; gap: 6px; padding: 8px 12px; border-radius: 8px; border: 1px solid var(--border); background: var(--bg-elevated); font-size: 12.5px; color: var(--text); }
  .btn.sm { padding: 4px 8px; font-size: 11.5px; }
  .btn.primary { background: var(--accent); border-color: var(--accent); color: #0c0e12; }
  .result { padding: 8px 12px; border-radius: 8px; font-size: 13px; background: rgba(229,72,77,0.1); color: #ffb4b0; }
  .result.ok { background: rgba(61,214,140,0.12); color: #3dd68c; }
  .log-head { display: flex; align-items: center; justify-content: space-between; font-size: 12px; font-weight: 600; color: var(--text-dim); }
  .log { min-height: 120px; max-height: 220px; margin: 0; padding: 12px; background: #0a0c10; border: 1px solid var(--border); border-radius: 8px; font-family: Consolas, monospace; font-size: 12px; color: #b0b6c0; white-space: pre-wrap; overflow: auto; }
  .inc-list { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 8px; }
  .inc { padding: 10px 12px; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 8px; display: flex; flex-direction: column; gap: 2px; }
  .inc b { font-size: 12.5px; }
  .inc span { font-size: 11px; color: var(--text-muted); }
  .empty { font-size: 12.5px; color: var(--text-muted); padding: 8px 0; }
</style>
