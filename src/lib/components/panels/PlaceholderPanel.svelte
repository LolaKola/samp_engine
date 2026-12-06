<script lang="ts">
  let { title, points = [] }: { title: string; points?: string[] } = $props();
</script>
<div class="panel">
  <h2>{title}</h2>
  <p>Модуль в разработке — каркас под будущую логику.</p>
  <ul>
    {#each points as p}<li>{p}</li>{/each}
  </ul>
</div>
<style>
  .panel { padding: 24px; max-width: 640px; }
  h2 { font-size: 16px; margin-bottom: 8px; }
  p { color: var(--text-muted); font-size: 13px; margin-bottom: 12px; }
  li { font-size: 13px; color: var(--text-dim); margin: 4px 0; }
</style>
