<script lang="ts">
  import type { SceneObject } from '$lib/features/map-editor/state/scene';
  type Axis = 0 | 1 | 2;
  type TransformField = 'position' | 'rotationDeg';
  let { syncError, loading, status, selectedObject = null, canEditSelection = false, onUpdateAxis, onUpdateScale, onResetTransform }: {
    syncError: string; loading: boolean; status: string; selectedObject?: SceneObject | null; canEditSelection?: boolean;
    onUpdateAxis?: (field: TransformField, axis: Axis, value: number) => void;
    onUpdateScale?: (value: number) => void; onResetTransform?: (field: TransformField | 'scale') => void;
  } = $props();
  const displayStatus = $derived(syncError ? 'Ошибка сцены: ' + syncError : loading ? 'Загрузка ассетов…' : status);
</script>

<footer class="statusbar">
  <div class="hints"><span><kbd>СКМ</kbd> вращение камеры</span><span><kbd>Shift + СКМ</kbd> панорама</span><span><kbd>Колесо</kbd> масштаб камеры</span></div>
  {#if selectedObject}
    <div class="transform-readout" aria-label="Трансформация выбранного объекта">
      <section class="transform-group" aria-label="Положение">
        <span class="group-label">POSITION</span>
        {#each ['X','Y','Z'] as axis,index}
          <label class="axis-field"><span class:axis-x={index===0} class:axis-y={index===1} class:axis-z={index===2}>{axis}</span>
            <input type="number" disabled={!canEditSelection} step="0.1" aria-label={'Положение '+axis} value={selectedObject.position[index as Axis]}
              onchange={(event)=>onUpdateAxis?.('position',index as Axis,Number(event.currentTarget.value))}/></label>
        {/each}
        <button type="button" class="reset-button" disabled={!canEditSelection} onclick={()=>onResetTransform?.('position')} aria-label="Сбросить положение">↺</button>
      </section>
      <section class="transform-group" aria-label="Вращение">
        <span class="group-label">ROTATION</span>
        {#each ['X','Y','Z'] as axis,index}
          <label class="axis-field"><span class:axis-x={index===0} class:axis-y={index===1} class:axis-z={index===2}>{axis}</span>
            <input type="number" disabled={!canEditSelection} step="1" aria-label={'Вращение '+axis} value={selectedObject.rotationDeg[index as Axis]}
              onchange={(event)=>onUpdateAxis?.('rotationDeg',index as Axis,Number(event.currentTarget.value))}/></label>
        {/each}
        <button type="button" class="reset-button" disabled={!canEditSelection} onclick={()=>onResetTransform?.('rotationDeg')} aria-label="Сбросить вращение">↺</button>
      </section>
      <section class="transform-group scale-group" aria-label="Масштаб">
        <span class="group-label">SCALE</span>
        <label class="scale-field"><input type="number" disabled={!canEditSelection} min="0.001" max="1000" step="0.1" aria-label="Масштаб объекта" value={selectedObject.scale}
          onchange={(event)=>onUpdateScale?.(Number(event.currentTarget.value))}/><span>×</span></label>
        <button type="button" class="reset-button" disabled={!canEditSelection} onclick={()=>onResetTransform?.('scale')} aria-label="Сбросить масштаб">↺</button>
      </section>
    </div>
  {/if}
  <span class="status-text" title={syncError || status}>{displayStatus}</span>
</footer>

<style>
  .statusbar{min-height:54px;flex-shrink:0;display:flex;align-items:center;justify-content:space-between;gap:12px;padding:5px 12px;border-top:1px solid var(--border-soft);background:var(--bg-panel);color:var(--text-muted);font-size:10px}
  .hints{display:flex;align-items:center;flex-wrap:wrap;gap:8px 12px;white-space:nowrap}.hints span{display:inline-flex;align-items:center;gap:5px}kbd{padding:2px 5px;border:1px solid var(--border);border-radius:4px;background:var(--bg-elevated);color:var(--text-dim);font:inherit;font-size:9px}
  .transform-readout{display:flex;align-items:center;gap:8px;min-width:0}.transform-group{display:flex;align-items:center;gap:4px;padding:4px 7px;border:1px solid var(--border-soft);border-radius:6px;background:var(--bg-elevated)}.group-label{margin-right:3px;color:var(--text-muted);font-size:8px;font-weight:750;letter-spacing:.45px}
  .axis-field{display:inline-flex;align-items:center;gap:2px}.axis-field>span{width:8px;font-size:8px;font-weight:750}.axis-x{color:#e87979}.axis-y{color:#75c98a}.axis-z{color:#79a9ec}
  .axis-field input,.scale-field input{width:47px;height:22px;padding:0 3px;border:1px solid var(--border-soft);border-radius:4px;background:var(--bg-input);color:var(--text);font:inherit;font-size:9px;font-variant-numeric:tabular-nums;text-align:right}
  .scale-field{display:flex;align-items:center;gap:3px;color:var(--text-muted)}.scale-field input{width:52px}.reset-button{width:19px;height:20px;border:1px solid var(--border-soft);border-radius:4px;background:transparent;color:var(--text-muted);cursor:pointer}.reset-button:hover:not(:disabled){border-color:var(--accent);color:var(--accent)}.reset-button:disabled{opacity:.4;cursor:not-allowed}
  .axis-field input:focus,.scale-field input:focus{outline:1px solid var(--accent);border-color:var(--accent)}.status-text{max-width:18%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:var(--text-dim)}
  @media(max-width:1100px){.hints span:nth-child(2){display:none}.group-label{display:none}.axis-field input{width:40px}}
  @media(max-width:760px){.hints{display:none}.statusbar{justify-content:center}.status-text{display:none}.transform-readout{gap:4px}.transform-group{gap:2px;padding:3px}}
</style>