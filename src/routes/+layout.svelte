<script lang="ts">
  import TitleBar from '$lib/components/TitleBar.svelte';
  import Splash from '$lib/components/Splash.svelte';
  let { children } = $props();
  let loading = $state(true);
</script>

{#if loading}
  <Splash onDone={() => (loading = false)} />
{:else}
  <div class="shell">
    <TitleBar />
    {@render children()}
  </div>
{/if}

<style>
  :global(:root) {
    --bg: #0c0e12;
    --bg-panel: #13161c;
    --bg-elevated: #1a1e26;
    --bg-hover: #222833;
    --bg-input: #151920;
    --border: #2a303c;
    --border-soft: #1e232c;
    --text: #e8eaef;
    --text-dim: #8f96a3;
    --text-muted: #5c6573;
    --accent: #ff7a2f;
    --accent-hover: #ff8f4d;
    --accent-dim: #c45a1f;
    --accent-soft: rgba(255, 122, 47, 0.14);
    --accent-glow: rgba(255, 122, 47, 0.22);
    --success: #3dd68c;
    --warning: #f5a524;
    --danger: #e5484d;
    --info: #5b9cff;
    --titlebar-h: 38px;
    --sidebar-w: 200px;
    --statusbar-h: 28px;
    --radius-sm: 6px;
    --radius: 9px;
    --radius-lg: 14px;
    --shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    --shadow-sm: 0 4px 16px rgba(0, 0, 0, 0.35);
    color-scheme: dark;
    font-family: 'Segoe UI', system-ui, -apple-system, BlinkMacSystemFont, sans-serif;
    font-size: 13.5px;
    line-height: 1.45;
    -webkit-font-smoothing: antialiased;
  }
  :global(*) { box-sizing: border-box; margin: 0; padding: 0; }
  :global(html), :global(body) { height: 100%; overflow: hidden; }
  :global(body) { background: var(--bg); color: var(--text); user-select: none; }
  :global(button) { font: inherit; color: inherit; background: none; border: none; cursor: pointer; }
  :global(input), :global(textarea), :global(select) {
    font: inherit; color: inherit; background: var(--bg-input);
    border: 1px solid var(--border); border-radius: var(--radius-sm); outline: none;
  }
  :global(input:focus), :global(textarea:focus), :global(select:focus) {
    border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-soft);
  }
  :global(::-webkit-scrollbar) { width: 9px; height: 9px; }
  :global(::-webkit-scrollbar-thumb) {
    background: #2e3542; border-radius: 5px; border: 2px solid transparent; background-clip: padding-box;
  }
  :global(::-webkit-scrollbar-track) { background: transparent; }
  .shell { height: 100vh; display: flex; flex-direction: column; background: var(--bg); }
</style>
