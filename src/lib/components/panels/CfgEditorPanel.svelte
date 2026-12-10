<script lang="ts">
  import { onMount } from 'svelte';
  import Save from '@lucide/svelte/icons/save';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import CircleHelp from '@lucide/svelte/icons/circle-help';
  import FileCog from '@lucide/svelte/icons/file-cog';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import PanelShell from '$lib/components/PanelShell.svelte';
  import { projectInfo, joinProjectPath } from '$lib/stores/project';
  import { invoke } from '@tauri-apps/api/core';

  type Field = { key: string; label: string; value: string; type: 'text' | 'number' | 'toggle'; tip: string };

  const TIPS: Record<string, string> = {
    echo: 'Текст в консоль при чтении cfg. На игроков не влияет.',
    lanmode: '1 = LAN-режим. В интернете обычно 0.',
    rcon_password: 'Пароль RCON. Обязательно смени!',
    maxplayers: 'Максимум игроков. Больше слотов = выше нагрузка.',
    port: 'UDP-порт сервера.',
    hostname: 'Имя в браузере серверов.',
    gamemode0: 'Главный gamemode (имя amx + число).',
    filterscripts: 'Filterscripts через пробел.',
    announce: '1 = анонс в мастер-лист.',
    query: 'Отвечать на query-запросы.',
    weburl: 'Сайт сервера.',
    maxnpc: 'Лимит NPC.',
    onfoot_rate: 'Интервал синка пешком (мс).',
    incar_rate: 'Интервал синка в авто (мс).',
    weapon_rate: 'Интервал синка оружия (мс).',
    stream_distance: 'Дистанция стрима объектов.',
    stream_rate: 'Частота пересчёта стрима (мс).',
    language: 'Язык в информации о сервере.'
  };

  let fields = $state<Field[]>([]);
  let view = $state<'form' | 'raw'>('form');
  let rawText = $state('');
  let msg = $state('');
  let dirty = $state(false);

  const cfgPath = $derived(
    $projectInfo ? joinProjectPath($projectInfo.root, 'server.cfg') : null
  );

  // Парсинг cfg в набор полей формы
  function parseCfg(text: string): Field[] {
    const map = new Map<string, string>();
    for (const line of text.split(/\r?\n/)) {
      const t = line.trim();
      if (!t || t.startsWith('#')) continue;
      const sp = t.indexOf(' ');
      if (sp === -1) map.set(t, '');
      else map.set(t.slice(0, sp), t.slice(sp + 1).trim());
    }
    const keys = [
      'echo','lanmode','rcon_password','maxplayers','port','hostname','gamemode0','filterscripts',
      'announce','query','weburl','maxnpc','onfoot_rate','incar_rate','weapon_rate','stream_distance','stream_rate','language'
    ];
    const out: Field[] = [];
    for (const key of keys) {
      const val = map.get(key) ?? '';
      const type: Field['type'] =
        ['lanmode','announce','query'].includes(key) ? 'toggle'
        : ['maxplayers','port','maxnpc','onfoot_rate','incar_rate','weapon_rate','stream_rate'].includes(key) ? 'number'
        : 'text';
      out.push({ key, label: key, value: val, type, tip: TIPS[key] ?? key });
      map.delete(key);
    }
    for (const [key, value] of map) {
      out.push({ key, label: key, value, type: 'text', tip: 'Пользовательский параметр' });
    }
    return out;
  }

  function toCfgText(list: Field[]): string {
    return list.map((f) => `${f.key} ${f.value}`).join('\n') + '\n';
  }

  async function load() {
    try {
      const info = $projectInfo;
      if (!info) return;

      const text = await invoke<string>('read_project_file', {
        root: info.root,
        relativePath: 'server.cfg'
      });

      rawText = text;
      fields = parseCfg(text);
      dirty = false;
      msg = 'Загружено';
      setTimeout(() => (msg = ''), 1500);
    } catch (e) {
      msg = 'Ошибка: ' + e;
    }
  }

  async function save() {
    const info = $projectInfo;
    if (!info) return;

    const text = view === 'raw' ? rawText : toCfgText(fields);

    try {
      await invoke('write_project_file', {
        root: info.root,
        relativePath: 'server.cfg',
        content: text
      });
      
      if (view === 'raw') fields = parseCfg(text);
      else rawText = text;
      dirty = false;
      msg = 'server.cfg сохранён';
      setTimeout(() => (msg = ''), 2000);
    } catch (e) {
      msg = 'Ошибка: ' + e;
    }
  }

  function toggle(f: Field) {
    f.value = f.value === '1' ? '0' : '1';
    dirty = true;
  }

  onMount(load);
  $effect(() => {
    void $projectInfo;
    load();
  });
</script>

