<script lang="ts">
  let {
    syncError,
    loading,
    status
  }: {
    syncError: string;
    loading: boolean;
    status: string;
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

  .status-text {
    max-width: 48%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-dim);
  }

  @media (max-width: 720px) {
    .hints { gap: 6px; }
    .hints span:nth-child(2) { display: none; }
    .status-text { max-width: 42%; }
  }
</style>
