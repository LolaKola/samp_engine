<script lang="ts">
    import { goto } from '$app/navigation';
    import { open } from '@tauri-apps/plugin-dialog';

    import Box from '@lucide/svelte/icons/box';
    import FilePlus2 from '@lucide/svelte/icons/file-plus-2';
    import FolderOpen from '@lucide/svelte/icons/folder-open';
    import ChevronRight from '@lucide/svelte/icons/chevron-right';
    import Clock from '@lucide/svelte/icons/clock';
    import ArrowUpDown from '@lucide/svelte/icons/arrow-up-down';
    import Heart from '@lucide/svelte/icons/heart';

    import {
        SAMP_ENGINE_GITHUB_URL,
        SAMP_ENGINE_HELP_URL,
        openSampEngineExternalLink
    } from '$lib/utils/external-links';

    import {
        createProject,
        openProject,
        projectInfo,
        recentProjects,
        projectRecovery,
        sortRecent,
        clearRecent,
        restoreActiveProject,
        forgetLastActiveProject
    } from '$lib/stores/project';

    // Существующий Workspace Store.
    import {
        workspaceLayoutState,
        openWorkspaceTab
    } from '$lib/stores/workspace-layout.svelte';

    // =====================================================================
    // REACTIVE STATE
    // =====================================================================

    let name = $state('MyGamemode');

    let busy = $state(false);

    let error = $state('');

    let sortBy = $state<'date' | 'name'>('date');

    // =====================================================================
    // ENTER WORKSPACE
    // =====================================================================

    /**
     * Открывает Workspace, сохраняя предыдущий сеанс.
     *
     * Если вкладок нет — создаём начальную вкладку Editor.
     * Если вкладки уже сохранены — оставляем их без изменений.
     */
    async function enterWorkspace(): Promise<void> {
        if (workspaceLayoutState.openTabs.length === 0) {
            openWorkspaceTab('editor');
        }

        await goto('/workspace');
    }

    // =====================================================================
    // CREATE PROJECT
    // =====================================================================

    async function onNew(): Promise<void> {
        error = '';

        busy = true;

        try {
            const parent = await open({
                directory: true,
                multiple: false,
                title: 'Куда создать проект?'
            });

            if (!parent || typeof parent !== 'string') {
                return;
            }

            await createProject(
                parent,
                name.trim() || 'MyGamemode'
            );

            await enterWorkspace();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }

    // =====================================================================
    // OPEN PROJECT
    // =====================================================================

    async function onOpen(): Promise<void> {
        error = '';

        busy = true;

        try {
            const root = await open({
                directory: true,
                multiple: false,
                title: 'Папка проекта (samp_engine.project.json)'
            });

            if (!root || typeof root !== 'string') {
                return;
            }

            await openProject(root);

            await enterWorkspace();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }

    // =====================================================================
    // OPEN RECENT PROJECT
    // =====================================================================

    async function openRecent(root: string): Promise<void> {
        error = '';

        busy = true;

        try {
            await openProject(root);

            await enterWorkspace();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }

    // =====================================================================
    // RESTORE LAST PROJECT
    // =====================================================================

    /**
     * Повторная попытка восстановить последний активный проект.
     */
    async function retryLastProject(): Promise<void> {
        error = '';

        busy = true;

        try {
            const info = await restoreActiveProject();

            if (!info) {
                error = $projectRecovery?.message
                    ?? 'Не удалось восстановить последний проект';

                return;
            }

            // Существующие вкладки не сбрасываются.
            await enterWorkspace();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }

    // =====================================================================
    // QUICK START
    // =====================================================================

    /**
     * Запускает Workspace без создания проекта на диске.
     */
    async function onQuickStart(): Promise<void> {
        error = '';
        busy = true;

        try {
            await enterWorkspace();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }

    // =====================================================================
    // RECENT PROJECTS
    // =====================================================================

    function toggleSort(): void {
        sortBy = sortBy === 'date'
            ? 'name'
            : 'date';

        sortRecent(sortBy);
    }

    function fmtDate(ts: number): string {
        const d = new Date(ts);

        return d.toLocaleString();
    }

    /** Открывает страницу проекта или инструкцию по участию в разработке. */
    async function openProjectLink(url: typeof SAMP_ENGINE_GITHUB_URL | typeof SAMP_ENGINE_HELP_URL): Promise<void> {
        try {
            await openSampEngineExternalLink(url);
        } catch (e) {
            error = String(e);
        }
    }
</script>

<div class="start">
  <!-- Фон: сетка (отсылка к Vulkan-вьюпорту) + оранжевое свечение -->
  <div class="bg-grid"></div>
  <div class="bg-glow"></div>

  <div class="content">
    <!-- Левая колонка: hero + действия -->
    <div class="left">
      <header class="hero">
        <div class="logo">S</div>
        <div class="hero-text">
          <h1>Samp Engine</h1>
          <p class="tagline">IDE нового поколения для SA-MP</p>
        </div>
        <span class="ver">v0.1.4 · alpha</span>
      </header>

      <label class="name-field">
        <span>Имя нового проекта</span>
        <input bind:value={name} placeholder="MyGamemode" spellcheck="false" />
      </label>

      <div class="actions">
        <button class="action primary" onclick={onNew} disabled={busy}>
          <div class="icon-box"><FilePlus2 size={18} /></div>
          <span class="text"><b>Новый проект</b><small>Папка + pawno + includes</small></span>
          <ChevronRight size={16} class="chev" />
        </button>
        <button class="action" onclick={onOpen} disabled={busy}>
          <div class="icon-box"><FolderOpen size={18} /></div>
          <span class="text"><b>Открыть проект</b><small>samp_engine.project.json</small></span>
          <ChevronRight size={16} class="chev" />
        </button>
        <button class="action" onclick={onQuickStart} disabled={busy}>
          <div class="icon-box"><Box size={18} /></div>
          <span class="text"><b>Быстрый старт</b><small>Без папки на диске</small></span>
          <ChevronRight size={16} class="chev" />
        </button>
      </div>

      <div class="community-actions" aria-label="Ссылки на проект">
        <button
          type="button"
          class="community-action"
          onclick={() => openProjectLink(SAMP_ENGINE_GITHUB_URL)}
          title="Открыть GitHub репозиторий"
        >
<svg
          class="github-icon"
          width="17"
          height="17"
          viewBox="0 0 24 24"
          fill="currentColor"
          aria-hidden="true"
                >
          <path d="M12 .297a12 12 0 0 0-3.79 23.385c.6.111.82-.261.82-.577v-2.234c-3.338.726-4.043-1.416-4.043-1.416-.546-1.387-1.333-1.756-1.333-1.756-1.089-.745.083-.729.083-.729 1.205.084 1.839 1.237 1.839 1.237 1.07 1.834 2.807 1.304 3.492.997.108-.776.418-1.305.762-1.605-2.665-.304-5.467-1.333-5.467-5.931 0-1.311.469-2.381 1.236-3.221-.124-.303-.536-1.524.117-3.176 0 0 1.008-.322 3.301 1.23A11.5 11.5 0 0 1 12 5.8c1.02.005 2.047.138 3.006.404 2.291-1.552 3.297-1.23 3.297-1.23.655 1.652.243 2.873.12 3.176.77.84 1.235 1.91 1.235 3.221 0 4.61-2.807 5.624-5.479 5.921.43.372.823 1.102.823 2.222v3.293c0 .319.216.694.825.576A12.005 12.005 0 0 0 12 .297z" />
                </svg>
          <span>GitHub</span>
        </button>

        <button
          type="button"
          class="community-action"
          onclick={() => openProjectLink(SAMP_ENGINE_HELP_URL)}
          title="Как помочь проекту"
        >
          <Heart size={17} strokeWidth={2.2} class="heart-icon" />
          <span>Помочь</span>
        </button>
      </div>

      {#if $projectRecovery}
        <section class="recovery-panel">
          <div class="recovery-heading">
            Последний проект недоступен
          </div>

          <p>
            Samp Engine не смог автоматически открыть предыдущий проект.
          </p>

          {#if $projectRecovery.root}
            <div class="recovery-path">
              {$projectRecovery.root}
            </div>
          {/if}

          <div class="recovery-message">
            {$projectRecovery.message}
          </div>

          <div class="recovery-actions">
            <button
              class="recovery-retry"
              onclick={retryLastProject}
              disabled={busy}
            >
              Повторить открытие
            </button>

            <button
              class="recovery-forget"
              onclick={forgetLastActiveProject}
              disabled={busy}
            >
              Забыть этот путь
            </button>
          </div>
        </section>
      {/if}

      {#if error}
        <div class="err">{error}</div>
      {/if}

      {#if $projectInfo}
        <div class="ok">
          Открыт проект: {$projectInfo.manifest.name}
        </div>
      {/if}

      {#if $recentProjects.length > 0}
        <section class="recent-projects">
          <div class="recent-heading">
            <div class="recent-title">
              <h2>Недавние проекты</h2>
              <span>{$recentProjects.length} проектов</span>
            </div>

            <div class="recent-controls">
              <button
                class="recent-control"
                onclick={toggleSort}
                title="Изменить сортировку"
                disabled={busy}
              >
                <ArrowUpDown size={13} />
                {sortBy === 'date' ? 'По дате' : 'По имени'}
              </button>

              <button
                class="recent-control clear"
                onclick={clearRecent}
                disabled={busy}
              >
                Очистить
              </button>
            </div>
          </div>

          <div class="recent-list">
            {#each $recentProjects as item (item.root)}
              <button
                class="recent-project"
                onclick={() => openRecent(item.root)}
                disabled={busy}
                title={item.root}
              >
                <span class="recent-icon">
                  <FolderOpen size={16} />
                </span>

                <span class="recent-meta">
                  <strong>{item.name}</strong>
                  <small class="recent-path">
                    {item.root}
                  </small>

                  <small class="recent-date">
                    <Clock size={11} />
                    {fmtDate(item.openedAt)}
                  </small>
                </span>

                <ChevronRight size={15} class="recent-chevron" />
              </button>
            {/each}
          </div>
        </section>
      {/if}
    </div>

    <!-- Правая колонка: возможности -->
    <aside class="right">
      <h2>Что внутри</h2>
      <ul class="features">
        <li>
          <i class="dot" style="background:#ff7a2f"></i>
          <div><b>Vulkan Map Editor</b><small>Нативный 3D-рендерер, сетка как в Blender</small></div>
        </li>
        <li>
          <i class="dot" style="background:#5b9cff"></i>
          <div><b>Pawn IDE</b><small>Подсветка, автодополнение, компиляция</small></div>
        </li>
        <li>
          <i class="dot" style="background:#3dd68c"></i>
          <div><b>Visual Scripting</b><small>Ноды → чистый Pawn-код</small></div>
        </li>
        <li>
          <i class="dot" style="background:#f5a524"></i>
          <div><b>Server Manager</b><small>Запуск, логи, server.cfg</small></div>
        </li>
      </ul>
      <div class="hint">
        <b>Совет</b>
        <p>В Map Editor: СКМ — вращение, Shift+СКМ — панорама, колесо — зум.</p>
      </div>
    </aside>
  </div>

  <footer class="foot">
    <span>Rust · Tauri v2 · SvelteKit · Vulkan (ash)</span>
    <span>MIT License</span>
  </footer>
</div>

<style>
  .start {
    position: relative; height: 100%; overflow: auto;
    display: flex; flex-direction: column;
  }

  /* Декоративная сетка на фоне */
  .bg-grid {
    position: absolute; inset: 0; pointer-events: none;
    background-image:
      linear-gradient(rgba(255,255,255,0.025) 1px, transparent 1px),
      linear-gradient(90deg, rgba(255,255,255,0.025) 1px, transparent 1px);
    background-size: 44px 44px;
    mask-image: radial-gradient(ellipse 90% 70% at 50% 0%, black 30%, transparent 75%);
  }
  /* Оранжевое свечение сверху */
  .bg-glow {
    position: absolute; inset: 0; pointer-events: none;
    background: radial-gradient(ellipse 55% 40% at 50% -5%, var(--accent-glow), transparent 70%);
  }

  .content {
    position: relative; flex: 1;
    display: grid; grid-template-columns: minmax(0, 1fr) 320px; gap: 48px;
    width: 100%; max-width: 1020px; margin: 0 auto;
    padding: 56px 40px 24px; align-content: center;
  }

  /* === Hero === */
  .hero { display: flex; align-items: center; gap: 16px; margin-bottom: 34px; animation: fadeUp 0.4s ease both; }
  .logo {
    width: 52px; height: 52px; display: grid; place-items: center; flex-shrink: 0;
    background: var(--gradient-accent); color: #14100c;
    font-size: 26px; font-weight: 800; border-radius: 14px;
    box-shadow: 0 8px 28px var(--accent-glow);
  }
  .hero-text h1 { font-size: 26px; font-weight: 700; letter-spacing: -0.3px; }
  .tagline { color: var(--text-dim); font-size: 13px; margin-top: 2px; }
  .ver {
    margin-left: auto; padding: 4px 11px; border-radius: 999px;
    font-size: 11px; font-weight: 600; color: var(--text-muted);
    border: 1px solid var(--border); background: var(--bg-panel);
  }

  /* === Поле имени === */
  .name-field { display: block; margin-bottom: 22px; animation: fadeUp 0.4s 0.05s ease both; }
  .name-field span {
    display: block; font-size: 11px; font-weight: 600; text-transform: uppercase;
    letter-spacing: 0.6px; color: var(--text-muted); margin-bottom: 7px;
  }
  .name-field input { width: 100%; padding: 11px 14px; font-size: 14px; border-radius: var(--radius); }

  /* === Карточки действий === */
  .actions { display: flex; flex-direction: column; gap: 10px; }
  .action {
    display: flex; align-items: center; gap: 14px; text-align: left;
    padding: 14px 16px; border-radius: var(--radius-lg);
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    animation: fadeUp 0.4s ease both;
  }
  .action:nth-child(1) { animation-delay: 0.10s; }
  .action:nth-child(2) { animation-delay: 0.16s; }
  .action:nth-child(3) { animation-delay: 0.22s; }
  .action:hover {
    background: var(--bg-elevated); border-color: var(--border);
    transform: translateY(-2px); box-shadow: var(--shadow-sm);
  }
  .action:hover :global(.chev) { transform: translateX(3px); color: var(--accent); }
  .action:disabled { opacity: 0.55; pointer-events: none; }
  .action.primary { border-color: rgba(255, 122, 47, 0.35); background: linear-gradient(135deg, var(--accent-soft), transparent 60%), var(--bg-panel); }
  .action.primary:hover { border-color: var(--accent); box-shadow: 0 6px 24px var(--accent-glow); }

  .icon-box {
    width: 40px; height: 40px; display: grid; place-items: center; flex-shrink: 0;
    border-radius: 10px; background: var(--bg-elevated); color: var(--text-dim);
    border: 1px solid var(--border-soft);
  }
  .action.primary .icon-box {
    background: var(--gradient-accent); color: #14100c; border: none;
    box-shadow: 0 4px 14px var(--accent-glow);
  }
  .text { flex: 1; display: flex; flex-direction: column; gap: 2px; }
  .text b { font-size: 13.5px; font-weight: 600; }
  .text small { font-size: 11.5px; color: var(--text-muted); }
  .action :global(.chev) {
      color: var(--text-muted);
      transition: transform 0.15s ease, color 0.15s ease;
  }

  /* GitHub и Помочь располагаются рядом под основными действиями. */
  .community-actions {
    display: flex;
    align-items: stretch;
    gap: 9px;
    margin-top: 12px;
  }

  .community-action {
    display: inline-flex;
    flex: 1 1 0;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: 0;
    min-height: 38px;
    padding: 7px 12px;
    border: 1px solid var(--border-soft);
    border-radius: var(--radius);
    color: var(--text-dim);
    background: var(--bg-panel);
    font-size: 11.5px;
    font-weight: 600;
    transition: background 0.14s ease, border-color 0.14s ease, transform 0.14s ease;
  }

  .community-action:hover {
    transform: translateY(-1px);
    border-color: var(--border);
    background: var(--bg-elevated);
  }

  .community-action :global(.github-icon) {
    color: #ffffff;
    flex-shrink: 0;
  }

  .community-action :global(.heart-icon) {
    color: #ef4444;
    flex-shrink: 0;
  }

  .err { margin-top: 14px; padding: 10px 14px; border-radius: var(--radius); font-size: 12px; color: #ffb4b0; background: rgba(229, 72, 77, 0.1); border: 1px solid rgba(229, 72, 77, 0.3); }
  .ok { margin-top: 14px; padding: 10px 14px; border-radius: var(--radius); font-size: 12px; color: #8dffb0; background: rgba(61, 214, 140, 0.08); border: 1px solid rgba(61, 214, 140, 0.25); }

  /* ------------------------------------------------------------------------
     PROJECT RECOVERY
     ------------------------------------------------------------------------ */

  .recovery-panel {
    display: flex;
    flex-direction: column;
    gap: 9px;

    margin-top: 16px;
    padding: 14px;

    border: 1px solid rgba(229, 72, 77, 0.32);
    border-radius: var(--radius-lg);

    background: rgba(229, 72, 77, 0.07);
  }

  .recovery-heading {
    color: #ffaaa7;
    font-size: 12px;
    font-weight: 700;
  }

  .recovery-panel p {
    color: var(--text-dim);
    font-size: 11px;
  }

  .recovery-path {
    padding: 7px 9px;
    border-radius: 5px;

    background: var(--bg);
    color: var(--text);

    font: 10px/1.5 'Cascadia Code', Consolas, monospace;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .recovery-message {
    color: #ffaaa7;
    font-size: 10px;
    overflow-wrap: anywhere;
  }

  .recovery-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }

  .recovery-retry,
  .recovery-forget {
    min-height: 30px;
    padding: 6px 10px;
    border-radius: 6px;
    font-size: 10px;
    font-weight: 600;
  }

  .recovery-retry {
    color: #fff;
    background: rgba(229, 72, 77, 0.7);
  }

  .recovery-retry:hover:not(:disabled) {
    background: rgba(229, 72, 77, 0.9);
  }

  .recovery-forget {
    color: var(--text-dim);
    border: 1px solid var(--border);
    background: var(--bg-panel);
  }

  /* ------------------------------------------------------------------------
     RECENT PROJECTS
     ------------------------------------------------------------------------ */

  .recent-projects {
    display: flex;
    flex-direction: column;
    gap: 10px;

    margin-top: 24px;
    min-width: 0;
  }

  .recent-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
  }

  .recent-title {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .recent-title h2 {
    color: var(--text);
    font-size: 12px;
    font-weight: 650;
  }

  .recent-title span {
    color: var(--text-muted);
    font-size: 10px;
  }

  .recent-controls {
    display: flex;
    align-items: center;
    gap: 5px;
  }

  .recent-control {
    display: inline-flex;
    align-items: center;
    gap: 5px;

    min-height: 25px;
    padding: 4px 7px;

    border: 1px solid var(--border);
    border-radius: 5px;

    color: var(--text-dim);
    background: var(--bg-panel);

    font-size: 9.5px;
  }

  .recent-control:hover:not(:disabled) {
    color: var(--text);
    border-color: var(--accent);
  }

  .recent-control.clear:hover:not(:disabled) {
    border-color: var(--danger);
    color: #ffaaa7;
  }

  .recent-control:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }

  .recent-list {
    display: flex;
    flex-direction: column;
    gap: 5px;

    max-height: 245px;
    overflow-y: auto;
  }

  .recent-project {
    display: flex;
    align-items: center;
    gap: 10px;

    width: 100%;
    min-width: 0;
    padding: 9px 10px;

    border: 1px solid var(--border-soft);
    border-radius: 8px;

    background: var(--bg-panel);
    text-align: left;
  }

  .recent-project:hover:not(:disabled) {
    border-color: var(--border);
    background: var(--bg-elevated);
  }

  .recent-project:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .recent-icon {
    display: grid;
    place-items: center;
    flex: 0 0 32px;

    width: 32px;
    height: 32px;

    border-radius: 7px;
    border: 1px solid var(--border-soft);

    color: var(--accent);
    background: var(--bg-elevated);
  }

  .recent-meta {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 3px;

    min-width: 0;
  }

  .recent-meta strong {
    color: var(--text);
    font-size: 11px;
    font-weight: 600;
  }

  .recent-path {
    overflow: hidden;
    color: var(--text-muted);
    font: 9px 'Cascadia Code', Consolas, monospace;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .recent-date {
    display: inline-flex;
    align-items: center;
    gap: 5px;

    color: var(--text-muted);
    font-size: 9px;
  }

  /* === Правая панель === */
  .right { animation: fadeUp 0.4s 0.2s ease both; }
  .right h2 {
    font-size: 11px; font-weight: 700; text-transform: uppercase;
    letter-spacing: 0.75px; color: var(--text-muted); margin-bottom: 14px;
  }
  .features { list-style: none; display: flex; flex-direction: column; gap: 4px; }
  .features li {
    display: flex; gap: 12px; align-items: flex-start;
    padding: 11px 12px; border-radius: var(--radius);
    transition: background 0.14s ease;
  }
  .features li:hover { background: var(--bg-panel); }
  .dot { width: 8px; height: 8px; border-radius: 50%; margin-top: 5px; flex-shrink: 0; box-shadow: 0 0 10px currentColor; }
  .features b { display: block; font-size: 13px; font-weight: 600; }
  .features small { font-size: 11.5px; color: var(--text-muted); }

  .hint {
    margin-top: 18px; padding: 14px 16px;
    background: var(--bg-panel); border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
  }
  .hint b { font-size: 11px; text-transform: uppercase; letter-spacing: 0.6px; color: var(--accent); }
  .hint p { margin-top: 6px; font-size: 12px; color: var(--text-dim); line-height: 1.5; }

  /* === Footer === */
  .foot {
    position: relative; display: flex; justify-content: space-between;
    padding: 14px 40px; font-size: 11px; color: var(--text-muted);
    border-top: 1px solid var(--border-soft);
  }

  @keyframes fadeUp { from { opacity: 0; transform: translateY(12px); } to { opacity: 1; transform: none; } }

  /* Узкое окно — прячем правую панель */
  @media (max-width: 900px) {
    .content { grid-template-columns: 1fr; }
    .right { display: none; }
  }
</style>