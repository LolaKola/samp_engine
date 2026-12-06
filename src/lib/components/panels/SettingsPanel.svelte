<script lang="ts">
  import { appSettings } from '$lib/stores/app';
  import { open } from '@tauri-apps/plugin-dialog';
  import FolderSearch from '@lucide/svelte/icons/folder-search';

  async function pickGta() {
    const dir = await open({ directory: true, multiple: false, title: 'Папка GTA San Andreas' });
    if (!dir || typeof dir !== 'string') return;
    appSettings.update((s) => ({ ...s, gta_sa_path: dir }));
  }
</script>

<div class="panel">
  <h2>Настройки</h2>

  <section>
    <h3>GTA San Andreas</h3>
    <p class="hint">Путь к игре для Map Editor (.img / .txd / .dff / .col), превью объектов, NPC и машин.</p>
    <div class="row">
      <input
        value={$appSettings.gta_sa_path}
        placeholder="C:\Program Files\Rockstar Games\GTA San Andreas"
        oninput={(e) => appSettings.update((s) => ({ ...s, gta_sa_path: e.currentTarget.value }))}
      />
      <button class="btn" onclick={pickGta}><FolderSearch size={15} /> Обзор</button>
    </div>
  </section>

  <section>
    <h3>Сборка приложения</h3>
    <p class="hint">
      Иконка: положи <code>src-tauri/icons/icon.ico</code> (и png наборы).
      Сборка: <code>npm run tauri build</code> — MSI/NSIS в <code>src-tauri/target/release/bundle/</code>.
    </p>
  </section>
</div>

<style>
  .panel { padding: 20px; max-width: 720px; }
  h2 { font-size: 16px; font-weight: 650; margin-bottom: 16px; }
  section { margin-bottom: 22px; padding: 16px; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 12px; }
  h3 { font-size: 13px; margin-bottom: 6px; }
  .hint { font-size: 12.5px; color: var(--text-muted); margin-bottom: 10px; line-height: 1.45; }
  .row { display: flex; gap: 8px; }
  input { flex: 1; padding: 8px 10px; }
  .btn { display: flex; align-items: center; gap: 6px; padding: 8px 12px; border-radius: 8px; border: 1px solid var(--border); background: var(--bg-elevated); }
  code { color: var(--accent); font-size: 12px; }
</style>
