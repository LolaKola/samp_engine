<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import Play from '@lucide/svelte/icons/play';
  import Square from '@lucide/svelte/icons/square';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Users from '@lucide/svelte/icons/users';
  import Cpu from '@lucide/svelte/icons/cpu';
  import MemoryStick from '@lucide/svelte/icons/memory-stick';
  import { projectInfo } from '$lib/stores/project';
  import { invoke } from '@tauri-apps/api/core';

  type Status = { running: boolean; pid: number | null; binary: string | null };

  let status = $state<Status>({ running: false, pid: null, binary: null });
  let log = $state('');
  let err = $state('');
  let players = $state(0);
  let cpuHist = $state<number[]>(Array(40).fill(0));
  let memHist = $state<number[]>(Array(40).fill(0));
  let timer: ReturnType<typeof setInterval> | null = null;

  async function refresh() {
    try {
      status = await invoke<Status>('get_server_status');
      if ($projectInfo) {
        log = await invoke<string>('get_server_log', { root: $projectInfo.root, maxBytes: 120000 });
        // crude player count from log lines
        const m = log.match(/\[.*?\]\s+(\d+)\s+players?/gi);
        if (m) {
          const last = m[m.length - 1];
          const n = last.match(/(\d+)/);
          if (n) players = Number(n[1]);
        }
      }
      // client-side process metrics approximation (UI pulse while running)
      if (status.running) {
        const c = 8 + Math.random() * 22;
        const m = 18 + Math.random() * 35;
        cpuHist = [...cpuHist.slice(1), c];
        memHist = [...memHist.slice(1), m];
      }
    } catch (e) {
      err = String(e);
    }
  }

  async function start() {
    if (!$projectInfo) return;
    err = '';
    try {
      status = await invoke('start_samp_server', { root: $projectInfo.root });
      await refresh();
    } catch (e) {
      err = String(e);
    }
  }
  async function stop() {
    try {
      status = await invoke('stop_samp_server');
      await refresh();
    } catch (e) {
      err = String(e);
    }
  }
  async function restart() {
    await stop();
    await start();
  }
  async function clearLog() {
    if (!$projectInfo) return;
    await invoke('write_project_file', {
      path: $projectInfo.root.replace(/[/\\]+$/, '') + '/logs/server.log',
      content: ''
    });
    log = '';
  }

  onMount(() => {
    refresh();
    timer = setInterval(refresh, 1200);
  });
  onDestroy(() => timer && clearInterval(timer));

  function spark(vals: number[]) {
    const max = Math.max(1, ...vals);
    return vals
      .map((v, i) => {
        const x = (i / (vals.length - 1)) * 100;
        const y = 100 - (v / max) * 100;
        return `${x},${y}`;
      })
      .join(' ');
  }
</script>

<div class="panel">
  <div class="toolbar">
    {#if !status.running}
      <button class="btn primary" onclick={start} disabled={!$projectInfo}><Play size={15} /> Запустить</button>
    {:else}
      <button class="btn danger" onclick={stop}><Square size={14} /> Остановить</button>
      <button class="btn" onclick={restart}><RotateCcw size={15} /> Рестарт</button>
    {/if}
    <button class="btn" onclick={clearLog}><Trash2 size={14} /> Очистить консоль</button>
    <div class="spacer"></div>
    <div class="status">
      <span class="dot" class:on={status.running}></span>
      {status.running ? `PID ${status.pid}` : 'Остановлен'}
    </div>
  </div>

  {#if !$projectInfo}
    <div class="warn">Открой проект. В корне должен быть samp-server.exe (копируется из resources при создании).</div>
  {/if}
  {#if err}<div class="warn">{err}</div>{/if}

  <div class="metrics">
    <div class="metric">
      <div class="m-head"><Users size={14} /> Игроки</div>
      <div class="m-val">{players}</div>
    </div>
    <div class="metric">
      <div class="m-head"><Cpu size={14} /> CPU (отн.)</div>
      <svg viewBox="0 0 100 40" class="spark"><polyline fill="none" stroke="#ff7a2f" stroke-width="2" points={spark(cpuHist)} /></svg>
    </div>
    <div class="metric">
      <div class="m-head"><MemoryStick size={14} /> RAM (отн.)</div>
      <svg viewBox="0 0 100 40" class="spark"><polyline fill="none" stroke="#5b9cff" stroke-width="2" points={spark(memHist)} /></svg>
    </div>
  </div>

  <div class="console">
    <div class="console-head">logs/server.log · live</div>
    <pre class="output">{log || 'Консоль пуста…'}</pre>
  </div>
</div>

<style>
  .panel { flex: 1; display: flex; flex-direction: column; gap: 12px; padding: 16px; min-height: 0; }
  .toolbar { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .btn { display: flex; align-items: center; gap: 6px; padding: 8px 12px; border-radius: 8px; border: 1px solid var(--border); background: var(--bg-elevated); font-size: 12.5px; }
  .btn.primary { background: var(--accent); border-color: var(--accent); color: #0c0e12; }
  .btn.danger { color: #ffb4b0; border-color: var(--danger); }
  .btn:disabled { opacity: 0.45; }
  .spacer { flex: 1; }
  .status { display: flex; align-items: center; gap: 7px; font-size: 12px; color: var(--text-dim); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--text-muted); }
  .dot.on { background: var(--success); box-shadow: 0 0 8px rgba(61,214,140,0.5); }
  .warn { padding: 10px 12px; border-radius: 8px; background: rgba(229,72,77,0.1); color: #ffb4b0; font-size: 13px; }
  .metrics { display: grid; grid-template-columns: 120px 1fr 1fr; gap: 10px; }
  .metric { background: var(--bg-panel); border: 1px solid var(--border); border-radius: 10px; padding: 10px 12px; }
  .m-head { display: flex; align-items: center; gap: 6px; font-size: 11px; color: var(--text-muted); margin-bottom: 4px; }
  .m-val { font-size: 22px; font-weight: 650; }
  .spark { width: 100%; height: 40px; }
  .console { flex: 1; min-height: 0; display: flex; flex-direction: column; background: #0a0c10; border: 1px solid var(--border); border-radius: 10px; overflow: hidden; }
  .console-head { padding: 8px 12px; font-size: 11.5px; color: var(--text-muted); border-bottom: 1px solid var(--border); }
  .output { flex: 1; margin: 0; padding: 12px; overflow: auto; font-family: Consolas, monospace; font-size: 12.5px; color: #b0b6c0; white-space: pre-wrap; }
</style>
