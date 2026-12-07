<script lang="ts">
  import { projectInfo, joinProjectPath } from '$lib/stores/project';
  import { invoke } from '@tauri-apps/api/core';
  import MessagesSquare from '@lucide/svelte/icons/messages-square';
  import FileCode2 from '@lucide/svelte/icons/file-code-2';
  import Save from '@lucide/svelte/icons/save';
  import Eye from '@lucide/svelte/icons/eye';
  import PanelShell from '$lib/components/PanelShell.svelte';

  let style = $state(0);
  let title = $state('Заголовок');
  let body = $state('Строка 1\nСтрока 2');
  let btn1 = $state('OK');
  let btn2 = $state('Отмена');
  let dialogId = $state(1);
  let msg = $state('');

  const styles = [
    'MSGBOX (0)',
    'INPUT (1)',
    'LIST (2)',
    'PASSWORD (3)',
    'TABLIST (4)',
    'TABLIST_HEADERS (5)'
  ];

  // Генерация кода ShowPlayerDialog
  const pawnCode = $derived(
    `ShowPlayerDialog(playerid, ${dialogId}, ${style}, "${title.replace(/"/g, '\\"')}", "${body.replace(/\n/g, '\\n').replace(/"/g, '\\"')}", "${btn1}", "${btn2}");`
  );

  // Экспорт сниппета в scriptfiles/dialogs_export.pwn
  async function saveSnippet() {
    if (!$projectInfo) {
      msg = 'Нужен открытый проект';
      return;
    }
    const path = joinProjectPath($projectInfo.root, 'scriptfiles/dialogs_export.pwn');
    await invoke('write_project_file', { path, content: '// Dialog export\n' + pawnCode + '\n' });
    msg = 'Сохранено в scriptfiles/dialogs_export.pwn';
  }
</script>

<PanelShell icon={MessagesSquare} title="Конструктор диалогов" subtitle="Визуальный редактор ShowPlayerDialog">
  {#snippet actions()}
    <button class="btn primary" onclick={saveSnippet}><Save size={14} /> Экспорт в .pwn</button>
  {/snippet}

  {#if msg}<div class="msg">{msg}</div>{/if}

  <div class="grid">
    <!-- Форма параметров -->
    <div class="form card">
      <div class="card-head"><FileCode2 size={14} /> Параметры</div>
      <label class="row">
        <span>ID</span>
        <input type="number" bind:value={dialogId} />
      </label>
      <label class="row">
        <span>Стиль</span>
        <select bind:value={style}>
          {#each styles as s, i}<option value={i}>{s}</option>{/each}
        </select>
      </label>
      <label class="row">
        <span>Заголовок</span>
        <input bind:value={title} spellcheck="false" />
      </label>
      <label class="col">
        <span>Текст / список</span>
        <textarea rows="6" bind:value={body} spellcheck="false"></textarea>
      </label>
      <label class="row">
        <span>Кнопка 1</span>
        <input bind:value={btn1} spellcheck="false" />
      </label>
      <label class="row">
        <span>Кнопка 2</span>
        <input bind:value={btn2} spellcheck="false" />
      </label>
    </div>

    <!-- Превью + код -->
    <div class="preview-col">
      <div class="card preview-card">
        <div class="card-head"><Eye size={14} /> Превью</div>
        <div class="dlg">
          <div class="dlg-title">{title}</div>
          <div class="dlg-body">{body}</div>
          <div class="dlg-btns">
            <span>{btn1}</span>
            {#if btn2}<span>{btn2}</span>{/if}
          </div>
        </div>
      </div>
      <div class="card code-card">
        <div class="card-head"><FileCode2 size={14} /> Сгенерированный код</div>
        <pre class="code">{pawnCode}</pre>
      </div>
    </div>
  </div>
</PanelShell>

<style>
  .btn {
    display: flex; align-items: center; gap: 6px;
    padding: 8px 13px; border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--bg-elevated);
    font-size: 12.5px; font-weight: 500;
  }
  .btn:hover { background: var(--bg-hover); transform: translateY(-1px); }
  .btn.primary {
    background: var(--gradient-accent); border-color: transparent; color: #14100c; font-weight: 600;
    box-shadow: 0 4px 14px var(--accent-glow);
  }
  .btn.primary:hover { filter: brightness(1.08); }

  .msg {
    padding: 8px 12px; border-radius: var(--radius);
    background: rgba(61, 214, 140, 0.08); border: 1px solid rgba(61, 214, 140, 0.25);
    color: #8dffb0; font-size: 12px;
  }

  .grid { display: grid; grid-template-columns: 320px 1fr; gap: 14px; }

  .card {
    padding: 14px 16px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
  }
  .card-head {
    display: flex; align-items: center; gap: 7px;
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted); margin-bottom: 12px;
    padding-bottom: 10px; border-bottom: 1px solid var(--border-soft);
  }

  .form { display: flex; flex-direction: column; gap: 10px; }
  label.row {
    display: flex; align-items: center; gap: 10px;
    font-size: 12px; color: var(--text-muted);
  }
  label.row > span {
    min-width: 72px; font-size: 10.5px; font-weight: 700;
    text-transform: uppercase; letter-spacing: 0.5px;
  }
  label.row input, label.row select { flex: 1; padding: 7px 10px; font-size: 12.5px; }
  label.col { display: flex; flex-direction: column; gap: 5px; }
  label.col > span {
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }
  textarea { padding: 8px 10px; font-size: 12.5px; resize: vertical; font-family: Consolas, monospace; }

  .preview-col { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
  .preview-card { flex-shrink: 0; }
  .code-card { flex: 1; min-height: 0; display: flex; flex-direction: column; }

  /* SA-MP-стиль диалога */
  .dlg {
    background: #1a2230; border: 2px solid #3d7ea6;
    border-radius: 4px; max-width: 420px; overflow: hidden;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
  }
  .dlg-title {
    background: linear-gradient(180deg, #3a5675, #2a3a50);
    padding: 8px 12px; font-weight: 600; font-size: 13px;
    border-bottom: 1px solid #4a6a90;
  }
  .dlg-body { padding: 12px; white-space: pre-wrap; font-size: 13px; min-height: 80px; }
  .dlg-btns {
    display: flex; gap: 8px; justify-content: flex-end;
    padding: 8px 12px; border-top: 1px solid #2a3a50;
    background: rgba(0, 0, 0, 0.15);
  }
  .dlg-btns span {
    background: linear-gradient(180deg, #3a6290, #2a5080);
    padding: 5px 16px; border-radius: 3px; font-size: 12px;
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.1);
  }

  .code {
    flex: 1; margin: 0; padding: 12px;
    background: #0a0c10; border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    font-family: Consolas, 'Courier New', monospace; font-size: 12px;
    color: #b0b6c0; overflow: auto; white-space: pre-wrap; user-select: text;
  }

  @media (max-width: 900px) {
    .grid { grid-template-columns: 1fr; }
  }
</style>