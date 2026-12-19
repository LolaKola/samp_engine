<script lang="ts">
  import Move from '@lucide/svelte/icons/move';
  import MousePointer from '@lucide/svelte/icons/mouse-pointer';
  import RotateCw from '@lucide/svelte/icons/rotate-cw';
  import Scaling from '@lucide/svelte/icons/scaling';
  import Box from '@lucide/svelte/icons/box';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import Focus from '@lucide/svelte/icons/focus';
  import MapIcon from '@lucide/svelte/icons/map';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Undo2 from '@lucide/svelte/icons/undo-2';
  import Redo2 from '@lucide/svelte/icons/redo-2';
  import ImageUp from '@lucide/svelte/icons/image-up';
  import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';

  type SnapSettings = {
    enabled: boolean;
    moveStep: number;
    rotateStepDegrees: number;
    scaleStep: number;
  };

  type EditorTool = 'select' | 'move' | 'rotate' | 'scale' | 'place';

  let {
    tool,
    onToolChange,
    onReconnect,
    onResetCamera,
    onLoadWorld,
    onDeleteSelected,
    canDelete,
    canUndo,
    canRedo,
    onUndo,
    onRedo,
    txdName,
    onTxdNameChange,
    onLoadTexture,
    snapSettings,
    onSnapSettingsChange,
    objectCount,
    vkReady
  }: {
    tool: EditorTool;
    onToolChange: (tool: EditorTool) => void;
    onReconnect: () => void;
    onResetCamera: () => void;
    onLoadWorld: () => void;
    onDeleteSelected: () => void;
    canDelete: boolean;
    canUndo: boolean;
    canRedo: boolean;
    onUndo: () => void;
    onRedo: () => void;
    txdName: string;
    onTxdNameChange: (value: string) => void;
    onLoadTexture: () => void;
    snapSettings: SnapSettings;
    onSnapSettingsChange: (patch: Partial<SnapSettings>) => void;
    objectCount: number;
    vkReady: boolean;
  } = $props();
</script>

<div class="toolbar">
  <div class="tool-group" aria-label="Инструменты сцены">
    <button class="tool-button" class:active={tool === 'select'} onclick={() => onToolChange('select')} title="Выбор объекта" aria-label="Выбор объекта">
      <MousePointer size={15} />
    </button>
    <button class="tool-button" class:active={tool === 'move'} onclick={() => onToolChange('move')} title="Перемещение (W)" aria-label="Перемещение">
      <Move size={15} />
    </button>
    <button class="tool-button" class:active={tool === 'rotate'} onclick={() => onToolChange('rotate')} title="Вращение (E)" aria-label="Вращение">
      <RotateCw size={15} />
    </button>
    <button class="tool-button" class:active={tool === 'scale'} onclick={() => onToolChange('scale')} title="Масштабирование (R)" aria-label="Масштабирование">
      <Scaling size={15} />
    </button>
    <button class="tool-button" class:active={tool === 'place'} onclick={() => onToolChange('place')} title="Разместить объект" aria-label="Разместить объект">
      <Box size={15} />
    </button>
  </div>

  <div class="separator"></div>

  <div class="tool-group" aria-label="Действия редактора">
    <button class="tool-button" onclick={onReconnect} title="Переподключить вьюпорт" aria-label="Переподключить вьюпорт">
      <RotateCcw size={15} />
    </button>
    <button class="tool-button" onclick={onResetCamera} title="Сбросить камеру" aria-label="Сбросить камеру">
      <Focus size={15} />
    </button>
    <button class="tool-button" onclick={onLoadWorld} title="Загрузить карту GTA San Andreas" aria-label="Загрузить карту GTA San Andreas">
      <MapIcon size={15} />
    </button>
    <button class="tool-button" onclick={onUndo} disabled={!canUndo} title="Отменить (Ctrl+Z)" aria-label="Отменить">
      <Undo2 size={15} />
    </button>
    <button class="tool-button" onclick={onRedo} disabled={!canRedo} title="Повторить (Ctrl+Shift+Z)" aria-label="Повторить">
      <Redo2 size={15} />
    </button>
    <button class="tool-button danger" onclick={onDeleteSelected} disabled={!canDelete} title="Удалить выбранный объект" aria-label="Удалить выбранный объект">
      <Trash2 size={15} />
    </button>
  </div>

  <div class="separator"></div>

  <details class="snap-settings">
    <summary class="tool-button" title="Настройки привязки трансформаций" aria-label="Настройки привязки трансформаций">
      <SlidersHorizontal size={15} />
    </summary>
    <div class="snap-popover">
      <div class="snap-heading">Привязка трансформаций</div>
      <label class="snap-toggle">
        <input
          type="checkbox"
          checked={snapSettings.enabled}
          onchange={(event) => onSnapSettingsChange({ enabled: event.currentTarget.checked })}
        />
        <span>Использовать привязку при Shift</span>
      </label>
      <label class="snap-field">
        <span>Перемещение · единицы</span>
        <input
          type="number"
          min="0.001"
          max="1000"
          step="0.1"
          value={snapSettings.moveStep}
          onchange={(event) => {
            const value = Number(event.currentTarget.value);
            if (Number.isFinite(value) && value >= 0.001 && value <= 1000) {
              onSnapSettingsChange({ moveStep: value });
            }
          }}
        />
      </label>
      <label class="snap-field">
        <span>Вращение · градусы</span>
        <input
          type="number"
          min="0.1"
          max="180"
          step="1"
          value={snapSettings.rotateStepDegrees}
          onchange={(event) => {
            const value = Number(event.currentTarget.value);
            if (Number.isFinite(value) && value >= 0.1 && value <= 180) {
              onSnapSettingsChange({ rotateStepDegrees: value });
            }
          }}
        />
      </label>
      <label class="snap-field">
        <span>Масштаб · шаг</span>
        <input
          type="number"
          min="0.001"
          max="10"
          step="0.01"
          value={snapSettings.scaleStep}
          onchange={(event) => {
            const value = Number(event.currentTarget.value);
            if (Number.isFinite(value) && value >= 0.001 && value <= 10) {
              onSnapSettingsChange({ scaleStep: value });
            }
          }}
        />
      </label>
      <p class="snap-hint">Без Shift трансформация остаётся плавной.</p>
    </div>
  </details>

  <input
    class="txd-input"
    value={txdName}
    oninput={(event) => onTxdNameChange(event.currentTarget.value)}
    placeholder="Имя TXD…"
    spellcheck="false"
    aria-label="Имя TXD"
  />
  <button class="tool-button" onclick={onLoadTexture} title="Выбрать текстуру из TXD" aria-label="Выбрать текстуру из TXD">
    <ImageUp size={15} />
  </button>

  <div class="spacer"></div>

  <span class="object-count">Объектов: <b>{objectCount}</b></span>
  <span class="renderer-chip" class:ready={vkReady}>
    <i class="indicator"></i>{vkReady ? 'Vulkan ON' : 'Vulkan OFF'}
  </span>
