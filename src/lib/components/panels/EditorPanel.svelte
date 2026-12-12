<script lang="ts">
  import {
    editorMode,
    type EditorMode
  } from '$lib/stores/app';

  import {
    readExternalVisualProject,
    writeExternalVisualProject,
    generatePawnWithSourceMap
  } from '$lib/visual/api';

  import PawnEditorPanel from '$lib/components/panels/PawnEditorPanel.svelte';
  import {
    project,
    toJSON,
    loadProject
  } from '$lib/visual/store';
  import { projectInfo, saveProjectFiles, saveStatus } from '$lib/stores/project';
  import { onMount } from 'svelte';
  import type {
    VisualProject,
    PawnGeneratedSource
  } from '$lib/visual/types';
  import NodeGraph from '$lib/visual/NodeGraph.svelte';
  import GraphSidebar from '$lib/visual/GraphSidebar.svelte';
  import DetailsPanel from '$lib/visual/DetailsPanel.svelte';
  import GraphTabs from '$lib/visual/GraphTabs.svelte';
  import FileCode from '@lucide/svelte/icons/file-code';
  import X from '@lucide/svelte/icons/x';
  import Plus from '@lucide/svelte/icons/plus';
  import Blocks from '@lucide/svelte/icons/blocks';
  import Code2 from '@lucide/svelte/icons/code-2';
  import Save from '@lucide/svelte/icons/save';
  import FolderOpen from '@lucide/svelte/icons/folder-open';

  let mode = $state<EditorMode>('code');
  editorMode.subscribe((value) => {
    mode = value;
  });

  // ==========================================================================
  // RUST VISUAL CODE GENERATION
  // ==========================================================================

  let generatedCode = $state('');

  let generatedSource = $state<PawnGeneratedSource | null>(null);

  let generationError = $state('');

  let generationStatus = $state<
    'idle' | 'generating' | 'ready' | 'error'
  >('idle');

  /**
   * Revision защищает Editor от устаревших ответов Rust.
   *
   * Например:
   * 1. Пользователь изменил Node.
   * 2. Отправился Rust Codegen Request №1.
   * 3. Пользователь сразу изменил другой Node.
   * 4. Отправился Request №2.
   * 5. Request №1 завершился позже Request №2.
   *
   * Старый результат №1 не должен перезаписать новый №2.
   */
  let generationRevision = 0;

  /**
   * Генерирует актуальный Pawn Source.
   *
   * Используется debounce, чтобы не запускать Rust Codegen
   * при каждом промежуточном изменении Visual Graph.
   */
  $effect(() => {
    const snapshot = JSON.parse(
      JSON.stringify($project)
    ) as VisualProject;

    const revision = ++generationRevision;

    generationStatus = 'generating';
    generationError = '';

    const timeout = setTimeout(() => {
      void generatePawnWithSourceMap(snapshot)
        .then((result) => {
          if (revision !== generationRevision) {
            return;
          }

          generatedSource = result;

          generatedCode = result.code;

          generationStatus = 'ready';

          generationError = '';
        })
        .catch((error: unknown) => {
          if (revision !== generationRevision) {
            return;
          }

          generatedSource = null;

          generatedCode = '';

          generationStatus = 'error';

          generationError =
            error instanceof Error
              ? error.message
              : String(error);
        });
    }, 120);

    return () => {
      clearTimeout(timeout);

      // Отменяем право старого запроса изменять состояние.
      if (generationRevision === revision) {
        generationRevision += 1;
      }
    };
  });

  const codeLines = $derived(
    generatedCode.split('\n')
  );

  type Tok = { text: string; cls: string };
  function tokenize(line: string): Tok[] {
    if (line.trimStart().startsWith('//')) return [{ text: line, cls: 'cmt' }];
    const tokens: Tok[] = [];
    const re = /(\/\/.*$)|("(?:\\.|[^"\\])*")|\b(new|public|stock|return|forward|if|else|true|false|bool|Float)\b|\b(\d+\.?\d*)\b|([{}();,\[\]])|\s+|([^\s"\/]+)/g;
    let m: RegExpExecArray | null;
    while ((m = re.exec(line))) {
      const text = m[0];
      let cls = 'plain';
      if (m[1]) cls = 'cmt';
      else if (m[2]) cls = 'str';
      else if (m[3]) cls = 'kw';
      else if (m[4]) cls = 'num';
      else if (m[5]) cls = 'punct';
      else if (m[6] && /:$/.test(text)) cls = 'tag';
      else if (/^\s+$/.test(text)) cls = 'plain';
      tokens.push({ text, cls });
    }
    return tokens.length ? tokens : [{ text: line, cls: 'plain' }];
  }

  async function saveVisual() {
    try {
      if ($projectInfo) {
        await saveProjectFiles();
        saveMsg = $saveStatus || 'Сохранено в проект';
      } else {
        const saved = await writeExternalVisualProject(
          $project,
          `${$project.name || 'graph'}.json`
        );

        if (!saved) return;

        saveMsg = 'Сохранено';
      }

      setTimeout(() => (saveMsg = ''), 2000);
    } catch (error) {
      console.error(error);

      saveMsg = `Ошибка: ${error}`;

      setTimeout(() => (saveMsg = ''), 2500);
    }
  }

  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        // Pawn Editor самостоятельно обрабатывает Ctrl+S.
        // Не позволяем Visual Graph перезаписать Pawn-файл.
        if (mode === 'pawn') {
          return;
        }

        e.preventDefault();
        saveVisual();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  async function openVisual() {
    try {
      const data = await readExternalVisualProject();

      if (data === null) {
        return;
      }

      loadProject(data);

      saveMsg = 'Загружено';

      setTimeout(() => (saveMsg = ''), 2000);
    } catch (error) {
      console.error(error);

      saveMsg = 'Ошибка загрузки';

      setTimeout(() => (saveMsg = ''), 2500);
    }
  }
