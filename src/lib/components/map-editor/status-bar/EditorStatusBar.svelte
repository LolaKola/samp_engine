<script lang="ts">
  import type { SceneObject } from '$lib/features/map-editor/state/scene';

  type Axis = 0 | 1 | 2;

  let {
    syncError,
    loading,
    status,
    selectedObject = null,
    canEditSelection = false,
    onUpdateAxis,
    onResetPosition
  }: {
    syncError: string;
    loading: boolean;
    status: string;
    selectedObject?: SceneObject | null;
    canEditSelection?: boolean;
    onUpdateAxis?: (field: 'position', axis: Axis, value: number) => void;
    onResetPosition?: () => void;
  } = $props();

  const displayStatus = $derived(
    syncError ? `Ошибка сцены: ${syncError}` : loading ? 'Загрузка ассетов…' : status
  );
</script>

<footer class="statusbar">
  <div class="hints">
    <span><kbd>СКМ</kbd> вращение</span>
    <span><kbd>Shift + СКМ</kbd> панорама</span>
    <span><kbd>Колесо</kbd> масштаб</span>
  </div>
  {#if selectedObject}
    <div class="position-readout" aria-label="Мировые координаты выбранного объекта">
      <span class="position-label">WORLD</span>
      {#each ['X', 'Y', 'Z'] as axis, index}
        <label class="position-axis">
          <span class:axis-x={index === 0} class:axis-y={index === 1} class:axis-z={index === 2}>{axis}</span>
          <input
            type="number"
            disabled={!canEditSelection}
            step="0.1"
            aria-label={`Положение ${axis}`}
            value={selectedObject.position[index as Axis]}
            onchange={(event) => onUpdateAxis?.('position', index as Axis, Number(event.currentTarget.value))}
          />
        </label>
      {/each}
      <button type="button" class="reset-position" disabled={!canEditSelection} onclick={onResetPosition} aria-label="Сбросить положение">↺</button>
    </div>
  {/if}
  <span class="status-text" title={syncError || status}>{displayStatus}</span>
</footer>

<style>
  .statusbar {
    min-height: 28px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 0 14px;
    border-top: 1px solid var(--border-soft);
    background: var(--bg-panel);
    color: var(--text-muted);
    font-size: 10.5px;
  }

  .hints { display: flex; align-items: center; gap: 13px; white-space: nowrap; }
  .hints span { display: inline-flex; align-items: center; gap: 5px; }
  kbd {
    padding: 2px 5px;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font: inherit;
    font-size: 9.5px;
  }

  .position-readout {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 5px;
    padding: 0 10px;
    border-left: 1px solid var(--border-soft);
    border-right: 1px solid var(--border-soft);
  }
  .position-label { color: var(--text-muted); font-size: 8px; font-weight: 700; letter-spacing: 0.5px; }
  .position-axis { display: inline-flex; align-items: center; gap: 3px; }
  .position-axis span { width: 9px; font-size: 9px; font-weight: 700; }
  .axis-x { color: #e87979; }
  .axis-y { color: #75c98a; }
  .axis-z { color: #79a9ec; }
  .position-axis input {
    width: 58px;
    height: 21px;
    padding: 0 4px;
    border: 1px solid var(--border-soft);
    border-radius: 4px;
    background: var(--bg-input);
    color: var(--text);
    font: inherit;
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .position-axis input:focus { outline: 1px solid var(--accent); border-color: var(--accent); }
  .reset-position {
    width: 20px;
    height: 20px;
    border: 1px solid var(--border-soft);
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    cursor: pointer;
  }
  .reset-position:hover:not(:disabled) { color: var(--accent); border-color: var(--accent); }
  .reset-position:disabled { opacity: 0.4; cursor: not-allowed; }

  .status-text {
    max-width: 32%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-dim);
  }

  @media (max-width: 720px) {
    .hints { gap: 6px; }
    .hints span:nth-child(2) { display: none; }
    .position-readout { gap: 3px; padding: 0 5px; }
    .position-axis input { width: 46px; }
    .status-text { max-width: 24%; }
  }
</style>
