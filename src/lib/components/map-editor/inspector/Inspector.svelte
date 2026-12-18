<script lang="ts">
  import type { SceneObject } from '$lib/features/map-editor/state/scene';

  type TransformField = 'position' | 'rotationDeg';
  type Axis = 0 | 1 | 2;

  let {
    selectedObject,
    selectedCount = 0,
    canEditSelection = false,
    onUpdateAxis,
    onUpdateScale,
    onResetTransform,
    onResetAllTransforms
  }: {
    selectedObject: SceneObject | null;
    selectedCount?: number;
    canEditSelection?: boolean;
    onUpdateAxis: (field: TransformField, axis: Axis, value: number) => void;
    onUpdateScale: (value: number) => void;
    onResetTransform: (field: TransformField | 'scale') => void;
    onResetAllTransforms: () => void;
  } = $props();

  const isMultiSelection = $derived(selectedCount > 1);
  const targetLabel = $derived(
    isMultiSelection ? `${selectedCount} объекта` : 'Объект'
  );
</script>

<section class="inspector" aria-label="Свойства выбранного объекта">
  <header class="inspector-header">
    <div>
      <span class="eyebrow">{isMultiSelection ? `Групповое выделение · ${selectedCount}` : 'Свойства объекта'}</span>
      <span class="inspector-title">Трансформация</span>
    </div>
    {#if selectedObject}
      <span class="selected-indicator" title="Объект выбран"></span>
    {/if}
  </header>

  {#if selectedObject}
    <div class="selected-object">
      <span class="object-mark">◇</span>
      <div class="object-meta">
        <strong>{isMultiSelection ? targetLabel : selectedObject.name}</strong>
        <small>{isMultiSelection ? 'Активный объект группы задаёт отображаемые значения' : `Модель #${selectedObject.modelId}`}</small>
      </div>
    </div>

    <div class="object-actions">
      <button
        type="button"
        class="reset-all-button"
        disabled={!canEditSelection}
        onclick={onResetAllTransforms}
      >
        Сбросить всю трансформацию
      </button>
    </div>

    <div class="metadata-group" aria-label="Метаданные объекта">
      <div class="metadata-row">
        <span>ID объекта</span>
        <code title={selectedObject.id}>{selectedObject.id}</code>
      </div>
      <div class="metadata-row">
        <span>Каталог GTA</span>
        <code title={selectedObject.gtaRoot}>{selectedObject.gtaRoot}</code>
      </div>
    </div>

    {#if isMultiSelection}
      <p class="locked-notice" role="status">
        Изменения применяются ко всем {selectedCount} выбранным объектам. Заблокированные объекты пропускаются.
      </p>
    {:else if selectedObject.locked}
      <p class="locked-notice" role="status">Объект заблокирован. Трансформацию нельзя изменять.</p>
    {/if}
    {#if !canEditSelection}
      <p class="locked-notice" role="status">Все выбранные объекты заблокированы.</p>
    {/if}

    <div class="property-group">
      <div class="group-heading">
        <span>Положение</span>
        <div class="group-actions">
          <small>WORLD</small>
          <button type="button" disabled={!canEditSelection} onclick={() => onResetTransform('position')} aria-label="Сбросить положение">Сбросить</button>
        </div>
      </div>
      <div class="axis-grid">
        {#each ['X', 'Y', 'Z'] as axis, index}
          <label class="axis-field">
            <span class:axis-x={index === 0} class:axis-y={index === 1} class:axis-z={index === 2}>{axis}</span>
            <input
              type="number"
              disabled={!canEditSelection}
              step="0.1"
              value={selectedObject.position[index as Axis]}
              onchange={(event) => onUpdateAxis('position', index as Axis, Number(event.currentTarget.value))}
            />
          </label>
        {/each}
      </div>
    </div>

    <div class="property-group">
      <div class="group-heading">
        <span>Вращение</span>
        <div class="group-actions">
          <small>DEGREES</small>
          <button type="button" disabled={!canEditSelection} onclick={() => onResetTransform('rotationDeg')} aria-label="Сбросить вращение">Сбросить</button>
        </div>
      </div>
      <div class="axis-grid">
        {#each ['X', 'Y', 'Z'] as axis, index}
          <label class="axis-field">
            <span class:axis-x={index === 0} class:axis-y={index === 1} class:axis-z={index === 2}>{axis}</span>
            <input
              type="number"
              disabled={!canEditSelection}
              step="1"
              value={selectedObject.rotationDeg[index as Axis]}
              onchange={(event) => onUpdateAxis('rotationDeg', index as Axis, Number(event.currentTarget.value))}
            />
          </label>
        {/each}
      </div>
    </div>

    <div class="property-group scale-group">
      <div class="group-heading">
        <span>Масштаб</span>
        <div class="group-actions">
          <small>UNIFORM</small>
          <button type="button" disabled={!canEditSelection} onclick={() => onResetTransform('scale')} aria-label="Сбросить масштаб">Сбросить</button>
        </div>
      </div>
      <label class="scale-field">
        <input
          type="number"
          disabled={!canEditSelection}
          min="0.001"
          max="1000"
          step="0.1"
          value={selectedObject.scale}
          onchange={(event) => onUpdateScale(Number(event.currentTarget.value))}
        />
        <span>×</span>
      </label>
    </div>
  {:else}
    <div class="empty-inspector">
      <span class="empty-mark">◎</span>
      <strong>Нет выбранного объекта</strong>
      <span>Выберите элемент в иерархии, чтобы изменить его параметры.</span>
    </div>
  {/if}
</section>

<style>
  .inspector {
    flex-shrink: 0;
    max-height: 46%;
    overflow: auto;
    border-top: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }

  .inspector-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 13px 9px;
  }
  .inspector-header > div { display: flex; flex-direction: column; gap: 3px; }
  .eyebrow { color: var(--text-muted); font-size: 9px; font-weight: 700; letter-spacing: 0.8px; text-transform: uppercase; }
  .inspector-title { color: var(--text); font-size: 12px; font-weight: 700; }
  .selected-indicator { width: 7px; height: 7px; border-radius: 50%; background: var(--success); box-shadow: 0 0 8px color-mix(in srgb, var(--success) 55%, transparent); }

  .selected-object {
    display: flex;
    align-items: center;
    gap: 9px;
    margin: 0 10px 10px;
    padding: 8px;
    border: 1px solid var(--border-soft);
    border-radius: 7px;
    background: var(--bg-elevated);
  }
  .object-mark { color: var(--accent); font-size: 19px; }
  .object-meta { display: flex; min-width: 0; flex-direction: column; gap: 2px; }
  .object-meta strong { overflow: hidden; color: var(--text); font-size: 10.5px; text-overflow: ellipsis; white-space: nowrap; }
  .object-meta small { color: var(--text-muted); font-size: 9px; }

  .object-actions {
    display: flex;
    justify-content: flex-end;
    padding: 0 10px 8px;
  }
  .reset-all-button {
    padding: 4px 7px;
    border: 1px solid var(--border-soft);
    border-radius: 5px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font: inherit;
    font-size: 9px;
    cursor: pointer;
  }
  .reset-all-button:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--text);
  }
  .reset-all-button:disabled {
    cursor: not-allowed;
    opacity: 0.45;
  }
  .reset-all-button:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: 2px;
  }

  .metadata-group {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 7px 10px 9px;
    border-top: 1px solid var(--border-soft);
    border-bottom: 1px solid var(--border-soft);
    background: color-mix(in srgb, var(--bg-elevated) 45%, transparent);
  }
  .metadata-row {
    display: grid;
    grid-template-columns: 72px minmax(0, 1fr);
    align-items: start;
    gap: 7px;
    min-width: 0;
    font-size: 9px;
  }
  .metadata-row > span {
    color: var(--text-muted);
  }
  .metadata-row code {
    overflow: hidden;
    color: var(--text-dim);
    font-family: var(--font-mono, monospace);
    font-size: 9px;
    text-overflow: ellipsis;
    white-space: nowrap;
    user-select: text;
  }
  .locked-notice {
    margin: 8px 10px 0;
    padding: 6px 7px;
    border: 1px solid var(--border-soft);
    border-radius: 5px;
    color: var(--text-muted);
    font-size: 9px;
    line-height: 1.4;
  }

  .property-group { padding: 8px 10px 9px; border-top: 1px solid var(--border-soft); }
  .group-heading { display: flex; align-items: center; justify-content: space-between; margin-bottom: 7px; color: var(--text-dim); font-size: 10px; font-weight: 650; }
  .group-actions { display: flex; align-items: center; gap: 8px; }
  .group-heading small { color: var(--text-muted); font-size: 8px; font-weight: 600; letter-spacing: 0.6px; }
  .group-actions button {
    padding: 2px 5px;
    border: 1px solid var(--border-soft);
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
    font: inherit;
    font-size: 9px;
    cursor: pointer;
  }
  .group-actions button:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--text);
  }
  .group-actions button:disabled {
    cursor: not-allowed;
    opacity: 0.45;
  }
  .group-actions button:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: 2px;
  }

  .axis-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 6px; }
  .axis-field { display: flex; align-items: center; gap: 5px; min-width: 0; }
  .axis-field > span {
    display: grid;
    width: 16px;
    height: 22px;
    flex-shrink: 0;
    place-items: center;
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--text-muted);
    font-size: 9px;
    font-weight: 700;
  }
  .axis-field .axis-x { color: #f08a8a; }
  .axis-field .axis-y { color: #83c99a; }
  .axis-field .axis-z { color: #83aef0; }
  .axis-field input, .scale-field input {
    width: 100%;
    min-width: 0;
    height: 25px;
    margin: 0;
    padding: 3px 5px;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--bg-input);
    color: var(--text);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
  }
  .axis-field input:focus, .scale-field input:focus { outline: 1px solid var(--accent); border-color: var(--accent); }

  .scale-group { padding-bottom: 12px; }
  .scale-field { display: flex; align-items: center; gap: 7px; color: var(--text-muted); font-size: 10px; }
  .scale-field input { max-width: 110px; }
  .scale-field > span { color: var(--text-muted); }

  .empty-inspector {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 20px 14px 22px;
    color: var(--text-muted);
    text-align: center;
  }
  .empty-mark { color: var(--text-muted); font-size: 22px; opacity: 0.6; }
  .empty-inspector strong { color: var(--text-dim); font-size: 10.5px; }
  .empty-inspector > span:last-child { max-width: 190px; font-size: 9px; line-height: 1.5; }
</style>
