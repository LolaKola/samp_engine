<script lang="ts">
  import Hammer from '@lucide/svelte/icons/hammer';
  import PanelShell from '$lib/components/PanelShell.svelte';

  let { title = 'Модуль', points = [] }: { title: string; points?: string[] } = $props();
</script>

<PanelShell icon={Hammer} title={title} subtitle="Модуль в активной разработке">
  <div class="placeholder">
    <div class="emoji">🚧</div>
    <p class="lead">Этот модуль ещё в работе — каркас под будущую логику.</p>
    {#if points.length > 0}
      <div class="card">
        <div class="card-head">Планируется</div>
        <ul>
          {#each points as p}
            <li><span class="dot"></span>{p}</li>
          {/each}
        </ul>
      </div>
    {/if}
  </div>
</PanelShell>

<style>
  .placeholder {
    display: flex; flex-direction: column; align-items: center;
    text-align: center; padding: 40px 20px; max-width: 540px; margin: 0 auto;
  }
  .emoji {
    font-size: 48px; line-height: 1;
    padding: 20px;
    background: var(--gradient-accent);
    border-radius: 20px;
    box-shadow: 0 8px 30px var(--accent-glow);
    animation: float 3s ease-in-out infinite;
  }
  @keyframes float {
    0%, 100% { transform: translateY(0); }
    50% { transform: translateY(-6px); }
  }
  .lead {
    margin-top: 20px; font-size: 14px; color: var(--text-dim);
    line-height: 1.55;
  }
  .card {
    margin-top: 24px; width: 100%;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg); padding: 14px 18px;
    text-align: left;
  }
  .card-head {
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.6px; color: var(--accent); margin-bottom: 10px;
  }
  ul { list-style: none; display: flex; flex-direction: column; gap: 8px; }
  li {
    display: flex; align-items: center; gap: 10px;
    font-size: 13px; color: var(--text-dim);
  }
  .dot {
    width: 6px; height: 6px; border-radius: 50%;
    background: var(--gradient-accent); flex-shrink: 0;
  }
</style>