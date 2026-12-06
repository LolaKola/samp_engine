<script lang="ts">
  let text = $state('Samp Engine');
  let x = $state(220);
  let y = $state(200);
  let letterX = $state(0.4);
  let letterY = $state(1.2);
  let color = $state('#ffffff');
  let box = $state(true);
  let boxColor = $state('#00000088');

  const code = $derived(`new Text:td = TextDrawCreate(${x}.0, ${y}.0, "${text}");
TextDrawLetterSize(td, ${letterX}, ${letterY});
TextDrawColor(td, 0x${color.slice(1)}FF);
${box ? `TextDrawUseBox(td, 1);\nTextDrawBoxColor(td, 0x00000088);` : ''}
TextDrawShowForPlayer(playerid, td);`);
</script>

<div class="panel">
  <h2>TextDraw / HUD</h2>
  <div class="grid">
    <div class="form">
      <label>Текст <input bind:value={text} /></label>
      <label>X <input type="number" bind:value={x} /></label>
      <label>Y <input type="number" bind:value={y} /></label>
      <label>Letter X <input type="number" step="0.05" bind:value={letterX} /></label>
      <label>Letter Y <input type="number" step="0.05" bind:value={letterY} /></label>
      <label>Цвет <input type="color" bind:value={color} /></label>
      <label class="chk"><input type="checkbox" bind:checked={box} /> Box</label>
    </div>
    <div class="prev-wrap">
      <div class="screen">
        <div
          class="td"
          style="left:{x / 6.4}%;top:{y / 4.5}%;color:{color};background:{box ? boxColor : 'transparent'};font-size:{letterY * 10}px"
        >
          {text}
        </div>
      </div>
      <pre class="code">{code}</pre>
    </div>
  </div>
</div>

<style>
  .panel { padding: 16px; overflow: auto; flex: 1; }
  h2 { margin-bottom: 12px; }
  .grid { display: grid; grid-template-columns: 240px 1fr; gap: 16px; }
  .form { display: flex; flex-direction: column; gap: 8px; }
  label { font-size: 12px; color: var(--text-muted); display: flex; flex-direction: column; gap: 4px; }
  .chk { flex-direction: row; align-items: center; gap: 8px; }
  input { padding: 6px 8px; border-radius: 6px; border: 1px solid var(--border); background: var(--bg-panel); color: var(--text); }
  .screen {
    position: relative; width: 100%; aspect-ratio: 16/9; background: linear-gradient(180deg, #1a3040, #0c1018);
    border: 1px solid var(--border); border-radius: 8px; overflow: hidden;
  }
  .td { position: absolute; padding: 4px 8px; white-space: nowrap; font-family: Tahoma, sans-serif; }
  .code { margin-top: 10px; padding: 12px; background: #0a0c10; border-radius: 8px; font-size: 12px; overflow: auto; }
</style>
