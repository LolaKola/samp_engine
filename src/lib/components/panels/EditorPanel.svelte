<script lang="ts">
  import {
    editorMode,
    type EditorMode
  } from '$lib/stores/app';

  // Visual Feature — Application API.
  import {
    readExternalVisualProject,
    writeExternalVisualProject,
    generatePawnWithSourceMap
  } from '$lib/features/visual';

  // Visual Feature — Domain Contracts.
  import type {
    VisualProject,
    PawnGeneratedSource
  } from '$lib/features/visual';

  import PawnEditorPanel from '$lib/components/panels/PawnEditorPanel.svelte';

  import {
    project,
    loadProject
  } from '$lib/visual/store';

  import {
    projectInfo,
    saveProjectFiles,
    saveStatus
  } from '$lib/stores/project';

  import { onMount } from 'svelte';
  import NodeGraph from '$lib/visual/NodeGraph.svelte';
  import GraphSidebar from '$lib/visual/GraphSidebar.svelte';
  import DetailsPanel from '$lib/visual/DetailsPanel.svelte';
  import GraphTabs from '$lib/visual/GraphTabs.svelte';
  // ==========================================================================
  // WORKSPACE VISUAL DOCKS
  // ==========================================================================

  import {
      workspaceLayoutState,
      persistWorkspaceLayout,

      setVisualDetailsWidth,
      setVisualGraphSidebarWidth,

      toggleVisualDetailsVisible,
      toggleVisualGraphSidebarVisible
  } from '$lib/stores/workspace-layout.svelte';

  // Управление боковыми Visual Dock.
  import PanelLeftClose from '@lucide/svelte/icons/panel-left-close';
  import PanelLeftOpen from '@lucide/svelte/icons/panel-left-open';
  import PanelRightClose from '@lucide/svelte/icons/panel-right-close';
  import PanelRightOpen from '@lucide/svelte/icons/panel-right-open';
  import FileCode from '@lucide/svelte/icons/file-code';
  import X from '@lucide/svelte/icons/x';
  import Plus from '@lucide/svelte/icons/plus';
  import Blocks from '@lucide/svelte/icons/blocks';
  import Code2 from '@lucide/svelte/icons/code-2';
  import Save from '@lucide/svelte/icons/save';
  import FolderOpen from '@lucide/svelte/icons/folder-open';

  let mode = $state<EditorMode>('code');
  // Сообщение о сохранении / загрузке Visual Graph.
  let saveMsg = $state('');
  editorMode.subscribe((value) => {
    mode = value;
  });

  // ==========================================================================
  // VISUAL WORKSPACE DOCKS
  // ==========================================================================

  type VisualDockResizePanel = 'details' | 'graph-sidebar';

  type VisualDockResizeState = {
      panel: VisualDockResizePanel;
      startX: number;
      startWidth: number;
  };

  let visualDockResize = $state<VisualDockResizeState | null>(null);

  // Размеры боковых панелей.
  let visualDetailsWidth = $derived(
      workspaceLayoutState.visualDetailsWidth
  );

  let visualGraphSidebarWidth = $derived(
      workspaceLayoutState.visualGraphSidebarWidth
  );

  // Состояние видимости.
  let visualDetailsVisible = $derived(
      workspaceLayoutState.visualDetailsVisible
  );

  let visualGraphSidebarVisible = $derived(
      workspaceLayoutState.visualGraphSidebarVisible
  );

  /**
   * Начинает изменение размера одной из боковых панелей.
   *
   * Details находится слева от графа.
   * Graph Sidebar находится справа от графа.
   */
  function startVisualDockResize(
      event: PointerEvent,
      panel: VisualDockResizePanel
  ): void {
      if (event.button !== 0) {
          return;
      }

      event.preventDefault();

      const target = event.currentTarget;

      if (target instanceof HTMLElement) {
          target.setPointerCapture(event.pointerId);
      }

      const startWidth = panel === 'details'
          ? visualDetailsWidth
          : visualGraphSidebarWidth;

      visualDockResize = {
          panel,
          startX: event.clientX,
          startWidth
      };
  }

  /**
   * Обновляет ширину Visual Dock во время перетаскивания.
   *
   * Для правой панели направление изменения инвертировано:
   * перемещение ручки влево увеличивает ширину правой панели.
   */
  function handleVisualDockPointerMove(event: PointerEvent): void {
      const operation = visualDockResize;

      if (!operation) {
          return;
      }

      const delta = event.clientX - operation.startX;

      if (operation.panel === 'details') {
          setVisualDetailsWidth(
              operation.startWidth + delta,
              false
          );

          return;
      }

      setVisualGraphSidebarWidth(
          operation.startWidth - delta,
          false
      );
  }

  /**
   * Сохраняет итоговый размер после отпускания мыши.
   */
  function finishVisualDockResize(): void {
      if (!visualDockResize) {
          return;
      }

      visualDockResize = null;

      persistWorkspaceLayout();
  }

  /**
   * Поддержка изменения ширины клавиатурой.
   */
  function handleVisualDockResizeKeydown(
      event: KeyboardEvent,
      panel: VisualDockResizePanel
  ): void {
      const step = event.shiftKey ? 40 : 12;

      if (
          event.key !== 'ArrowLeft' &&
          event.key !== 'ArrowRight'
      ) {
          return;
      }

      event.preventDefault();

      const direction = event.key === 'ArrowRight' ? 1 : -1;

      if (panel === 'details') {
          setVisualDetailsWidth(
              visualDetailsWidth + direction * step
          );

          return;
      }

      setVisualGraphSidebarWidth(
          visualGraphSidebarWidth - direction * step
      );
  }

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

