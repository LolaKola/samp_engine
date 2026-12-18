<script lang="ts">
  import type { SceneObject } from '$lib/features/map-editor/state/scene';

  let {
    objects,
    selectedId,
    onSelect
  }: {
    objects: SceneObject[];
    selectedId: string | null;
    onSelect: (id: string | null) => void;
  } = $props();
</script>

<section class="hierarchy" aria-label="Иерархия сцены">
  <header class="section-header">
    <div>
      <span class="eyebrow">Текущий уровень</span>
      <span class="section-title">Объекты сцены</span>
    </div>
    <span class="count">{objects.length}</span>
  </header>

  <div class="object-list" role="list">
    {#each objects as object (object.id)}
      <button
        class="object-row"
        class:selected={selectedId === object.id}
        role="listitem"
        aria-current={selectedId === object.id ? 'true' : undefined}
        onclick={() => onSelect(object.id)}
        title={object.name}
      >
        <span class="object-icon" aria-hidden="true">◇</span>
        <span class="object-name">{object.name}</span>
        <span class="model-id">#{object.modelId}</span>
      </button>
    {/each}

    {#if objects.length === 0}
      <div class="empty-state">
        <span class="empty-icon">◇</span>
        <span>Сцена пока пуста</span>
        <small>Добавьте объект из библиотеки ассетов</small>
      </div>
    {/if}
  </div>
</section>

<style>
  .hierarchy {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 110px;
    border-top: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }

  .section-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 13px 9px;
  }
  .section-header > div { display: flex; flex-direction: column; gap: 3px; }
  .eyebrow { color: var(--text-muted); font-size: 9px; font-weight: 700; letter-spacing: 0.8px; text-transform: uppercase; }
  .section-title { color: var(--text); font-size: 12px; font-weight: 700; }
  .count {
    min-width: 22px;
    padding: 3px 6px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font-size: 10px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .object-list { flex: 1; min-height: 0; overflow: auto; padding: 2px 6px 8px; }
  .object-row {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 31px;
    padding: 5px 8px;
    border: 1px solid transparent;
    border-radius: 6px;
    color: var(--text-dim);
    text-align: left;
    font-size: 11px;
  }
  .object-row:hover { background: var(--bg-hover); color: var(--text); }
  .object-row.selected {
    border-color: color-mix(in srgb, var(--accent) 25%, transparent);
    background: var(--accent-soft);
    color: var(--text);
  }
  .object-row:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .object-icon { color: var(--accent); font-size: 14px; }
  .object-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .model-id { color: var(--text-muted); font-size: 9px; font-variant-numeric: tabular-nums; }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-height: 110px;
    padding: 16px;
    color: var(--text-muted);
    font-size: 10.5px;
    text-align: center;
  }
  .empty-icon { color: var(--accent); font-size: 20px; opacity: 0.7; }
  .empty-state small { color: var(--text-muted); font-size: 9px; }
</style>
