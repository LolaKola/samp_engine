<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import Play from '@lucide/svelte/icons/play';
  import Square from '@lucide/svelte/icons/square';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Users from '@lucide/svelte/icons/users';
  import Cpu from '@lucide/svelte/icons/cpu';
  import MemoryStick from '@lucide/svelte/icons/memory-stick';
  import ServerIcon from '@lucide/svelte/icons/server';
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import PanelShell from '$lib/components/PanelShell.svelte';
  import { projectInfo } from '$lib/stores/project';
  import { invoke } from '@tauri-apps/api/core';

  type Status = { running: boolean; pid: number | null; binary: string | null };
  type ServerMetrics = {
    cpu_percent: number;
    memory_mb: number;
  };

  let status = $state<Status>({ running: false, pid: null, binary: null });
  let log = $state('');
  let err = $state('');
  let players = $state(0);
  let cpuHist = $state<number[]>(Array(40).fill(0));
  let memHist = $state<number[]>(Array(40).fill(0));
  let timer: ReturnType<typeof setInterval> | null = null;
  let actionPending = $state(false);
  let refreshInFlight = false;

  // Опрос статуса и чтение логов без параллельных запросов.
  async function refresh() {
    if (refreshInFlight) return;

    refreshInFlight = true;

    const expectedRoot = $projectInfo?.root ?? null;

    try {
      const nextStatus = await invoke<Status>('get_server_status');

      status = nextStatus;

      if (expectedRoot) {
        const nextLog = await invoke<string>('get_server_log', {
          root: expectedRoot,
          maxBytes: 120000
        });

        // Не позволяем ответу старого проекта перезаписать новый.
        if ($projectInfo?.root === expectedRoot) {
          log = nextLog;

          players = 0;

          const matches = log.match(/\[.*?\]\s+(\d+)\s+players?/gi);

          if (matches?.length) {
            const last = matches[matches.length - 1];
            const count = last.match(/(\d+)/);

            if (count) {
              players = Number(count[1]);
            }
          }
        }
      } else {
        log = '';
        players = 0;
      }

      if (nextStatus.running && nextStatus.pid !== null) {
        const metrics = await invoke<ServerMetrics>('get_server_metrics');

        cpuHist = [...cpuHist.slice(1), metrics.cpu_percent];
        memHist = [...memHist.slice(1), metrics.memory_mb];
      } else {
        cpuHist = [...cpuHist.slice(1), 0];
        memHist = [...memHist.slice(1), 0];
      }
    } catch (e) {
      if (!actionPending) {
        err = String(e);
      }
    } finally {
      refreshInFlight = false;
    }
  }

  async function start() {
    const info = $projectInfo;

    if (!info || actionPending) return;

    actionPending = true;
    err = '';

    try {
      status = await invoke<Status>('start_samp_server', {
        root: info.root
      });

      await refresh();
    } catch (e) {
      err = String(e);
    } finally {
      actionPending = false;
    }
  }
  async function stop() {
    if (actionPending) return;

    actionPending = true;
    err = '';

    try {
      status = await invoke<Status>('stop_samp_server');

      await refresh();
    } catch (e) {
      err = String(e);
    } finally {
      actionPending = false;
    }
  }
  async function restart() {
    const info = $projectInfo;

    if (!info || actionPending) return;

    actionPending = true;
    err = '';

    try {
      const stopped = await invoke<Status>('stop_samp_server');

      status = stopped;

      if (stopped.running || stopped.pid !== null) {
        throw new Error('Backend не подтвердил остановку SA-MP сервера');
      }

      // Запускаем новый процесс только после подтверждённой остановки.
      status = await invoke<Status>('start_samp_server', {
        root: info.root
      });

      await refresh();
    } catch (e) {
      err = String(e);
      await refresh();
    } finally {
      actionPending = false;
    }
  }

  async function clearLog() {
    if (!$projectInfo || actionPending) return;

    err = '';

    try {
      await invoke('write_project_file', {
        root: $projectInfo.root,
        relativePath: 'logs/server.log',
        content: ''
      });

      log = '';
    } catch (e) {
      err = String(e);
    }
  }

  onMount(() => {
    void refresh();

    timer = setInterval(() => {
      void refresh();
    }, 1200);
  });
  onDestroy(() => timer && clearInterval(timer));

  // Точки линии графика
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
  // Замкнутый полигон для градиентной заливки под линией
  function sparkArea(vals: number[]) {
    return `${spark(vals)} 100,100 0,100`;
  }
</script>