<svelte:window
    onpointermove={handleVisualDockPointerMove}
    onpointerup={finishVisualDockResize}
    onpointercancel={finishVisualDockResize}
/>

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

  {:else}

    <GraphTabs />

      <div class="visual-root">
          <!-- ============================================================= -->
          <!-- LEFT DOCK: DETAILS                                            -->
          <!-- ============================================================= -->

          {#if visualDetailsVisible}
              <section
                  class="visual-dock details-dock"
                  style={`width: ${visualDetailsWidth}px`}
                  aria-label="Панель свойств"
              >
                  <header class="visual-dock-header">
                      <div class="visual-dock-title">
                          <span class="dock-title-indicator"></span>

                          <span>Детали</span>
                      </div>

                      <button
                          type="button"
                          class="visual-dock-action"
                          title="Скрыть панель деталей"
                          aria-label="Скрыть панель деталей"
                          onclick={toggleVisualDetailsVisible}
                      >
                          <PanelLeftClose size={14} strokeWidth={1.8} />
                      </button>
                  </header>

                  <div class="visual-dock-content">
                      <DetailsPanel />
                  </div>
              </section>

              <!-- Ручка изменения ширины Details Panel. -->
              <button
                  type="button"
                  class="visual-resizer"
                  role="separator"
                  aria-label="Изменить ширину панели деталей"
                  aria-orientation="vertical"
                  aria-valuemin={180}
                  aria-valuemax={460}
                  aria-valuenow={Math.round(visualDetailsWidth)}
                  tabindex="0"
                  onpointerdown={(event) =>
                      startVisualDockResize(event, 'details')}
                  onkeydown={(event) =>
                      handleVisualDockResizeKeydown(event, 'details')}
              ></button>
          {:else}
              <!-- Кнопка возвращения Details Panel. -->
              <button
                  type="button"
                  class="visual-panel-restore"
                  title="Показать панель деталей"
                  aria-label="Показать панель деталей"
                  onclick={toggleVisualDetailsVisible}
              >
                  <PanelLeftOpen size={16} strokeWidth={1.8} />
              </button>
          {/if}

          <!-- ============================================================= -->
          <!-- CENTER: NODE GRAPH                                            -->
          <!-- ============================================================= -->

          <div class="visual-main">
              <NodeGraph />
          </div>

          <!-- ============================================================= -->
          <!-- RIGHT DOCK: GRAPH SIDEBAR                                     -->
          <!-- ============================================================= -->

          {#if visualGraphSidebarVisible}
              <!-- Ручка изменения ширины Graph Sidebar. -->
              <button
                  type="button"
                  class="visual-resizer"
                  role="separator"
                  aria-label="Изменить ширину панели графов"
                  aria-orientation="vertical"
                  aria-valuemin={180}
                  aria-valuemax={460}
                  aria-valuenow={Math.round(visualGraphSidebarWidth)}
                  tabindex="0"
                  onpointerdown={(event) =>
                      startVisualDockResize(event, 'graph-sidebar')}
                  onkeydown={(event) =>
                      handleVisualDockResizeKeydown(event, 'graph-sidebar')}
              ></button>

              <section
                  class="visual-dock graph-sidebar-dock"
                  style={`width: ${visualGraphSidebarWidth}px`}
                  aria-label="Графы, функции и переменные"
              >
                  <header class="visual-dock-header">
                      <div class="visual-dock-title">
                          <span class="dock-title-indicator"></span>

                          <span>Графы и переменные</span>
                      </div>

                      <button
                          type="button"
                          class="visual-dock-action"
                          title="Скрыть панель графов"
                          aria-label="Скрыть панель графов"
                          onclick={toggleVisualGraphSidebarVisible}
                      >
                          <PanelRightClose size={14} strokeWidth={1.8} />
                      </button>
                  </header>

                  <div class="visual-dock-content">
                      <GraphSidebar />
                  </div>
              </section>
          {:else}
              <!-- Кнопка возвращения Graph Sidebar. -->
              <button
                  type="button"
                  class="visual-panel-restore"
                  title="Показать панель графов"
                  aria-label="Показать панель графов"
                  onclick={toggleVisualGraphSidebarVisible}
              >
                  <PanelRightOpen size={16} strokeWidth={1.8} />
              </button>
          {/if}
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

  /* ==========================================================================
    VISUAL ROOT
    ========================================================================== */

  .visual-root {
      display: flex;
      flex: 1 1 0;

      width: 100%;
      min-width: 0;
      min-height: 0;

      overflow: hidden;

      background: var(--bg);
  }

  /* ==========================================================================
    VISUAL DOCK PANELS
    ========================================================================== */

  .visual-dock {
      display: flex;
      flex-direction: column;

      flex: 0 0 auto;

      min-width: 180px;
      max-width: min(45vw, 460px);
      min-height: 0;

      overflow: hidden;

      background: var(--bg-panel);
  }

  .details-dock {
      border-right: 1px solid var(--border);
  }

  .graph-sidebar-dock {
      border-left: 1px solid var(--border);
  }

  /* ==========================================================================
    DOCK HEADER
    ========================================================================== */

  .visual-dock-header {
      display: flex;
      align-items: center;
      justify-content: space-between;

      flex: 0 0 36px;

      width: 100%;
      min-width: 0;
      height: 36px;

      padding: 0 9px 0 12px;

      background: var(--bg-panel);

      border-bottom: 1px solid var(--border-soft);
  }

  .visual-dock-title {
      display: flex;
      align-items: center;

      gap: 8px;

      min-width: 0;

      overflow: hidden;

      color: var(--text-muted);

      font-size: 10px;
      font-weight: 750;

      letter-spacing: 0.55px;
      text-transform: uppercase;

      white-space: nowrap;
  }

  .dock-title-indicator {
      width: 6px;
      height: 6px;

      flex-shrink: 0;

      background: var(--accent);

      border-radius: 50%;

      box-shadow: 0 0 8px var(--accent-glow);
  }

  .visual-dock-action {
      display: grid;
      place-items: center;

      flex: 0 0 25px;

      width: 25px;
      height: 25px;

      color: var(--text-muted);

      background: transparent;

      border: 1px solid transparent;
      border-radius: 5px;

      transition:
          color 0.14s ease,
          background 0.14s ease,
          border-color 0.14s ease;
  }

  .visual-dock-action:hover {
      color: var(--text);

      background: var(--bg-hover);

      border-color: var(--border-soft);
  }

  .visual-dock-content {
      display: flex;

      flex: 1 1 0;

      width: 100%;
      min-width: 0;
      min-height: 0;

      overflow: hidden;
  }

  /* ==========================================================================
    VISUAL DOCK RESIZERS
    ========================================================================== */

  .visual-resizer {
      position: relative;

      padding: 0;
      border: 0;
      appearance: none;
      font: inherit;
      
      z-index: 3;

      flex: 0 0 5px;

      width: 5px;
      min-height: 0;

      cursor: col-resize;

      background: transparent;

      touch-action: none;
      user-select: none;
  }

  .visual-resizer::after {
      position: absolute;

      top: 0;
      bottom: 0;
      left: 1px;

      width: 2px;

      content: '';

      background: var(--accent-primary);

      opacity: 0;

      transition: opacity 0.15s ease;
  }

  .visual-resizer:hover::after,
  .visual-resizer:focus-visible::after {
      opacity: 0.8;
  }

  .visual-resizer:focus-visible {
      outline: none;
  }

  /* ==========================================================================
    COLLAPSED PANEL RESTORE BUTTONS
    ========================================================================== */

  .visual-panel-restore {
      display: flex;
      align-items: center;
      justify-content: center;

      flex: 0 0 34px;

      width: 34px;
      min-height: 0;

      color: var(--text-muted);

      background: var(--bg-panel);

      border: 0;
      border-right: 1px solid var(--border-soft);

      transition:
          color 0.14s ease,
          background 0.14s ease;
  }

  .visual-panel-restore:hover {
      color: var(--accent-primary);

      background: var(--bg-hover);
  }

  /* ==========================================================================
    NODE GRAPH CENTER
    ========================================================================== */

  .visual-main {
      display: flex;
      flex-direction: column;

      flex: 1 1 0;

      width: 0;
      min-width: 0;
      min-height: 0;

      overflow: hidden;

      background: var(--bg);
  }
</style>
