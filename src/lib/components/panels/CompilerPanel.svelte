<script lang="ts">
  import Play from '@lucide/svelte/icons/play';
  import FolderSearch from '@lucide/svelte/icons/folder-search';
  import Package from '@lucide/svelte/icons/package';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import Hammer from '@lucide/svelte/icons/hammer';
  import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
  import CircleCheck from '@lucide/svelte/icons/circle-check';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import FileCode from '@lucide/svelte/icons/file-code';
  import Braces from '@lucide/svelte/icons/braces';
  import PanelShell from '$lib/components/PanelShell.svelte';
  import {
    projectInfo,
    includeIndex,
    compileLog,
    lastCompile,
    lastOptimizationReport,
    compileMain,
    compileVisualMain,
    detectPawncc,
    refreshIncludes,
    saveManifest,
    type Diagnostic
  } from '$lib/stores/project';
  import {
    activeModule,
    editorMode
  } from '$lib/stores/app';

  import { focusVisualNode } from '$lib/visual/store';
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';

  let busy = $state(false);
  let err = $state('');

  onMount(() => {
    if ($projectInfo) refreshIncludes().catch(console.warn);
  });

  // Выбор pawncc.exe вручную
  async function pickPawncc() {
    const f = await open({ multiple: false, title: 'pawncc.exe' });
    if (!f || typeof f !== 'string' || !$projectInfo) return;
    $projectInfo.manifest.settings.pawncc_path = f;
    projectInfo.set($projectInfo);
    await saveManifest();
  }

  // Автопоиск pawncc рядом с проектом
  async function autoDetect() {
    const list = await detectPawncc();
    if (list.length && $projectInfo) {
      const root = $projectInfo.root.replace(/\\/g, '/');
      const hit = list[0].replace(/\\/g, '/');
      $projectInfo.manifest.settings.pawncc_path = hit.startsWith(root)
        ? hit.slice(root.length).replace(/^\//, '')
        : list[0];
      projectInfo.set($projectInfo);
      await saveManifest();
      err = '';
    } else {
      err = 'pawncc не найден — положи pawno/ в проект или укажи путь';
    }
  }

  async function run() {
    err = '';
    busy = true;
    try {
      await compileMain();
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }

  /**
   * Запускает новую Rust Visual Compilation Pipeline.
   *
   * Отдельный путь сохраняет старый compileMain для сравнения
   * с TypeScript Codegen.
   */
  async function runVisual() {
    err = '';
    busy = true;

    try {
      await compileVisualMain();
    } catch (error) {
      err = String(error);
    } finally {
      busy = false;
    }
  }

  /**
   * Переходит из Compiler Diagnostics к проблемному Visual Node.
   */
  function openVisualDiagnostic(diagnostic: Diagnostic) {
    if (!diagnostic.graph_id || !diagnostic.node_id) {
      return;
    }

    const focused = focusVisualNode(
      diagnostic.graph_id,
      diagnostic.node_id
    );

    if (!focused) {
      err =
        `Не удалось найти Visual Node: ${diagnostic.graph_id} / ${diagnostic.node_id}`;

      return;
    }

    // Открываем редактор и переключаемся в Visual Graph.
    activeModule.set('editor');
    editorMode.set('visual');
  }

  function clearLog() {
    compileLog.set('');
  }

  // Уникальные include-файлы (с максимумом natives)
  const uniqueFiles = $derived.by(() => {
    const files = $includeIndex?.files ?? [];
    const map = new Map<string, (typeof files)[0]>();
    for (const f of files) {
      const key = f.name.toLowerCase();
      if (!map.has(key) || f.natives.length > (map.get(key)?.natives.length ?? 0)) {
        map.set(key, f);
      }
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  });
</script>

<PanelShell icon={Hammer} title="Компилятор Pawn" subtitle="pawncc из pawno/ · includes из pawno/include/">
  {#snippet actions()}
    <button class="btn" onclick={() => refreshIncludes()} disabled={!$projectInfo}>
      <Package size={15} /> Index
    </button>
    <button class="btn primary" onclick={run} disabled={busy || !$projectInfo}>
      <Play size={15} /> {busy ? 'Сборка…' : 'Собрать'}
    </button>
    <button
      class="btn"
      onclick={runVisual}
      disabled={busy || !$projectInfo}
      title="Rust Pawn Generator + Compiler Diagnostics + SourceMap"
    >
      <Braces size={15} />
      {busy ? 'Сборка…' : 'Rust + SourceMap'}
    </button>
  {/snippet}

  {#if !$projectInfo}
    <div class="warn"><TriangleAlert size={15} /> Открой проект — компиляция идёт в папку проекта.</div>
  {:else}
    <!-- Карточки статистики -->
    <div class="grid">
      <div class="card">
        <div class="c-head"><FolderOpen size={13} /> Проект</div>
        <b>{$projectInfo.manifest.name}</b>
      </div>
      <div class="card">
        <div class="c-head"><FileCode size={13} /> Скрипт</div>
        <b>{$projectInfo.manifest.main_script}</b>
      </div>
      <div class="card">
        <div class="c-head"><Braces size={13} /> Natives</div>
        <b>{$includeIndex?.natives.length ?? 0}</b>
        <small>{uniqueFiles.length} .inc файлов</small>
      </div>
    </div>

    <!-- Путь к pawncc -->
    <div class="row">
      <label>
        <span>pawncc</span>
        <input
          value={$projectInfo.manifest.settings.pawncc_path}
          spellcheck="false"
          oninput={(e) => {
            if (!$projectInfo) return;
            $projectInfo.manifest.settings.pawncc_path = e.currentTarget.value;
            projectInfo.set($projectInfo);
          }}
          placeholder="pawno/pawncc.exe"
        />
      </label>
      <button class="btn" onclick={pickPawncc}><FolderSearch size={15} /> Обзор</button>
      <button class="btn" onclick={autoDetect}>Авто</button>
    </div>

    {#if err}<div class="warn"><TriangleAlert size={15} /> {err}</div>{/if}

    <!-- Результат сборки -->
    {#if $lastCompile}
      <div class="result" class:ok={$lastCompile.success}>
        {#if $lastCompile.success}<CircleCheck size={15} />{:else}<TriangleAlert size={15} />{/if}
        <b>{$lastCompile.success ? 'Сборка успешна' : 'Ошибка сборки'}</b>
        <span>код {$lastCompile.exit_code}</span>
        {#if $lastCompile.output_amx}<code>{$lastCompile.output_amx}</code>{/if}
      </div>
    {/if}

    <!-- ===================================================================== -->
    <!-- VISUAL COMPILER DIAGNOSTICS                                         -->
    <!-- ===================================================================== -->

    {#if $lastCompile && $lastCompile.diagnostics.length > 0}
      <div class="diagnostics">
        <div class="diagnostics-head">
          <span>Диагностики компилятора</span>
          <b>{$lastCompile.diagnostics.length}</b>
        </div>

        {#each $lastCompile.diagnostics as diagnostic, index}
          <button
            type="button"
            class="diagnostic-row"
            disabled={!diagnostic.graph_id || !diagnostic.node_id}
            title={
              diagnostic.graph_id && diagnostic.node_id
                ? 'Перейти к проблемной Visual Node'
                : diagnostic.message
            }
            onclick={() => openVisualDiagnostic(diagnostic)}
          >
            <span
              class="severity"
              class:error={diagnostic.severity === 'error'}
              class:warning={diagnostic.severity === 'warning'}
              class:information={diagnostic.severity === 'information'}
              class:hint={diagnostic.severity === 'hint'}
            >
              {diagnostic.severity}
            </span>

            <span class="diagnostic-message">
              {diagnostic.message}
            </span>

            <code>
              {diagnostic.node_id ?? diagnostic.code}
            </code>
          </button>
        {/each}
      </div>
    {/if}

    {#if $lastOptimizationReport}
      <section class="optimization">
        <div class="optimization-head">
          <div>
            <b>Rust Optimization Pipeline</b>
            <small>Результаты фактического прохода IR Optimizer</small>
          </div>
          <span class="optimization-status">ANALYZED</span>
        </div>
        <div class="optimization-grid">
          <div class="optimization-metric"><span>Folded expressions</span><b>{$lastOptimizationReport.foldedExpressions}</b></div>
          <div class="optimization-metric"><span>Common subexpressions</span><b>{$lastOptimizationReport.eliminatedCommonSubexpressions}</b></div>
          <div class="optimization-metric"><span>Eliminated blocks</span><b>{$lastOptimizationReport.eliminatedBlocks}</b></div>
          <div class="optimization-metric"><span>Eliminated expressions</span><b>{$lastOptimizationReport.eliminatedExpressions}</b></div>
          <div class="optimization-metric"><span>Live expressions</span><b>{$lastOptimizationReport.liveExpressions}</b></div>
          <div class="optimization-metric"><span>Simplified branches</span><b>{$lastOptimizationReport.simplifiedBranches}</b></div>
          <div class="optimization-metric"><span>Removed execution edges</span><b>{$lastOptimizationReport.removedExecutionEdges}</b></div>
          <div class="optimization-metric"><span>Preserved data edges</span><b>{$lastOptimizationReport.preservedDataEdges}</b></div>
          <div class="optimization-metric"><span>Side-effect expressions</span><b>{$lastOptimizationReport.preservedSideEffectExpressions}</b></div>
          <div class="optimization-metric"><span>Graphs processed</span><b>{$lastOptimizationReport.graphsProcessed}</b></div>
          <div class="optimization-metric"><span>Optimization iterations</span><b>{$lastOptimizationReport.iterations}</b></div>
        </div>
        <div class="optimization-passes">
          <div class="optimization-passes-head">
            <b>Pass Manager</b>
            <span>{$lastOptimizationReport.passes.length} phases</span>
          </div>
          {#each $lastOptimizationReport.passes as pass (pass.name)}
            <div class="optimization-pass">
              <code>{pass.name}</code>
              <span>{pass.graphsProcessed} graphs</span>
              <span>{pass.iterations} iterations</span>
              <span class="pass-positive">+{pass.optimizedItems}</span>
              <span class="pass-removed">−{pass.removedItems}</span>
              <span>{pass.preservedItems} preserved</span>
            </div>
          {/each}
        </div>
        <div class="optimization-decisions">
          <div class="optimization-passes-head">
            <b>Optimization Decisions</b>
            <span>{$lastOptimizationReport.decisions.length} records</span>
          </div>
          {#if $lastOptimizationReport.decisions.length === 0}
            <p class="optimization-empty">Для этого графа нет изменений, требующих объяснения.</p>
          {:else}
            {#each $lastOptimizationReport.decisions as decision, index (decision.graphId + decision.nodeId + decision.action + (decision.pinId ?? index))}
              <button
                type="button"
                class="optimization-decision"
                onclick={() => openVisualDiagnostic({
                  severity: 'information',
                  source: 'visual',
                  code: 'VISUAL_OPTIMIZATION_DECISION',
                  message: decision.reason,
                  graph_id: decision.graphId,
                  node_id: decision.nodeId
                })}
                title="Перейти к исходному Blueprint Node"
              >
                <span class="decision-action">{decision.action}</span>
                <span class="decision-description">{decision.reason}</span>
                <code>{decision.graphId} / {decision.nodeId}{decision.pinId ? ' · ' + decision.pinId : ''}</code>
              </button>
            {/each}
          {/if}
        </div>
      </section>
    {/if}

    <!-- Консоль компиляции -->
    <div class="console">
      <div class="console-head">
        <span>Консоль компиляции</span>
        <button class="btn sm" onclick={clearLog}><Trash2 size={13} /> Очистить</button>
      </div>
      <pre class="log">{$compileLog || 'Лог компиляции…'}</pre>
    </div>

    <!-- Найденные includes -->
    <div class="incs">
      <div class="section-head">
        <span>Найденные includes <b>{uniqueFiles.length}</b></span>
        <button class="btn sm" onclick={() => refreshIncludes()}><Package size={13} /> Обновить</button>
      </div>
      {#if uniqueFiles.length === 0}
        <div class="empty">Нажми Index — просканировать pawno/include</div>
      {:else}
        <div class="inc-list">
          {#each uniqueFiles as f}
            <div class="inc">
              <b>{f.name}</b>
              <span>{f.natives.length} natives · {f.defines.length} defines · {f.includes.length} #include</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</PanelShell>

<style>
  .btn {
    display: flex; align-items: center; gap: 6px;
    padding: 8px 13px; border-radius: var(--radius);
    border: 1px solid var(--border); background: var(--bg-elevated);
    font-size: 12.5px; font-weight: 500;
  }
  .btn:hover { background: var(--bg-hover); transform: translateY(-1px); }
  .btn.primary {
    background: var(--gradient-accent); border-color: transparent; color: #14100c; font-weight: 600;
    box-shadow: 0 4px 14px var(--accent-glow);
  }
  .btn.primary:hover { filter: brightness(1.08); }
  .btn:disabled { opacity: 0.45; pointer-events: none; }
  .btn.sm { padding: 4px 9px; font-size: 11.5px; }

  .warn {
    display: flex; align-items: center; gap: 9px;
    padding: 10px 14px; border-radius: var(--radius);
    background: rgba(229, 72, 77, 0.08); border: 1px solid rgba(229, 72, 77, 0.25);
    color: #ffb4b0; font-size: 12.5px;
  }
  .warn :global(svg) { flex-shrink: 0; }

  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; }
  .card {
    padding: 12px 14px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    transition: border-color 0.15s ease;
  }
  .card:hover { border-color: var(--border); }
  .c-head {
    display: flex; align-items: center; gap: 6px;
    font-size: 10.5px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted); margin-bottom: 5px;
  }
  .card b { display: block; font-size: 13.5px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .card small { font-size: 11px; color: var(--text-muted); }

  .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: end; }
  label { flex: 1; min-width: 220px; display: flex; flex-direction: column; gap: 5px; }
  label span { font-size: 10.5px; font-weight: 700; text-transform: uppercase; letter-spacing: 0.5px; color: var(--text-muted); }
  input { padding: 9px 12px; font-size: 12.5px; }

  .result {
    display: flex; align-items: center; gap: 9px;
    padding: 10px 14px; border-radius: var(--radius);
    background: rgba(229, 72, 77, 0.08); border: 1px solid rgba(229, 72, 77, 0.25);
    color: #ffb4b0; font-size: 12.5px;
  }
  .result.ok { background: rgba(61, 214, 140, 0.08); border-color: rgba(61, 214, 140, 0.25); color: #8dffb0; }
  .result b { font-weight: 600; }
  .result span { opacity: 0.75; }
  .result code {
    margin-left: auto; font-size: 11px; padding: 2px 8px;
    background: var(--bg-input); border: 1px solid var(--border-soft); border-radius: 5px;
    color: var(--text-dim); max-width: 45%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  }

  .console {
    display: flex; flex-direction: column;
    background: #0a0c10; border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg); overflow: hidden;
  }
  .console-head {
    display: flex; align-items: center; justify-content: space-between;
    padding: 8px 12px; font-size: 11px; font-weight: 600;
    color: var(--text-muted); border-bottom: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }
  .log {
    min-height: 120px; max-height: 220px; margin: 0; padding: 12px 14px;
    font-family: Consolas, 'Courier New', monospace; font-size: 12px;
    color: #b0b6c0; white-space: pre-wrap; overflow: auto; user-select: text;
  }

  .optimization {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 14px;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    background: var(--bg-panel);
  }
  .optimization-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .optimization-head > div { display: flex; flex-direction: column; gap: 3px; }
  .optimization-head b { font-size: 12px; font-weight: 700; }
  .optimization-head small { color: var(--text-muted); font-size: 10.5px; }
  .optimization-status {
    padding: 4px 7px;
    border: 1px solid rgba(61, 214, 140, 0.25);
    border-radius: 5px;
    color: #8dffb0;
    font-size: 9px;
    font-weight: 800;
    letter-spacing: 0.7px;
  }
  .optimization-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(145px, 1fr));
    gap: 8px;
  }
  .optimization-metric {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
    padding: 10px 11px;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    background: var(--bg);
  }
  .optimization-metric span {
    overflow: hidden;
    color: var(--text-muted);
    font-size: 10px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .optimization-metric b {
    color: var(--text);
    font-size: 18px;
    font-variant-numeric: tabular-nums;
    line-height: 1.1;
  }
  .optimization-passes {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding-top: 10px;
    border-top: 1px solid var(--border-soft);
  }
  .optimization-passes-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    color: var(--text-muted);
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.45px;
  }
  .optimization-passes-head b { color: var(--text); }
  .optimization-pass {
    display: grid;
    grid-template-columns: minmax(150px, 1.5fr) repeat(5, minmax(64px, auto));
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 8px 9px;
    border: 1px solid var(--border-soft);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text-muted);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
  }
  .optimization-pass code {
    overflow: hidden;
    color: var(--text);
    font-size: 10px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .optimization-pass .pass-positive { color: #8dffb0; }
  .optimization-pass .pass-removed { color: #ffb4b0; }
  .optimization-decisions {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding-top: 10px;
    border-top: 1px solid var(--border-soft);
  }
  .optimization-decision {
    display: grid;
    grid-template-columns: minmax(110px, auto) minmax(0, 1fr);
    gap: 5px 10px;
    width: 100%;
    padding: 9px 10px;
    border: 1px solid var(--border-soft);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .optimization-decision:hover { border-color: var(--accent); background: var(--bg-hover); }
  .decision-action {
    color: var(--accent);
    font-size: 10px;
    font-weight: 800;
    text-transform: uppercase;
  }
  .decision-description { min-width: 0; color: var(--text); font-size: 11px; }
  .optimization-decision code {
    grid-column: 1 / -1;
    color: var(--text-muted);
    font-size: 9px;
  }
  .optimization-empty { margin: 0; color: var(--text-muted); font-size: 11px; }
  @media (max-width: 760px) {
    .optimization-pass {
      grid-template-columns: minmax(130px, 1fr) repeat(2, minmax(65px, auto));
    }
  }

  .incs { display: flex; flex-direction: column; gap: 10px; }
  .section-head {
    display: flex; align-items: center; justify-content: space-between;
    font-size: 11px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.5px; color: var(--text-muted);
  }
  .section-head b { color: var(--accent); }
  .inc-list { display: grid; grid-template-columns: repeat(auto-fill, minmax(210px, 1fr)); gap: 8px; }
  .inc {
    padding: 10px 13px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius); display: flex; flex-direction: column; gap: 3px;
    transition: border-color 0.14s ease, transform 0.14s ease;
  }
  .inc:hover { border-color: rgba(255, 122, 47, 0.35); transform: translateY(-1px); }
  .inc b { font-size: 12.5px; font-family: Consolas, monospace; }
  .inc span { font-size: 10.5px; color: var(--text-muted); }
  .empty { font-size: 12.5px; color: var(--text-muted); padding: 6px 0; }

  /* ========================================================================
    VISUAL COMPILER DIAGNOSTICS
    ======================================================================== */

  .diagnostics {
    display: flex;
    flex-direction: column;
    gap: 5px;

    max-height: 240px;
    overflow: auto;

    padding: 10px;

    background: var(--bg-panel);
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
  }

  .diagnostics-head {
    display: flex;
    align-items: center;
    justify-content: space-between;

    margin-bottom: 5px;

    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.5px;

    color: var(--text-muted);
  }

  .diagnostics-head b {
    color: var(--accent);
  }

  .diagnostic-row {
    display: flex;
    align-items: center;
    gap: 9px;

    width: 100%;
    min-width: 0;

    padding: 8px 9px;

    border: 1px solid var(--border-soft);
    border-radius: 6px;

    background: var(--bg);
    color: var(--text);

    text-align: left;
    cursor: pointer;

    transition:
      background 0.14s ease,
      border-color 0.14s ease;
  }

  .diagnostic-row:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--accent);
  }

  .diagnostic-row:disabled {
    cursor: default;
    opacity: 0.65;
  }

  .diagnostic-row .severity {
    flex-shrink: 0;

    min-width: 62px;

    font-size: 10px;
    font-weight: 700;
    text-transform: uppercase;
  }

  .diagnostic-row .severity.error {
    color: #ff7777;
  }

  .diagnostic-row .severity.warning {
    color: #e8b44d;
  }

  .diagnostic-row .severity.information {
    color: #75b8ff;
  }

  .diagnostic-row .severity.hint {
    color: #9a9eaa;
  }

  .diagnostic-message {
    flex: 1;
    min-width: 0;

    overflow: hidden;
    text-overflow: ellipsis;

    font-size: 12px;
  }

  .diagnostic-row code {
    flex-shrink: 0;

    max-width: 170px;

    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    padding: 3px 6px;

    border: 1px solid var(--border-soft);
    border-radius: 4px;

    color: var(--text-dim);
    font-size: 10px;
  }

</style>