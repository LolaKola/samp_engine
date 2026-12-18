<script lang="ts">
  import {
    project,
    currentView,
    selectedVarId,
    selectedFnId,
    addGlobalVariable,
    addLocalVariable,
    addFunction,
    duplicateFunction,
    removeVariable,
    removeFunction,
    focusVariable,
    focusFunction,
    selectFunction,
    addMacro,
    removeMacro,
    focusMacro
  } from './store';
  import { PIN_COLORS, CATEGORY_COLORS, type PinType } from './types';
  import Plus from '@lucide/svelte/icons/plus';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Copy from '@lucide/svelte/icons/copy';
  import FunctionSquare from '@lucide/svelte/icons/function-square';
  import Variable from '@lucide/svelte/icons/variable';
  import GitBranch from '@lucide/svelte/icons/git-branch';

  function newGlobal() {
    addGlobalVariable(`Var_${$project.globals.length + 1}`, 'integer');
  }
  function newLocal() {
    if ($currentView === 'event') return;
    const fn = $project.functions.find((f) => f.id === $currentView);
    if (!fn) return;
    addLocalVariable(fn.id, `Local_${fn.localVariables.length + 1}`, 'integer');
  }
  function newFn() {
    addFunction(`NewFunction_${$project.functions.length + 1}`);
  }
  function newMacro() {
    addMacro(`NewMacro_${($project.macros ?? []).length + 1}`);
  }
</script>