</div>

<style>
  .toolbar {
    height: 44px;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 14px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border-soft);
  }

  .tool-group { display: flex; align-items: center; gap: 3px; }

  .tool-button {
    width: 31px;
    height: 31px;
    display: grid;
    place-items: center;
    border: 1px solid transparent;
    border-radius: 8px;
    color: var(--text-dim);
    transition: background 120ms ease, color 120ms ease, border-color 120ms ease;
  }

  .tool-button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text);
  }

  .tool-button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .tool-button.active {
    color: var(--accent);
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 28%, transparent);
  }

  .tool-button.danger:hover:not(:disabled) {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 12%, transparent);
  }

  .tool-button:disabled { opacity: 0.35; cursor: not-allowed; }

  .separator { width: 1px; height: 19px; background: var(--border); }
  .spacer { flex: 1; min-width: 8px; }

  .snap-settings { position: relative; }
  .snap-settings > summary { list-style: none; cursor: pointer; }
  .snap-settings > summary::-webkit-details-marker { display: none; }
  .snap-settings[open] > summary {
    color: var(--accent);
    background: var(--accent-soft);
    border-color: color-mix(in srgb, var(--accent) 28%, transparent);
  }
  .snap-popover {
    position: absolute;
    z-index: 20;
    top: calc(100% + 9px);
    left: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: 260px;
    padding: 14px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg-panel);
    box-shadow: 0 12px 32px rgb(0 0 0 / 28%);
  }
  .snap-heading { color: var(--text); font-size: 12px; font-weight: 700; }
  .snap-toggle, .snap-field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    color: var(--text-dim);
    font-size: 11px;
  }
  .snap-toggle { justify-content: flex-start; }
  .snap-toggle input { accent-color: var(--accent); }
  .snap-field input {
    width: 78px;
    height: 28px;
    padding: 0 7px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-input);
    color: var(--text);
    font: inherit;
    text-align: right;
  }
  .snap-hint { margin: 0; color: var(--text-muted); font-size: 10px; }

  .txd-input {
    width: 124px;
    height: 30px;
    margin: 0;
    padding: 0 9px;
    border: 1px solid var(--border);
    border-radius: 7px;
    background: var(--bg-input);
    color: var(--text);
    font-size: 11.5px;
  }

  .object-count { color: var(--text-muted); font-size: 11.5px; white-space: nowrap; }
  .object-count b { color: var(--text-dim); }

  .renderer-chip {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 5px 10px;
    border: 1px solid color-mix(in srgb, var(--danger) 25%, transparent);
    border-radius: 999px;
    background: color-mix(in srgb, var(--danger) 10%, transparent);
    color: #ffb4b0;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.25px;
    white-space: nowrap;
  }

  .indicator { width: 7px; height: 7px; border-radius: 50%; background: var(--danger); }

  .renderer-chip.ready {
    color: #8dffb0;
    border-color: color-mix(in srgb, var(--success) 25%, transparent);
    background: color-mix(in srgb, var(--success) 9%, transparent);
  }

  .renderer-chip.ready .indicator {
    background: var(--success);
    box-shadow: 0 0 8px color-mix(in srgb, var(--success) 70%, transparent);
    animation: pulse 2s ease infinite;
  }

  @keyframes pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.4; } }

  @media (max-width: 760px) {
    .toolbar { gap: 5px; padding: 0 8px; }
    .object-count { display: none; }
    .txd-input { width: 90px; }
  }
</style>