<PanelShell icon={ServerIcon} title="Сервер" subtitle="Управление samp-server и живая консоль">
  {#if !status.running}
    <button
      class="btn primary"
      onclick={start}
      disabled={!$projectInfo || actionPending}
    >
      <Play size={15} /> Запустить
    </button>
  {:else}
    <button
      class="btn danger"
      onclick={stop}
      disabled={actionPending}
    >
      <Square size={14} /> Остановить
    </button>

    <button
      class="btn"
      onclick={restart}
      disabled={actionPending}
    >
      <RotateCcw size={15} /> Рестарт
    </button>
  {/if}

  <button
    class="btn"
    onclick={clearLog}
    disabled={!$projectInfo || actionPending}
  >
  <Trash2 size={14} /> Очистить
</button>

  {#if !$projectInfo}
    <div class="warn"><TriangleAlert size={15} /> Открой проект. В корне должен быть samp-server.exe (копируется из resources при создании).</div>
  {/if}
  {#if err}<div class="warn"><TriangleAlert size={15} /> {err}</div>{/if}

  <!-- Метрики -->
  <div class="metrics">
    <div class="metric">
      <div class="m-head"><Users size={14} /> Игроки</div>
      <div class="m-val">{players}</div>
    </div>
    <div class="metric">
      <div class="m-head">
        <Cpu size={14} /> CPU (процесс)
        <b>{cpuHist[cpuHist.length - 1].toFixed(1)}%</b>
      </div>
      <svg viewBox="0 0 100 100" class="spark" preserveAspectRatio="none">
        <defs>
          <linearGradient id="cpuFill" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#ff7a2f" stop-opacity="0.35" />
            <stop offset="100%" stop-color="#ff7a2f" stop-opacity="0" />
          </linearGradient>
        </defs>
        <polygon points={sparkArea(cpuHist)} fill="url(#cpuFill)" />
        <polyline fill="none" stroke="#ff7a2f" stroke-width="2" vector-effect="non-scaling-stroke" points={spark(cpuHist)} />
      </svg>
    </div>
    <div class="metric">
      <div class="m-head">
        <MemoryStick size={14} /> RAM (процесс)
        <b>{memHist[memHist.length - 1].toFixed(1)} MB</b>
      </div>
      <svg viewBox="0 0 100 100" class="spark" preserveAspectRatio="none">
        <defs>
          <linearGradient id="memFill" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#5b9cff" stop-opacity="0.35" />
            <stop offset="100%" stop-color="#5b9cff" stop-opacity="0" />
          </linearGradient>
        </defs>
        <polygon points={sparkArea(memHist)} fill="url(#memFill)" />
        <polyline fill="none" stroke="#5b9cff" stroke-width="2" vector-effect="non-scaling-stroke" points={spark(memHist)} />
      </svg>
    </div>
  </div>

  <!-- Консоль -->
  <div class="console">
    <div class="console-head">
      <span class="live" class:on={status.running}></span>
      logs/server.log · live
    </div>
    <pre class="output">{log || 'Консоль пуста…'}</pre>
  </div>
</PanelShell>

<style>
  .btn {
    display: flex; align-items: center; gap: 6px;
    padding: 8px 13px; border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--bg-elevated);
    font-size: 12.5px; font-weight: 500;
  }
  .btn:hover { border-color: var(--border); background: var(--bg-hover); transform: translateY(-1px); }
  .btn.primary {
    background: var(--gradient-accent); border-color: transparent; color: #14100c; font-weight: 600;
    box-shadow: 0 4px 14px var(--accent-glow);
  }
  .btn.primary:hover { filter: brightness(1.08); }
  .btn.danger { color: #ffb4b0; border-color: rgba(229, 72, 77, 0.4); background: rgba(229, 72, 77, 0.08); }
  .btn.danger:hover { background: rgba(229, 72, 77, 0.16); }
  .btn:disabled { opacity: 0.45; pointer-events: none; }

  .state-chip {
    display: inline-flex; align-items: center; gap: 7px;
    padding: 5px 12px; border-radius: 999px;
    font-size: 11.5px; font-weight: 600;
    background: var(--bg-elevated); color: var(--text-muted);
    border: 1px solid var(--border-soft);
  }
  .state-chip .pulse { width: 7px; height: 7px; border-radius: 50%; background: var(--text-muted); }
  .state-chip.ok { color: #8dffb0; background: rgba(61, 214, 140, 0.08); border-color: rgba(61, 214, 140, 0.25); }
  .state-chip.ok .pulse {
    background: var(--success); box-shadow: 0 0 8px rgba(61, 214, 140, 0.7);
    animation: pulse 2s ease infinite;
  }
  @keyframes pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.4; } }

  .warn {
    display: flex; align-items: center; gap: 9px;
    padding: 10px 14px; border-radius: var(--radius);
    background: rgba(229, 72, 77, 0.08); border: 1px solid rgba(229, 72, 77, 0.25);
    color: #ffb4b0; font-size: 12.5px;
  }
  .warn :global(svg) { flex-shrink: 0; }

  .metrics { display: grid; grid-template-columns: 130px 1fr 1fr; gap: 12px; flex-shrink: 0; }
  .metric {
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg); padding: 12px 14px;
    transition: border-color 0.15s ease;
  }
  .metric:hover { border-color: var(--border); }
  .m-head { display: flex; align-items: center; gap: 6px; font-size: 11px; color: var(--text-muted); margin-bottom: 6px; }
  .m-head b { margin-left: auto; color: var(--text-dim); font-size: 11px; }
  .m-val { font-size: 26px; font-weight: 700; letter-spacing: -0.5px; }
  .spark { width: 100%; height: 42px; display: block; }

  .console {
    flex: 1; min-height: 140px; display: flex; flex-direction: column;
    background: #0a0c10; border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg); overflow: hidden;
  }
  .console-head {
    display: flex; align-items: center; gap: 8px;
    padding: 9px 14px; font-size: 11px; font-weight: 600;
    color: var(--text-muted); border-bottom: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }
  .live { width: 7px; height: 7px; border-radius: 50%; background: var(--text-muted); }
  .live.on { background: var(--success); box-shadow: 0 0 8px rgba(61, 214, 140, 0.7); animation: pulse 2s ease infinite; }
  .output {
    flex: 1; margin: 0; padding: 12px 14px; overflow: auto;
    font-family: Consolas, 'Courier New', monospace; font-size: 12.5px;
    color: #b0b6c0; white-space: pre-wrap; user-select: text;
  }
</style>