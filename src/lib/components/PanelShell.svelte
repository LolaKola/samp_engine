<script lang="ts">
  // Универсальная обёртка панели: шапка (иконка + заголовок + кнопки) и контент
  let { icon: Icon = undefined, title = '', subtitle = '', actions = undefined, children } = $props();
</script>

<div class="panel-shell">
  <header class="head">
    {#if Icon}
      <div class="icon-box"><Icon size={18} strokeWidth={1.75} /></div>
    {/if}
    <div class="titles">
      <h2>{title}</h2>
      {#if subtitle}<p>{subtitle}</p>{/if}
    </div>
    {#if actions}
      <div class="actions">{@render actions()}</div>
    {/if}
  </header>
  <div class="body">
    {@render children?.()}
  </div>
</div>

<style>
  .panel-shell { flex: 1; display: flex; flex-direction: column; min-height: 0; animation: fadeUp 0.3s ease both; }
  .head {
    display: flex; align-items: center; gap: 14px;
    padding: 14px 20px;
    border-bottom: 1px solid var(--border-soft);
    flex-shrink: 0;
  }
  .icon-box {
    width: 38px; height: 38px; display: grid; place-items: center; flex-shrink: 0;
    border-radius: 10px;
    background: var(--gradient-accent); color: #14100c;
    box-shadow: 0 4px 14px var(--accent-glow);
  }
  .titles h2 { font-size: 15px; font-weight: 650; letter-spacing: -0.2px; }
  .titles p { font-size: 12px; color: var(--text-muted); margin-top: 1px; }
  .actions { margin-left: auto; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .body { flex: 1; min-height: 0; overflow: auto; padding: 18px 20px; display: flex; flex-direction: column; gap: 14px; }
  @keyframes fadeUp { from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: none; } }
</style>