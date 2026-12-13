<script lang="ts">
  import {
    project,
    selectedVarId,
    selectedFnId,
    selectedNodeIds,
    detailsFocus,
    updateVariable,
    updateFunctionMeta,
    currentView
  } from './store';
  import { PIN_LABELS, PIN_COLORS, type PinType, type Pin, makeDataPin } from './types';
  import Plus from '@lucide/svelte/icons/plus';
  import Trash2 from '@lucide/svelte/icons/trash-2';

  const DATA_TYPES: PinType[] = ['boolean', 'integer', 'float', 'string', 'vector', 'vector2d'];

  const selectedVar = $derived(
    (() => {
      const id = $selectedVarId;
      if (!id) return null;
      const g = $project.globals.find((v) => v.id === id);
      if (g) return g;
      for (const f of $project.functions) {
        const l = f.localVariables.find((v) => v.id === id);
        if (l) return l;
      }
      return null;
    })()
  );

  // Prefer explicit selectedFnId; also when viewing a function graph
  const selectedFn = $derived(
    (() => {
      if ($selectedFnId) {
        return $project.functions.find((f) => f.id === $selectedFnId) ?? null;
      }
      if ($detailsFocus === 'fn' && $currentView !== 'event') {
        return $project.functions.find((f) => f.id === $currentView) ?? null;
      }
      return null;
    })()
  );

  // Priority: detailsFocus drives what we show
  const mode = $derived(
    (() => {
      if ($detailsFocus === 'var' && selectedVar) return 'var' as const;
      if ($detailsFocus === 'fn' && selectedFn) return 'fn' as const;
      if ($detailsFocus === 'node' && $selectedNodeIds.size > 0) return 'node' as const;
      // fallbacks
      if (selectedVar && $selectedVarId) return 'var' as const;
      if (selectedFn) return 'fn' as const;
      if ($selectedNodeIds.size > 0) return 'node' as const;
      return null;
    })()
  );

  function addInput() {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      inputs: [
        ...selectedFn.inputs,
        makeDataPin('input', 'integer', `Arg${selectedFn.inputs.length}`)
      ]
    });
  }
  function addOutput() {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      outputs: [
        ...selectedFn.outputs,
        makeDataPin('output', 'integer', `Ret${selectedFn.outputs.length}`)
      ]
    });
  }
  function removePin(dir: 'inputs' | 'outputs', pinId: string) {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      [dir]: selectedFn[dir].filter((p) => p.id !== pinId)
    });
  }
  function patchPin(dir: 'inputs' | 'outputs', pinId: string, patch: Partial<Pin>) {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      [dir]: selectedFn[dir].map((p) => (p.id === pinId ? { ...p, ...patch } : p))
    });
  }
</script>