</script>

<div class="panel">
  <div class="tabs">
    <button class="tab" class:active={mode === 'code'}>
      <FileCode size={13} strokeWidth={1.75} />
      <span>main.pwn</span>
      <span class="badge">gen</span>
    </button>
    <button class="add-tab" title="Новый файл"><Plus size={14} strokeWidth={1.75} /></button>

    <div class="tabs-spacer"></div>

    {#if mode === 'visual'}
      <button class="tool" onclick={openVisual} title="Открыть JSON">
        <FolderOpen size={14} strokeWidth={1.75} />
      </button>
      <button class="tool" onclick={saveVisual} title="Сохранить JSON через Tauri">
        <Save size={14} strokeWidth={1.75} />
      </button>
      {#if saveMsg}<span class="msg">{saveMsg}</span>{/if}
    {/if}

    <div class="mode-switch">
      <button
        class:active={mode === 'code'}
        onclick={() => editorMode.set('code')}
        title="Просмотр сгенерированного Pawn-кода"
      >
        <Code2 size={14} strokeWidth={1.9} />
        <span>Генерация</span>
      </button>

      <button
        class:active={mode === 'pawn'}
        onclick={() => editorMode.set('pawn')}
        title="Редактирование .pwn и .inc"
      >
        <FileCode size={14} strokeWidth={1.9} />
        <span>Pawn Editor</span>
      </button>

      <button
        class:active={mode === 'visual'}
        onclick={() => editorMode.set('visual')}
      >
        <Blocks size={14} strokeWidth={1.9} />
        <span>Визуал</span>
      </button>
    </div>
  </div>

  {#if mode === 'pawn'}
    <PawnEditorPanel />
  {:else if mode === 'code'}

    {#if generationError}
      <div class="code-error" role="alert">
        <strong>Rust Visual Compiler:</strong>
        {generationError}
      </div>
    {:else if generationStatus === 'generating'}
      <div class="code-status" aria-live="polite">
        Rust Visual Compiler: генерация Pawn Source...
      </div>
    {/if}

    <div class="editor">
      <div class="gutter">
        {#each codeLines as _, i}
          <div class="ln">{i + 1}</div>
        {/each}
      </div>

      <div class="code" role="textbox" aria-readonly="true" tabindex="0">
        {#each codeLines as line, i}
          <div class="code-line">
            {#each tokenize(line) as tok}
              <span class={tok.cls}>{tok.text}</span>
            {/each}

            {#if line.length === 0}
              &nbsp;
            {/if}
          </div>
        {/each}
      </div>
    </div>

    <div class="code-note">
      Код генерируется Rust Visual Compiler.

      SourceMap:
      {generatedSource?.sourceMap.length ?? 0}
      диапазонов.

      Переключись в Визуал, чтобы менять логику.
    </div>
      <div class="gutter">
        {#each codeLines as _, i}
          <div class="ln">{i + 1}</div>
        {/each}
      </div>
      <div class="code" role="textbox" aria-readonly="true" tabindex="0">
        {#each codeLines as line, i}
          <div class="code-line">
            {#each tokenize(line) as tok}<span class={tok.cls}>{tok.text}</span>{/each}{#if line.length === 0}&nbsp;{/if}
          </div>
        {/each}
      </div>
    </div>
    <div class="code-note">Код генерируется из визуального графа · stock/public по правилам Pawn · переключись в Визуал чтобы менять логику</div>
  {:else}
    <GraphTabs />
    <div class="visual-root">
      <DetailsPanel />
      <div class="visual-main">
        <NodeGraph />
      </div>
      <GraphSidebar />
    </div>
  {/if}
</div>

<style>
  .panel {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 6px 10px 0;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .tab {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 7px 12px 8px;
    font-size: 12.5px;
    color: var(--text-dim);
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    border: 1px solid transparent;
    border-bottom: none;
    position: relative;
    top: 1px;
  }
  .tab.active {
    color: var(--text);
    background: var(--bg);
    border-color: var(--border);
  }
  .badge {
    font-size: 9px;
    font-weight: 700;
    text-transform: uppercase;
    padding: 1px 5px;
    border-radius: 3px;
    background: var(--accent-soft);
    color: var(--accent);
  }
  .add-tab {
    padding: 6px 8px;
    color: var(--text-muted);
    border-radius: var(--radius-sm);
  }
  .tabs-spacer { flex: 1; }
  .tool {
    width: 30px;
    height: 28px;
    display: grid;
    place-items: center;
    border-radius: 6px;
    color: var(--text-dim);
    margin-right: 4px;
  }
  .tool:hover { background: var(--bg-elevated); color: var(--text); }
  .msg { font-size: 11px; color: var(--success); margin-right: 8px; }
  .mode-switch {
    display: flex;
    gap: 2px;
    padding: 3px;
    margin-bottom: 5px;
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .mode-switch button {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 11px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-dim);
  }
  .mode-switch button:hover { color: var(--text); }
  .mode-switch button.active {
    background: var(--accent);
    color: #0c0e12;
    box-shadow: 0 0 10px var(--accent-glow);
  }

  .editor {
    flex: 1;
    display: flex;
    overflow: auto;
    font-family: 'Cascadia Code', 'Fira Code', 'Consolas', monospace;
    font-size: 13px;
    line-height: 1.55;
    background: var(--bg);
    user-select: text;
    -webkit-user-select: text;
  }
  .gutter {
    width: 48px;
    flex-shrink: 0;
    padding: 14px 0;
    text-align: right;
    color: var(--text-muted);
    background: var(--bg-panel);
    border-right: 1px solid var(--border-soft);
  }
  .ln { padding: 0 12px 0 8px; }
  .code {
    flex: 1;
    margin: 0;
    padding: 14px 18px;
    overflow: auto;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    font-family: inherit;
    font-size: inherit;
    line-height: inherit;
    color: var(--text);
  }
  .code-line {
    min-height: 1.55em;
    white-space: pre;
  }
  .code :global(.cmt) { color: #6a9955; }
  .code :global(.kw) { color: #c586c0; }
  .code :global(.str) { color: #ce9178; }
  .code :global(.num) { color: #b5cea8; }
  .code :global(.punct) { color: #8b929e; }
  .code :global(.tag) { color: #4ec9b0; }
  .code :global(.plain) { color: #d4d4d4; }
  .code-note {
    padding: 6px 14px;
    font-size: 11px;
    color: var(--text-muted);
    background: var(--bg-panel);
    border-top: 1px solid var(--border);
  }

  .code-status {
    padding: 7px 14px;
    font-size: 11px;
    color: var(--text-dim);
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border-soft);
  }

  .code-error {
    padding: 9px 14px;
    font-size: 11.5px;
    line-height: 1.5;
    color: #ff8585;
    background: rgba(255, 70, 70, 0.08);
    border-bottom: 1px solid var(--border-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .visual-root {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .visual-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
</style>