<aside class="side">
  <section>
    <div class="head">
      <GitBranch size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Events}" />
      <span>Графы</span>
    </div>
    <!-- Только Event Graph — функции открываются вкладками сверху -->
    <button
      class="row"
      class:active={$currentView === 'event'}
      onclick={() => currentView.set('event')}
    >
      <span class="swatch" style="background: {CATEGORY_COLORS.Events}"></span>
      Event Graph
    </button>
  </section>

  <section>
    <div class="head">
      <FunctionSquare size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Functions}" />
      <span>Функции</span>
      <button class="icon-btn" title="Добавить функцию" onclick={newFn}>
        <Plus size={14} />
      </button>
    </div>
    {#each $project.functions as f}
      <div
        class="row-line"
        class:active={$selectedFnId === f.id || $currentView === f.id}
        role="group"
        aria-label={`Функция ${f.name}`}
        draggable="true"
        ondragstart={(e) => {
          e.dataTransfer?.setData('application/x-samp-fn', f.id);
          e.dataTransfer!.effectAllowed = 'copy';
        }}
      >
        <button
          class="row flex"
          onclick={() => selectFunction(f.id)}
          ondblclick={() => focusFunction(f.id)}
          title="Клик — детали · Двойной клик — открыть · Перетащи на граф"
        >
          <span class="swatch" style="background: {CATEGORY_COLORS.Functions}"></span>

          <span class="function-name">
            {f.name}
          </span>

          {#if f.pure}
            <span class="pure-chip">
              PURE
            </span>
          {/if}

        </button>
        <button
          class="icon-btn"
          title="Дублировать Function Graph"
          aria-label={`Дублировать функцию ${f.name}`}
          onclick={() => duplicateFunction(f.id)}
        >
          <Copy size={13} />
        </button>
        <button class="icon-btn danger" title="Удалить" onclick={() => removeFunction(f.id)}>
          <Trash2 size={13} />
        </button>
      </div>
    {/each}
    {#if $project.functions.length === 0}
      <div class="empty">Нет функций</div>
    {/if}
  </section>

  <section>
    <div class="head">
      <FunctionSquare size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Functions}" />
      <span>Macro Assets</span>
      <button class="icon-btn" title="Создать Macro Asset" onclick={newMacro}><Plus size={14} /></button>
    </div>
    {#each ($project.macros ?? []) as macro}
      <div class="row-line" class:active={$currentView === `macro:${macro.id}`}>
        <button class="row flex" onclick={() => focusMacro(macro.id)} title="Открыть Macro Graph">
          <span class="swatch" style="background: {CATEGORY_COLORS.Functions}"></span>
          <span class="function-name">{macro.name}</span>
          {#if macro.pure}<span class="pure-chip">PURE</span>{/if}
        </button>
        <button class="icon-btn danger" title="Удалить Macro Asset" aria-label={`Удалить Macro Asset ${macro.name}`} onclick={() => removeMacro(macro.id)}><Trash2 size={13} /></button>
      </div>
    {/each}
    {#if ($project.macros ?? []).length === 0}<div class="empty">Нет Macro Assets</div>{/if}
  </section>
  <section>
    <div class="head">
      <Variable size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Variables}" />
      <span>Переменные</span>
      <button class="icon-btn" title="Глобальная" onclick={newGlobal}>
        <Plus size={14} />
      </button>
    </div>
    {#each $project.globals as v}
      <div class="row-line" class:active={$selectedVarId === v.id}>
        <button class="row flex" onclick={() => focusVariable(v.id)}>
          <span class="swatch" style="background: {PIN_COLORS[v.type]}"></span>
          <span class="type" style="color: {PIN_COLORS[v.type]}">{v.type.slice(0, 3)}</span>
          {v.name}
        </button>
        <button class="icon-btn danger" onclick={() => removeVariable(v.id)}>
          <Trash2 size={13} />
        </button>
      </div>
    {/each}
    {#if $project.globals.length === 0}
      <div class="empty">Нет глобальных</div>
    {/if}
  </section>

  {#if $currentView !== 'event'}
    {@const fn = $project.functions.find((f) => f.id === $currentView)}
    {#if fn}
      <section>
        <div class="head">
          <Variable size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Variables}" />
          <span>Локальные</span>
          <button class="icon-btn" title="Локальная" onclick={newLocal}>
            <Plus size={14} />
          </button>
        </div>
        {#each fn.localVariables as v}
          <div class="row-line" class:active={$selectedVarId === v.id}>
            <button class="row flex" onclick={() => focusVariable(v.id)}>
              <span class="swatch" style="background: {PIN_COLORS[v.type]}"></span>
              <span class="type" style="color: {PIN_COLORS[v.type]}">{v.type.slice(0, 3)}</span>
              {v.name}
            </button>
            <button class="icon-btn danger" onclick={() => removeVariable(v.id)}>
              <Trash2 size={13} />
            </button>
          </div>
        {/each}
        {#if fn.localVariables.length === 0}
          <div class="empty">Нет локальных</div>
        {/if}
      </section>
    {/if}
  {/if}
</aside>

<style>
  .side {
      display: flex;
      flex-direction: column;

      flex: 1 1 auto;

      width: 100%;
      min-width: 0;
      min-height: 0;
      height: 100%;

      background: var(--bg-panel);

      overflow: auto;

      border-left: 0;
  }
  section {
    padding: 10px 8px;
    border-bottom: 1px solid var(--border-soft);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 6px 8px;
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    color: var(--text-muted);
  }
  .head .icon-btn { margin-left: auto; }
  .row {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 7px 8px;
    border-radius: 6px;
    font-size: 12.5px;
    color: var(--text-dim);
    text-align: left;
  }
  .row:hover { background: var(--bg-hover); color: var(--text); }
  .row.active { background: var(--accent-soft); color: var(--text); }
  .row-line {
    display: flex;
    align-items: center;
    gap: 2px;
    border-radius: 6px;
  }
  .row-line.active { background: var(--accent-soft); }
  .row.flex { flex: 1; min-width: 0; }

  .function-name {
    min-width: 0;

    overflow: hidden;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pure-chip {
    flex-shrink: 0;

    padding: 2px 5px;

    color: #8eddb7;

    background: rgba(57, 178, 121, 0.1);

    border: 1px solid rgba(57, 178, 121, 0.2);
    border-radius: 4px;

    font-size: 8px;
    font-weight: 800;
    letter-spacing: 0.35px;
  }

  .swatch {
    width: 8px;
    height: 8px;
    border-radius: 2px;
    flex-shrink: 0;
  }
  .type {
    font-size: 9px;
    font-weight: 700;
    text-transform: uppercase;
    opacity: 0.9;
  }
  .icon-btn {
    width: 26px;
    height: 26px;
    display: grid;
    place-items: center;
    border-radius: 5px;
    color: var(--text-muted);
  }
  .icon-btn:hover { background: var(--bg-hover); color: var(--text); }
  .icon-btn.danger:hover { color: var(--danger); }
  .empty { padding: 4px 8px; font-size: 11.5px; color: var(--text-muted); }
</style>
