<script lang="ts">
  import { onMount } from 'svelte';
  import Box from '@lucide/svelte/icons/box';

  let progress = $state(0);
  let done = $state(false);
  let status = $state('Инициализация…');

  const steps = [
    { at: 0.12, text: 'Загрузка ядра…' },
    { at: 0.38, text: 'Подготовка редактора…' },
    { at: 0.65, text: 'Проверка окружения…' },
    { at: 0.88, text: 'Почти готово…' }
  ];

  const DURATION = 2400;

  onMount(() => {
    const start = performance.now();
    const tick = () => {
      const elapsed = performance.now() - start;
      progress = Math.min(elapsed / DURATION, 1);
      for (const s of steps) if (progress >= s.at) status = s.text;
      if (progress < 1) requestAnimationFrame(tick);
      else {
        status = 'Готово';
        done = true;
      }
    };
    requestAnimationFrame(tick);
  });

  let { onDone }: { onDone: () => void } = $props();
  $effect(() => { if (done) onDone(); });
</script>

<div class="splash">
  <div class="glow"></div>
  <div class="logo-wrap">
    <div class="logo"><Box size={34} strokeWidth={1.4} /></div>
    <div class="ring"></div>
  </div>
  <h1>Samp Engine</h1>
  <p class="sub">{status}</p>
  <div class="bar"><div class="fill" style="width: {progress * 100}%"></div></div>
  <span class="percent">{Math.round(progress * 100)}%</span>
</div>

<style>
  .splash {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    background: var(--bg);
    overflow: hidden;
  }
  .glow {
    position: absolute;
    width: 420px;
    height: 420px;
    border-radius: 50%;
    background: radial-gradient(circle, var(--accent-glow), transparent 70%);
    opacity: 0.35;
    filter: blur(40px);
    pointer-events: none;
  }
  .logo-wrap {
    position: relative;
    width: 92px;
    height: 92px;
    display: grid;
    place-items: center;
    margin-bottom: 6px;
  }
  .logo {
    width: 74px;
    height: 74px;
    display: grid;
    place-items: center;
    border-radius: 20px;
    background: var(--bg-elevated);
    color: var(--accent);
    box-shadow: 0 0 0 1px var(--border), 0 0 40px var(--accent-glow);
    z-index: 1;
  }
  .ring {
    position: absolute;
    inset: 0;
    border-radius: 24px;
    border: 1.5px solid var(--accent);
    opacity: 0.4;
    animation: pulse-ring 1.7s ease-out infinite;
  }
  h1 { font-size: 23px; font-weight: 700; letter-spacing: 0.3px; }
  .sub { font-size: 12.5px; color: var(--text-dim); min-height: 1.2em; }
  .bar {
    width: 220px;
    height: 3px;
    margin-top: 10px;
    background: var(--bg-elevated);
    border-radius: 2px;
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: linear-gradient(90deg, var(--accent-dim), var(--accent));
    border-radius: 2px;
  }
  .percent {
    font-size: 11px;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }
  @keyframes pulse-ring {
    0% { transform: scale(0.9); opacity: 0.55; }
    100% { transform: scale(1.2); opacity: 0; }
  }
</style>