<div class="details">
  {#if mode === 'var' && selectedVar}
    <div class="block">
      <div class="label">
        <span class="swatch" style="background: {PIN_COLORS[selectedVar.type]}"></span>
        Переменная
      </div>
      <label class="field">
        <span>Имя</span>
        <input
          value={selectedVar.name}
          oninput={(e) =>
            updateVariable(selectedVar.id, { name: (e.target as HTMLInputElement).value })}
        />
      </label>
      <label class="field">
        <span>Тип</span>
        <select
          value={selectedVar.type}
          onchange={(e) =>
            updateVariable(selectedVar.id, {
              type: (e.target as HTMLSelectElement).value as PinType
            })}
        >
          {#each DATA_TYPES as t}
            <option value={t}>{PIN_LABELS[t]}</option>
          {/each}
        </select>
      </label>
      <label class="field">
        <span>По умолчанию</span>
        <input
          value={selectedVar.defaultValue ?? ''}
          placeholder={selectedVar.type === 'vector' ? '0.0, 0.0, 0.0' : selectedVar.type === 'vector2d' ? '0.0, 0.0' : ''}
          oninput={(e) =>
            updateVariable(selectedVar.id, {
              defaultValue: (e.target as HTMLInputElement).value
            })}
        />
      </label>
      {#if selectedVar.type === 'vector'}
        <div class="hint">Vector = 3× float (X, Y, Z)</div>
      {:else if selectedVar.type === 'vector2d'}
        <div class="hint">Vector2D = 2× float (X, Y)</div>
      {/if}
      <div class="meta">Scope: {selectedVar.scope}</div>
    </div>
  {:else if mode === 'fn' && selectedFn}
    <div class="block">
      <div class="label">Функция</div>
      <label class="field">
        <span>Имя</span>
        <input
          value={selectedFn.name}
          oninput={(e) =>
            updateFunctionMeta(selectedFn.id, {
              name: (e.target as HTMLInputElement).value
            })}
        />
      </label>

      <div class="subhead">
        <span>Входы</span>
        <button class="mini" onclick={addInput}><Plus size={12} /> Add</button>
      </div>
      {#each selectedFn.inputs as pin (pin.id)}
        <div class="pin-row">
          <span class="swatch" style="background: {PIN_COLORS[pin.type]}"></span>
          <input
            class="sm"
            value={pin.name}
            oninput={(e) =>
              patchPin('inputs', pin.id, { name: (e.target as HTMLInputElement).value })}
          />
          <select
            value={pin.type}
            onchange={(e) =>
              patchPin('inputs', pin.id, {
                type: (e.target as HTMLSelectElement).value as PinType
              })}
          >
            {#each DATA_TYPES as t}
              <option value={t}>{t}</option>
            {/each}
          </select>
          <button class="icon" onclick={() => removePin('inputs', pin.id)}>
            <Trash2 size={12} />
          </button>
        </div>
      {/each}

      <div class="subhead">
        <span>Выходы</span>
        <button class="mini" onclick={addOutput}><Plus size={12} /> Add</button>
      </div>
      {#each selectedFn.outputs as pin (pin.id)}
        <div class="pin-row">
          <span class="swatch" style="background: {PIN_COLORS[pin.type]}"></span>
          <input
            class="sm"
            value={pin.name}
            oninput={(e) =>
              patchPin('outputs', pin.id, { name: (e.target as HTMLInputElement).value })}
          />
          <select
            value={pin.type}
            onchange={(e) =>
              patchPin('outputs', pin.id, {
                type: (e.target as HTMLSelectElement).value as PinType
              })}
          >
            {#each DATA_TYPES as t}
              <option value={t}>{t}</option>
            {/each}
          </select>
          <button class="icon" onclick={() => removePin('outputs', pin.id)}>
            <Trash2 size={12} />
          </button>
        </div>
      {/each}
    </div>
  {:else if mode === 'node'}
    <div class="block">
      <div class="label">Узлы</div>
      <div class="meta">Выбрано: {$selectedNodeIds.size}</div>
      <div class="meta">Shift+клик — добавить к выбору</div>
      <div class="meta">Delete — удалить · Alt+пин — отсоединить</div>
    </div>
  {:else}
    <div class="empty">Выбери переменную, функцию или узел</div>
  {/if}
</div>

<style>
  .details {
      display: flex;
      flex-direction: column;

      flex: 1 1 auto;

      width: 100%;
      min-width: 0;
      min-height: 0;
      height: 100%;

      background: var(--bg-panel);

      overflow: auto;

      padding: 12px 12px 16px;
  }
  .title {
    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.6px;
    color: var(--text-muted);
    margin-bottom: 12px;
  }
  .label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    margin-bottom: 10px;
    color: var(--text);
  }
  .swatch {
    width: 8px;
    height: 8px;
    border-radius: 2px;
    flex-shrink: 0;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 8px;
    font-size: 11.5px;
    color: var(--text-dim);
  }
  .field input,
  .field select { padding: 6px 8px; width: 100%; }
  .subhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 12px 0 6px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-dim);
  }
  .mini {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 8px;
    border-radius: 5px;
    font-size: 11px;
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    color: var(--text-dim);
  }
  .mini:hover { color: var(--text); }
  .pin-row {
    display: flex;
    gap: 5px;
    margin-bottom: 5px;
    align-items: center;
  }
  .pin-row input.sm { flex: 1; min-width: 0; padding: 5px 6px; font-size: 12px; }
  .pin-row select { width: 88px; padding: 5px; font-size: 11px; }
  .icon {
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    color: var(--text-muted);
    border-radius: 4px;
    flex-shrink: 0;
  }
  .icon:hover { color: var(--danger); background: var(--bg-hover); }
  .meta { font-size: 11.5px; color: var(--text-muted); margin-top: 4px; }
  .hint { font-size: 11px; color: var(--accent); margin-bottom: 6px; }
  .empty { font-size: 12px; color: var(--text-muted); padding: 8px 0; }
</style>
