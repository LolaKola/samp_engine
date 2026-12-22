<script lang="ts">
  import type { SceneObject } from '$lib/features/map-editor/state/scene';

  let {
    selectedObject,
    selectedCount = 0,
    canEditSelection = false,
    onResetAllTransforms
  }: {
    selectedObject: SceneObject | null;
    selectedCount?: number;
    canEditSelection?: boolean;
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
      <span class="inspector-title">Свойства объекта</span>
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