<PanelShell icon={FileCog} title="server.cfg" subtitle="Конфигурация сервера SA-MP">
  {#snippet actions()}
    <div class="view-toggle">
      <button class:active={view === 'form'} onclick={() => { view = 'form'; fields = parseCfg(rawText); }}>Форма</button>
      <button class:active={view === 'raw'} onclick={() => { view = 'raw'; rawText = toCfgText(fields); }}>Текст</button>
    </div>
    <button class="btn" onclick={load}><RotateCcw size={14} /> Обновить</button>
    <button class="btn primary" onclick={save} disabled={!cfgPath}><Save size={14} /> Сохранить</button>
  {/snippet}

  <!-- Путь к файлу -->
  <div class="path-line">
    <FolderOpen size={13} />
    <span>{cfgPath ?? 'Проект не открыт'}</span>
    {#if dirty}<span class="dirty-chip">есть изменения</span>{/if}
  </div>

  {#if msg}<div class="msg" class:bad={msg.startsWith('Ошибка')}>{msg}</div>{/if}

  {#if !$projectInfo}
    <div class="empty-state">
      <FolderOpen size={32} />
      <p>Открой проект, чтобы редактировать server.cfg на диске</p>
    </div>
  {:else if view === 'form'}
    <div class="fields">
      {#each fields as f}
        <div class="field">
          <div class="meta">
            <label for={f.key}>{f.label}</label>
            <span class="help">
              <CircleHelp size={13} />
              <span class="tip">{f.tip}</span>
            </span>
          </div>
          {#if f.type === 'toggle'}
            <button
              type="button"
              class="toggle"
              class:on={f.value === '1'}
              onclick={() => toggle(f)}
              id={f.key}
              aria-label={f.label}
              aria-pressed={f.value === '1'}
            >
              <span class="knob"></span>
            </button>
          {:else if f.type === 'number'}
            <input id={f.key} type="number" bind:value={f.value} oninput={() => (dirty = true)} />
          {:else}
            <input id={f.key} type="text" bind:value={f.value} spellcheck="false" oninput={() => (dirty = true)} />
          {/if}
        </div>
      {/each}
    </div>
  {:else}
    <textarea bind:value={rawText} oninput={() => (dirty = true)} spellcheck="false"></textarea>
  {/if}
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
  .btn:disabled { opacity: 0.45; pointer-events: none; }

  /* Переключатель Форма/Текст */
  .view-toggle {
    display: flex; padding: 3px;
    background: var(--bg-input); border: 1px solid var(--border-soft);
    border-radius: var(--radius);
  }
  .view-toggle button { padding: 5px 12px; border-radius: 6px; font-size: 12px; font-weight: 500; color: var(--text-dim); }
  .view-toggle button.active { background: var(--gradient-accent); color: #14100c; font-weight: 600; }

  .path-line {
    display: flex; align-items: center; gap: 8px;
    padding: 8px 12px; font-size: 11.5px; color: var(--text-muted);
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius);
  }
  .path-line span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dirty-chip {
    margin-left: auto; flex-shrink: 0;
    padding: 2px 9px; border-radius: 999px;
    font-size: 10.5px; font-weight: 600;
    color: var(--warning); background: rgba(245, 165, 36, 0.1);
    border: 1px solid rgba(245, 165, 36, 0.28);
  }

  .msg { font-size: 12px; color: #8dffb0; padding: 0 2px; }
  .msg.bad { color: #ffb4b0; }

  .empty-state {
    flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center;
    gap: 12px; color: var(--text-muted);
  }
  .empty-state p { font-size: 13px; }

  /* Поля формы */
  .fields { display: flex; flex-direction: column; gap: 2px; }
  .field {
    display: flex; align-items: center; justify-content: space-between; gap: 12px;
    padding: 9px 12px; border-radius: var(--radius);
    border: 1px solid transparent;
    transition: background 0.12s ease, border-color 0.12s ease;
  }
  .field:hover { background: var(--bg-panel); border-color: var(--border-soft); }
  .meta { display: flex; align-items: center; gap: 7px; }
  label { font-size: 12.5px; font-weight: 500; font-family: Consolas, monospace; }

  /* Стеклянный тултип */
  .help { position: relative; color: var(--info); display: grid; place-items: center; cursor: help; }
  .tip {
    display: none; position: absolute; left: -8px; top: calc(100% + 6px); z-index: 20;
    width: 250px; padding: 9px 12px;
    background: var(--glass); backdrop-filter: blur(14px);
    border: 1px solid var(--glass-border); border-radius: var(--radius);
    box-shadow: var(--shadow-sm);
    font-size: 11.5px; color: var(--text-dim); line-height: 1.45;
    font-family: 'Segoe UI', system-ui, sans-serif; font-weight: 400;
  }
  .help:hover .tip { display: block; animation: tipIn 0.14s ease; }
  @keyframes tipIn { from { opacity: 0; transform: translateY(-3px); } to { opacity: 1; transform: none; } }

  input { width: 200px; padding: 7px 10px; text-align: right; font-size: 12.5px; }

  /* Toggle-switch: градиент во включённом состоянии */
  .toggle {
    width: 42px; height: 24px; border-radius: 12px; flex-shrink: 0;
    background: var(--bg-input); border: 1px solid var(--border);
    position: relative; transition: background 0.18s ease, border-color 0.18s ease, box-shadow 0.18s ease;
  }
  .toggle.on {
    background: var(--gradient-accent); border-color: transparent;
    box-shadow: 0 2px 10px var(--accent-glow);
  }
  .knob {
    position: absolute; top: 2px; left: 2px;
    width: 18px; height: 18px; border-radius: 50%;
    background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, 0.4);
    transition: transform 0.18s cubic-bezier(0.34, 1.56, 0.64, 1);
  }
  .toggle.on .knob { transform: translateX(18px); }

  textarea {
    flex: 1; min-height: 200px; padding: 14px;
    font-family: Consolas, 'Courier New', monospace; font-size: 13px;
    resize: none; background: #0a0c10;
    border: 1px solid var(--border-soft); border-radius: var(--radius-lg);
    color: var(--text); user-select: text;
  }
</style>