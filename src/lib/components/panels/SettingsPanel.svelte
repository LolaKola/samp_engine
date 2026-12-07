<script lang="ts">
  import { appSettings } from '$lib/stores/app';
  import { open } from '@tauri-apps/plugin-dialog';
  import FolderSearch from '@lucide/svelte/icons/folder-search';
  import Settings from '@lucide/svelte/icons/settings';
  import Gamepad2 from '@lucide/svelte/icons/gamepad-2';
  import Package from '@lucide/svelte/icons/package';
  import PanelShell from '$lib/components/PanelShell.svelte';

  // Выбор папки GTA SA через системный диалог
  async function pickGta() {
    const dir = await open({ directory: true, multiple: false, title: 'Папка GTA San Andreas' });
    if (!dir || typeof dir !== 'string') return;
    appSettings.update((s) => ({ ...s, gta_sa_path: dir }));
  }
</script>

<PanelShell icon={Settings} title="Настройки" subtitle="Пути к игре и параметры приложения">
  <div class="cards">
    <!-- GTA SA -->
    <section class="card">
      <div class="card-head">
        <div class="cicon gta"><Gamepad2 size={16} /></div>
        <div>
          <h3>GTA San Andreas</h3>
          <p>Путь к игре для Map Editor: .img / .txd / .dff / .col, превью объектов, NPC и машин.</p>
        </div>
      </div>
      <div class="row">
        <input
          value={$appSettings.gta_sa_path}
          placeholder="C:\Program Files\Rockstar Games\GTA San Andreas"
          spellcheck="false"
          oninput={(e) => appSettings.update((s) => ({ ...s, gta_sa_path: e.currentTarget.value }))}
        />
        <button class="btn" onclick={pickGta}><FolderSearch size={15} /> Обзор</button>
      </div>
      {#if $appSettings.gta_sa_path}
        <div class="path-ok"><span class="dot"></span>Путь указан — ассеты доступны</div>
      {/if}
    </section>
  </div>
</PanelShell>

<style>
  .cards { display: flex; flex-direction: column; gap: 14px; max-width: 760px; }
  .card {
    padding: 16px 18px;
    background: var(--bg-panel);
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    transition: border-color 0.15s ease;
  }
  .card:hover { border-color: var(--border); }
  .card-head { display: flex; gap: 12px; align-items: flex-start; margin-bottom: 14px; }
  .cicon {
    width: 32px; height: 32px; display: grid; place-items: center; flex-shrink: 0;
    border-radius: 8px; border: 1px solid var(--border-soft);
  }
  .cicon.gta { background: rgba(255, 122, 47, 0.1); color: var(--accent); }
  .cicon.build { background: rgba(91, 156, 255, 0.1); color: var(--info); }
  .card-head h3 { font-size: 13.5px; font-weight: 600; }
  .card-head p { font-size: 12px; color: var(--text-muted); margin-top: 2px; line-height: 1.5; }

  .row { display: flex; gap: 8px; }
  input { flex: 1; padding: 9px 12px; font-size: 12.5px; }
  .btn {
    display: flex; align-items: center; gap: 6px;
    padding: 9px 14px; border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--bg-elevated);
    font-size: 12.5px; font-weight: 500;
  }
  .btn:hover { border-color: var(--accent); color: var(--accent); }

  .path-ok {
    display: flex; align-items: center; gap: 7px;
    margin-top: 10px; font-size: 11.5px; color: #8dffb0;
  }
  .path-ok .dot { width: 6px; height: 6px; border-radius: 50%; background: var(--success); box-shadow: 0 0 8px rgba(61, 214, 140, 0.6); }

  .facts { list-style: none; display: flex; flex-direction: column; gap: 8px; }
  .facts li { display: flex; align-items: center; gap: 10px; font-size: 12px; color: var(--text-dim); }
  .facts span {
    min-width: 74px; font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }
  code {
    color: var(--accent); font-size: 11.5px;
    padding: 2px 7px; background: var(--bg-input);
    border: 1px solid var(--border-soft); border-radius: 5px;
  }
</style>