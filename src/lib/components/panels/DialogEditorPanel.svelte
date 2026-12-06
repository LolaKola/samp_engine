<script lang="ts">
  import { projectInfo, joinProjectPath } from '$lib/stores/project';
  import { invoke } from '@tauri-apps/api/core';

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

  const pawnCode = $derived(
    `ShowPlayerDialog(playerid, ${dialogId}, ${style}, "${title.replace(/"/g, '\\"')}", "${body.replace(/\n/g, '\\n').replace(/"/g, '\\"')}", "${btn1}", "${btn2}");`
  );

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

<div class="panel">
  <h2>Конструктор диалогов</h2>
  <div class="grid">
    <div class="form">
      <label>ID <input type="number" bind:value={dialogId} /></label>
      <label>Стиль
        <select bind:value={style}>
          {#each styles as s, i}<option value={i}>{s}</option>{/each}
        </select>
      </label>
      <label>Заголовок <input bind:value={title} /></label>
      <label>Текст / список <textarea rows="6" bind:value={body}></textarea></label>
      <label>Кнопка 1 <input bind:value={btn1} /></label>
      <label>Кнопка 2 <input bind:value={btn2} /></label>
      <button class="btn primary" onclick={saveSnippet}>Экспорт в .pwn</button>
      {#if msg}<div class="msg">{msg}</div>{/if}
    </div>
    <div class="preview">
      <div class="dlg">
        <div class="dlg-title">{title}</div>
        <div class="dlg-body">{body}</div>
        <div class="dlg-btns">
          <span>{btn1}</span>
          {#if btn2}<span>{btn2}</span>{/if}
        </div>
      </div>
      <pre class="code">{pawnCode}</pre>
    </div>
  </div>
</div>

<style>
  .panel { padding: 16px; overflow: auto; flex: 1; }
  h2 { font-size: 16px; margin-bottom: 12px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
  .form { display: flex; flex-direction: column; gap: 8px; }
  label { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--text-muted); }
  input, select, textarea { padding: 8px; border-radius: 8px; border: 1px solid var(--border); background: var(--bg-panel); color: var(--text); }
  .btn.primary { padding: 10px; border-radius: 8px; background: var(--accent); color: #0c0e12; border: none; font-weight: 600; }
  .preview { display: flex; flex-direction: column; gap: 12px; }
  .dlg { background: #1a2230; border: 2px solid #3d7ea6; border-radius: 4px; max-width: 320px; }
  .dlg-title { background: #2a3a50; padding: 8px 12px; font-weight: 600; font-size: 13px; }
  .dlg-body { padding: 12px; white-space: pre-wrap; font-size: 13px; min-height: 80px; }
  .dlg-btns { display: flex; gap: 8px; justify-content: flex-end; padding: 8px 12px; border-top: 1px solid #2a3a50; }
  .dlg-btns span { background: #2a5080; padding: 4px 14px; border-radius: 3px; font-size: 12px; }
  .code { padding: 12px; background: #0a0c10; border-radius: 8px; font-size: 12px; overflow: auto; }
  .msg { font-size: 12px; color: #3dd68c; }
</style>
