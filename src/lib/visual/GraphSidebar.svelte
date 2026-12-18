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
    focusMacro,
    updateMacroMeta,
    addMacroInput,
    addMacroOutput,
    updateMacroPin,
    removeMacroPin,
    addMacroCall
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

  // Активный Macro Asset выводится в инспекторе только при открытом Macro Graph.
  const activeMacro = $derived(
    $currentView.startsWith('macro:')
      ? ($project.macros ?? []).find((item) => item.id === $currentView.slice('macro:'.length))
      : undefined
  );

  const macroPinTypes: PinType[] = [
    'boolean', 'integer', 'float', 'string',
    'vector', 'vector2d', 'rotator', 'transform'
  ];

  function renameActiveMacro(name: string) {
    if (activeMacro) updateMacroMeta(activeMacro.id, { name });
  }

  function changeMacroPin(pinId: string, patch: { name?: string; type?: PinType }) {
    if (activeMacro) updateMacroPin(activeMacro.id, pinId, patch);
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
        <button class="icon-btn" title={`Создать вызов ${macro.name}`} aria-label={`Создать вызов ${macro.name}`} onclick={() => addMacroCall(macro.id, 160, 160)}><Plus size={13} /></button>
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

  {#if activeMacro}
    <section class="macro-inspector">
      <div class="head">
        <FunctionSquare size={14} strokeWidth={1.75} style="color: {CATEGORY_COLORS.Functions}" />
        <span>Интерфейс Macro</span>
      </div>

      <label class="macro-field">
        <span>Имя Macro</span>
        <input
          value={activeMacro.name}
          maxlength="64"
          aria-label="Имя Macro"
          onchange={(event) => renameActiveMacro(event.currentTarget.value)}
        />
      </label>

      <label class="macro-pure">
        <input
          type="checkbox"
          checked={activeMacro.pure}
          onchange={(event) => updateMacroMeta(activeMacro.id, { pure: event.currentTarget.checked })}
        />
        <span>Pure Macro</span>
      </label>

      <div class="macro-pin-heading">
        <span>Входные параметры</span>
        <button class="icon-btn" title="Добавить вход" onclick={() => addMacroInput(activeMacro.id)}>
          <Plus size={14} />
        </button>
      </div>
      {#each activeMacro.inputs as pin (pin.id)}
        <div class="macro-pin-row">
          <input
            value={pin.name}
            aria-label="Имя входного параметра"
            onchange={(event) => changeMacroPin(pin.id, { name: event.currentTarget.value })}
          />
          <select
            value={pin.type}
            aria-label="Тип входного параметра"
            onchange={(event) => changeMacroPin(pin.id, { type: event.currentTarget.value as PinType })}
          >
            {#each macroPinTypes as type}<option value={type}>{type}</option>{/each}
          </select>
          <button class="icon-btn danger" title="Удалить вход" onclick={() => removeMacroPin(activeMacro.id, pin.id)}>
            <Trash2 size={13} />
          </button>
        </div>
      {/each}
      {#if activeMacro.inputs.length === 0}<div class="empty">Нет входных параметров</div>{/if}

      <div class="macro-pin-heading">
        <span>Выходные параметры</span>
        <button class="icon-btn" title="Добавить выход" onclick={() => addMacroOutput(activeMacro.id)}>
          <Plus size={14} />
        </button>
      </div>
      {#each activeMacro.outputs as pin (pin.id)}
        <div class="macro-pin-row">
          <input
            value={pin.name}
            aria-label="Имя выходного параметра"
            onchange={(event) => changeMacroPin(pin.id, { name: event.currentTarget.value })}
          />
          <select
            value={pin.type}
            aria-label="Тип выходного параметра"
            onchange={(event) => changeMacroPin(pin.id, { type: event.currentTarget.value as PinType })}
          >
            {#each macroPinTypes as type}<option value={type}>{type}</option>{/each}
          </select>
          <button class="icon-btn danger" title="Удалить выход" onclick={() => removeMacroPin(activeMacro.id, pin.id)}>
            <Trash2 size={13} />
          </button>
        </div>
      {/each}
      {#if activeMacro.outputs.length === 0}<div class="empty">Нет выходных параметров</div>{/if}
      {#if activeMacro.pure && activeMacro.outputs.length === 0}
        <div class="macro-warning">Pure Macro требует минимум один выход.</div>
      {/if}
    </section>
  {/if}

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
  .macro-inspector { display: flex; flex-direction: column; gap: 8px; }
  .macro-field { display: flex; flex-direction: column; gap: 4px; padding: 0 6px; color: var(--text-muted); font-size: 10px; }
  .macro-field input, .macro-pin-row input, .macro-pin-row select {
    min-width: 0; width: 100%; padding: 6px 7px; color: var(--text);
    background: var(--bg-input); border: 1px solid var(--border-soft); border-radius: 5px;
    font: inherit; font-size: 11px;
  }
  .macro-pure { display: flex; align-items: center; gap: 7px; padding: 0 7px; color: var(--text-dim); font-size: 11px; }
  .macro-pin-heading { display: flex; align-items: center; justify-content: space-between; padding: 3px 6px 0; color: var(--text-muted); font-size: 10px; font-weight: 700; text-transform: uppercase; }
  .macro-pin-row { display: grid; grid-template-columns: minmax(0, 1fr) 92px 26px; align-items: center; gap: 4px; }
  .macro-warning { padding: 6px 8px; border-radius: 5px; color: var(--warning, #d9a441); background: var(--bg-hover); font-size: 10px; }
</style>
