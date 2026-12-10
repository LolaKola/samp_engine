<script lang="ts">
  import { goto } from '$app/navigation';
  import { open } from '@tauri-apps/plugin-dialog';
  import Box from '@lucide/svelte/icons/box';
  import FilePlus2 from '@lucide/svelte/icons/file-plus-2';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Clock from '@lucide/svelte/icons/clock';
  import ArrowUpDown from '@lucide/svelte/icons/arrow-up-down';
  import {
    createProject,
    openProject,
    projectInfo,
    recentProjects,
    sortRecent,
    clearRecent
  } from '$lib/stores/project';

  let name = $state('MyGamemode');
  let busy = $state(false);
  let error = $state('');
  let sortBy = $state<'date' | 'name'>('date');

  async function onNew() {
    error = '';
    busy = true;
    try {
      const parent = await open({ directory: true, multiple: false, title: 'Куда создать проект?' });
      if (!parent || typeof parent !== 'string') return;
      await createProject(parent, name.trim() || 'MyGamemode');
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function onOpen() {
    error = '';
    busy = true;
    try {
      const root = await open({
        directory: true,
        multiple: false,
        title: 'Папка проекта (samp_engine.project.json)'
      });
      if (!root || typeof root !== 'string') return;
      await openProject(root);
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function openRecent(root: string) {
    error = '';
    busy = true;
    try {
      await openProject(root);
      await goto('/workspace');
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  function toggleSort() {
    sortBy = sortBy === 'date' ? 'name' : 'date';
    sortRecent(sortBy);
  }

  function fmtDate(ts: number) {
    const d = new Date(ts);
    return d.toLocaleString();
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
        <span class="ver">v0.1.0 · alpha</span>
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
        <button class="action" onclick={() => goto('/workspace')} disabled={busy}>
          <div class="icon-box"><Box size={18} /></div>
          <span class="text"><b>Быстрый старт</b><small>Без папки на диске</small></span>
          <ChevronRight size={16} class="chev" />
        </button>
      </div>

      {#if error}<div class="err">{error}</div>{/if}
      {#if $projectInfo}<div class="ok">Открыт проект: {$projectInfo.manifest.name}</div>{/if}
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

  .err { margin-top: 14px; padding: 10px 14px; border-radius: var(--radius); font-size: 12px; color: #ffb4b0; background: rgba(229, 72, 77, 0.1); border: 1px solid rgba(229, 72, 77, 0.3); }
  .ok { margin-top: 14px; padding: 10px 14px; border-radius: var(--radius); font-size: 12px; color: #8dffb0; background: rgba(61, 214, 140, 0.08); border: 1px solid rgba(61, 214, 140, 0.25); }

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