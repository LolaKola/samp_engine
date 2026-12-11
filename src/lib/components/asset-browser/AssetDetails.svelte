<script lang="ts">
  import type {
    AssetEntry,
    AssetKind,
    AssetSource
  } from './types';

  let {
    asset,
    kindLabel,
    formatBytes,
    formatDate,
    sourceLabel
  }: {
    asset: AssetEntry | null;
    kindLabel: (kind: AssetKind) => string;
    formatBytes: (bytes: number | null) => string;
    formatDate: (timestamp: number | null) => string;
    sourceLabel: (source: AssetSource, sourceId: number) => string;
  } = $props();
</script>

<aside class="details-panel">
  <div class="panel-heading">Свойства ресурса</div>

  {#if asset}
    <div class="detail-format">
      {asset.format.toUpperCase()}
    </div>

    <h2 class="detail-name">{asset.name}</h2>

    <dl class="properties">
      <dt>Тип</dt>
      <dd>{kindLabel(asset.kind)}</dd>

      <dt>Размер</dt>
      <dd>{formatBytes(asset.size_bytes)}</dd>

      <dt>Model ID</dt>
      <dd>{asset.model_id ?? '—'}</dd>

      <dt>TXD</dt>
      <dd>{asset.txd_name ?? '—'}</dd>

      <dt>Категория</dt>
      <dd>{asset.category ?? '—'}</dd>

      <dt>Изменён</dt>
      <dd>{formatDate(asset.modified_unix_ms)}</dd>

      <dt>Источник</dt>
      <dd class="source-value">
        {sourceLabel(asset.source, asset.source_id)}
      </dd>
    </dl>
  {:else}
    <div class="details-empty">
      Выбери ресурс, чтобы посмотреть его свойства.
    </div>
  {/if}
</aside>

<style>
  .details-panel {
    min-width: 0;
    padding: 13px;
    overflow: auto;
    flex: 1;
    min-height: 0;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }

  .panel-heading {
    margin-bottom: 11px;
    color: var(--text-dim);
    font-size: 11px;
    font-weight: 700;
  }

  .detail-format {
    display: inline-flex;
    margin-bottom: 10px;
    padding: 3px 6px;
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--accent);
    font-size: 9px;
    font-weight: 800;
    letter-spacing: 0.5px;
  }

  .detail-name {
    overflow-wrap: anywhere;
    color: var(--text);
    font-size: 14px;
    font-weight: 650;
  }

  .properties {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-top: 18px;
  }

  .properties dt {
    margin-top: 7px;
    color: var(--text-muted);
    font-size: 10px;
  }

  .properties dd {
    color: var(--text);
    font-size: 11px;
  }

  .properties dd.source-value {
    overflow-wrap: anywhere;
    color: var(--text-dim);
    font-family: Consolas, monospace;
    font-size: 10px;
  }

  .details-empty {
    max-width: 300px;
    margin-top: 18px;
    color: var(--text-muted);
    font-size: 11px;
  }
</style>