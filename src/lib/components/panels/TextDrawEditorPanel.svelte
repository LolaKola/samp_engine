<script lang="ts">
  import Type from '@lucide/svelte/icons/type';
  import Eye from '@lucide/svelte/icons/eye';
  import FileCode2 from '@lucide/svelte/icons/file-code-2';
  import PanelShell from '$lib/components/PanelShell.svelte';

  let text = $state('Samp Engine');
  let x = $state(220);
  let y = $state(200);
  let letterX = $state(0.4);
  let letterY = $state(1.2);
  let color = $state('#ffffff');
  let box = $state(true);
  let boxColor = $state('#00000088');

  // Генерация Pawn-кода для TextDraw
  const code = $derived(`new Text:td = TextDrawCreate(${x}.0, ${y}.0, "${text}");
TextDrawLetterSize(td, ${letterX}, ${letterY});
TextDrawColor(td, 0x${color.slice(1)}FF);
${box ? `TextDrawUseBox(td, 1);\nTextDrawBoxColor(td, 0x00000088);` : ''}
TextDrawShowForPlayer(playerid, td);`);
</script>

<PanelShell icon={Type} title="TextDraw / HUD" subtitle="Визуальный конструктор элементов интерфейса">
  <div class="grid">
    <!-- Форма параметров -->
    <div class="form card">
      <div class="card-head"><Type size={14} /> Параметры</div>
      <label class="col">
        <span>Текст</span>
        <input bind:value={text} spellcheck="false" />
      </label>

      <div class="coord-row">
        <label>
          <span>X</span>
          <input type="number" bind:value={x} />
        </label>
        <label>
          <span>Y</span>
          <input type="number" bind:value={y} />
        </label>
      </div>

      <div class="coord-row">
        <label>
          <span>Letter X</span>
          <input type="number" step="0.05" bind:value={letterX} />
        </label>
        <label>
          <span>Letter Y</span>
          <input type="number" step="0.05" bind:value={letterY} />
        </label>
      </div>

      <label class="row">
        <span>Цвет</span>
        <div class="color-wrap">
          <input type="color" bind:value={color} class="color-input" />
          <input type="text" bind:value={color} spellcheck="false" class="color-text" />
        </div>
      </label>

      <label class="toggle-row">
        <span>Box (подложка)</span>
        <button
          type="button"
          class="toggle"
          class:on={box}
          onclick={() => (box = !box)}
          aria-label="Включить подложку Box"
          aria-pressed={box}
        >
          <span class="knob"></span>
        </button>
      </label>
    </div>

    <!-- Превью + код -->
    <div class="preview-col">
      <div class="card preview-card">
        <div class="card-head"><Eye size={14} /> Превью (640×480)</div>
        <div class="screen">
          <!-- Визуальная сетка для ориентира -->
          <div class="grid-overlay"></div>
          <div
            class="td"
            style="left:{x / 6.4}%;top:{y / 4.8}%;color:{color};background:{box ? boxColor : 'transparent'};font-size:{letterY * 10}px"
          >
            {text}
          </div>
        </div>
      </div>
      <div class="card code-card">
        <div class="card-head"><FileCode2 size={14} /> Сгенерированный код</div>
        <pre class="code">{code}</pre>
      </div>
    </div>
  </div>
</PanelShell>

<style>
  .grid { display: grid; grid-template-columns: 300px 1fr; gap: 14px; }

  .card {
    padding: 14px 16px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
  }
  .card-head {
    display: flex; align-items: center; gap: 7px;
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted); margin-bottom: 12px;
    padding-bottom: 10px; border-bottom: 1px solid var(--border-soft);
  }

  .form { display: flex; flex-direction: column; gap: 10px; }
  label.col { display: flex; flex-direction: column; gap: 5px; }
  label.col > span {
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }
  input[type="text"], input[type="number"] {
    padding: 7px 10px; font-size: 12.5px;
  }

  .coord-row { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .coord-row label { display: flex; flex-direction: column; gap: 5px; }
  .coord-row span {
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }

  label.row {
    display: flex; align-items: center; gap: 10px;
    font-size: 12px; color: var(--text-muted);
  }
  label.row > span {
    min-width: 72px; font-size: 10.5px; font-weight: 700;
    text-transform: uppercase; letter-spacing: 0.5px;
  }
  .color-wrap { flex: 1; display: flex; gap: 6px; align-items: center; }
  .color-input {
    width: 32px; height: 30px; padding: 2px;
    border: 1px solid var(--border); border-radius: 6px;
    background: var(--bg-input); cursor: pointer;
  }
  .color-input::-webkit-color-swatch-wrapper { padding: 0; }
  .color-input::-webkit-color-swatch { border: none; border-radius: 4px; }
  .color-text { flex: 1; font-family: Consolas, monospace; font-size: 11.5px; }

  .toggle-row {
    display: flex; align-items: center; justify-content: space-between;
    padding: 6px 0;
  }
  .toggle-row span {
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }
  .toggle {
    width: 42px; height: 24px; border-radius: 12px; flex-shrink: 0;
    background: var(--bg-input); border: 1px solid var(--border);
    position: relative; transition: background 0.18s ease, border-color 0.18s ease;
  }
  .toggle.on {
    background: var(--gradient-accent); border-color: transparent;
    box-shadow: 0 2px 10px var(--accent-glow);
  }
  .knob {
    position: absolute; top: 2px; left: 2px;
    width: 18px; height: 18px; border-radius: 50%;
    background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, 0.4);
    transition: transform 0.18s cubic-bezier(0.34, 1.56, 0.64, 1);
  }
  .toggle.on .knob { transform: translateX(18px); }

  .preview-col { display: flex; flex-direction: column; gap: 14px; min-width: 0; }
  .preview-card { flex-shrink: 0; }
  .code-card { flex: 1; min-height: 0; display: flex; flex-direction: column; }

  /* GTA SA-стиль экрана */
  .screen {
    position: relative; width: 100%; aspect-ratio: 4 / 3;
    background: linear-gradient(180deg, #1a3040 0%, #0c1820 60%, #080f18 100%);
    border: 1px solid var(--border); border-radius: var(--radius);
    overflow: hidden;
  }
  .grid-overlay {
    position: absolute; inset: 0;
    background-image:
      linear-gradient(rgba(255, 255, 255, 0.04) 1px, transparent 1px),
      linear-gradient(90deg, rgba(255, 255, 255, 0.04) 1px, transparent 1px);
    background-size: 10% 10%;
    pointer-events: none;
  }
  .td {
    position: absolute; padding: 4px 8px; white-space: nowrap;
    font-family: Tahoma, 'Arial', sans-serif; font-weight: 600;
    text-shadow: 1px 1px 0 rgba(0, 0, 0, 0.5);
  }

  .code {
    flex: 1; margin: 0; padding: 12px;
    background: #0a0c10; border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    font-family: Consolas, 'Courier New', monospace; font-size: 12px;
    color: #b0b6c0; overflow: auto; white-space: pre-wrap; user-select: text;
  }

  @media (max-width: 900px) {
    .grid { grid-template-columns: 1fr; }
  }
</style>