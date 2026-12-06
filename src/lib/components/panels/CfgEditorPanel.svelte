<script lang="ts">
  import { onMount } from 'svelte';
  import Save from '@lucide/svelte/icons/save';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import CircleHelp from '@lucide/svelte/icons/circle-help';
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
      out.push({
        key,
        label: key,
        value: val,
        type,
        tip: TIPS[key] ?? key
      });
      map.delete(key);
    }
    // unknown keys
    for (const [key, value] of map) {
      out.push({ key, label: key, value, type: 'text', tip: 'Пользовательский параметр' });
    }
    return out;
  }

  function toCfgText(list: Field[]): string {
    return list.map((f) => `${f.key} ${f.value}`).join('\n') + '\n';
  }

  async function load() {
    if (!cfgPath) return;
    try {
      const text = await invoke<string>('read_project_file', { path: cfgPath });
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
    if (!cfgPath) return;
    const text = view === 'raw' ? rawText : toCfgText(fields);
    try {
      await invoke('write_project_file', { path: cfgPath, content: text });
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
    // reload when project changes
    void $projectInfo;
    load();
  });
</script>

<div class="panel">
  <header class="head">
    <div>
      <h2>server.cfg</h2>
      <p>{cfgPath ?? 'Проект не открыт'}</p>
    </div>
    <div class="actions">
      <div class="view-toggle">
        <button class:active={view === 'form'} onclick={() => { view = 'form'; fields = parseCfg(rawText); }}>Форма</button>
        <button class:active={view === 'raw'} onclick={() => { view = 'raw'; rawText = toCfgText(fields); }}>Текст</button>
      </div>
      <button class="btn" onclick={load}><RotateCcw size={14} /> Обновить</button>
      <button class="btn primary" onclick={save} disabled={!cfgPath}><Save size={14} /> Сохранить</button>
    </div>
  </header>

  {#if msg}<div class="msg" class:dirty>{msg}{dirty ? ' · есть изменения' : ''}</div>{/if}

  {#if !$projectInfo}
    <div class="empty">Открой проект, чтобы редактировать server.cfg на диске</div>
  {:else if view === 'form'}
    <div class="fields">
      {#each fields as f}
        <div class="field">
          <div class="meta">
            <label for={f.key}>{f.label}</label>
            <span class="help" title={f.tip}><CircleHelp size={13} /><span class="tip">{f.tip}</span></span>
          </div>
          {#if f.type === 'toggle'}
            <button type="button" class="toggle" class:on={f.value === '1'} onclick={() => toggle(f)} id={f.key}>
              <span class="knob"></span>
            </button>
          {:else if f.type === 'number'}
            <input id={f.key} type="number" bind:value={f.value} oninput={() => (dirty = true)} />
          {:else}
            <input id={f.key} type="text" bind:value={f.value} oninput={() => (dirty = true)} />
          {/if}
        </div>
      {/each}
    </div>
  {:else}
    <textarea bind:value={rawText} oninput={() => (dirty = true)} spellcheck="false"></textarea>
  {/if}
</div>

<style>
  .panel { flex: 1; display: flex; flex-direction: column; min-height: 0; overflow: hidden; }
  .head { display: flex; justify-content: space-between; gap: 12px; padding: 14px 18px; border-bottom: 1px solid var(--border); background: var(--bg-panel); }
  h2 { font-size: 16px; font-weight: 650; }
  .head p { font-size: 11.5px; color: var(--text-muted); word-break: break-all; }
  .actions { display: flex; align-items: center; gap: 8px; flex-shrink: 0; }
  .view-toggle { display: flex; padding: 3px; background: var(--bg-elevated); border: 1px solid var(--border); border-radius: 8px; }
  .view-toggle button { padding: 5px 10px; border-radius: 6px; font-size: 12px; color: var(--text-dim); }
  .view-toggle button.active { background: var(--accent); color: #0c0e12; }
  .btn { display: flex; align-items: center; gap: 6px; padding: 7px 12px; border-radius: 8px; border: 1px solid var(--border); background: var(--bg-elevated); font-size: 12.5px; }
  .btn.primary { background: var(--accent); border-color: var(--accent); color: #0c0e12; }
  .btn:disabled { opacity: 0.45; }
  .msg { padding: 8px 18px; font-size: 12.5px; color: #3dd68c; }
  .fields { flex: 1; overflow: auto; padding: 12px 18px; display: flex; flex-direction: column; gap: 4px; }
  .field { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 8px; border-radius: 8px; }
  .field:hover { background: var(--bg-elevated); }
  .meta { display: flex; align-items: center; gap: 6px; }
  label { font-size: 13px; font-weight: 500; }
  .help { position: relative; color: #5b9cff; display: grid; place-items: center; cursor: help; }
  .tip { display: none; position: absolute; left: 0; top: 100%; z-index: 5; width: 240px; padding: 8px 10px; background: #1a1e26; border: 1px solid #2e3542; border-radius: 8px; font-size: 12px; color: #c8ced8; }
  .help:hover .tip { display: block; }
  input { width: 180px; padding: 6px 8px; text-align: right; }
  .toggle { width: 40px; height: 22px; border-radius: 11px; background: var(--bg-hover); border: 1px solid var(--border); position: relative; }
  .toggle.on { background: var(--accent); border-color: var(--accent); }
  .knob { position: absolute; top: 2px; left: 2px; width: 16px; height: 16px; border-radius: 50%; background: #fff; transition: transform 0.15s; }
  .toggle.on .knob { transform: translateX(18px); }
  textarea { flex: 1; margin: 12px 18px 18px; padding: 14px; font-family: Consolas, monospace; font-size: 13px; resize: none; background: var(--bg-panel); border: 1px solid var(--border); border-radius: 8px; color: var(--text); }
  .empty { padding: 24px; color: var(--text-muted); }
</style>
