<script lang="ts">
  import { project, currentView, focusFunction, focusMacro } from './store';
  import { CATEGORY_COLORS } from './types';
  import X from '@lucide/svelte/icons/x';
  import GitBranch from '@lucide/svelte/icons/git-branch';
  import FunctionSquare from '@lucide/svelte/icons/function-square';

  // Open tabs: event always + functions that user opened (tracked by currentView history)
  let openFnTabs = $state<string[]>([]);
  let openMacroTabs = $state<string[]>([]);

  $effect(() => {
    const v = $currentView;
    if (v.startsWith('macro:')) {
      const id = v.slice('macro:'.length);
      if (!openMacroTabs.includes(id)) openMacroTabs = [...openMacroTabs, id];
    } else if (v !== 'event' && !openFnTabs.includes(v)) {
      openFnTabs = [...openFnTabs, v];
    }
  });

  // Синхронизируем вкладки с реестрами Functions и Macro Assets.
  $effect(() => {
    const ids = new Set($project.functions.map((f) => f.id));
    openFnTabs = openFnTabs.filter((id) => ids.has(id));
  });
  $effect(() => {
    const ids = new Set(($project.macros ?? []).map((macro) => macro.id));
    openMacroTabs = openMacroTabs.filter((id) => ids.has(id));
  });

  function closeTab(id: string, e: MouseEvent) {
    e.stopPropagation();
    openFnTabs = openFnTabs.filter((x) => x !== id);
    if ($currentView === id) currentView.set('event');
  }
  function closeMacroTab(id: string, event: MouseEvent) {
    event.stopPropagation();
    openMacroTabs = openMacroTabs.filter((item) => item !== id);
    if ($currentView === `macro:${id}`) currentView.set('event');
  }
</script>

<div class="tabs">
  <button class="tab" class:active={$currentView === 'event'} onclick={() => currentView.set('event')}>
    <GitBranch size={13} strokeWidth={1.75} />
    <span>Event Graph</span>
  </button>
  {#each openFnTabs as id}
    {@const fn = $project.functions.find((f) => f.id === id)}
    {#if fn}
      <!-- таб — div с ролью, т.к. внутри кнопка закрытия (button в button запрещён) -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="tab"
        class:active={$currentView === id}
        role="tab"
        tabindex="0"
        aria-selected={$currentView === id}
        onclick={() => focusFunction(id)}
        onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); focusFunction(id); } }}
      >
        <FunctionSquare size={13} strokeWidth={1.75} />
        <span>{fn.name}</span>
        <button type="button" class="x" title="Закрыть" onclick={(e) => closeTab(id, e)}><X size={12} /></button>
      </div>
    {/if}
  {/each}
  {#each openMacroTabs as id}
    {@const macro = ($project.macros ?? []).find((item) => item.id === id)}
    {#if macro}
      <div class="tab" class:active={$currentView === `macro:${id}`} role="tab" tabindex="0"
        aria-selected={$currentView === `macro:${id}`} onclick={() => focusMacro(id)}
        onkeydown={(event) => {
          if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); focusMacro(id); }
        }}>
        <FunctionSquare size={13} strokeWidth={1.75} />
        <span>{macro.name}</span>
        <button type="button" class="x" title="Закрыть" onclick={(event) => closeMacroTab(id, event)}><X size={12} /></button>
      </div>
    {/if}
  {/each}
</div>

<style>
  .tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 8px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
    overflow-x: auto;
    min-height: 34px;
  }
  .tab {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 7px 12px;
    font-size: 12px;
    color: var(--text-dim);
    border-radius: 6px 6px 0 0;
    border: 1px solid transparent;
    border-bottom: none;
    position: relative;
    top: 1px;
    white-space: nowrap;
    cursor: pointer;
    user-select: none;
  }
  .tab:hover { color: var(--text); background: var(--bg-elevated); }
  .tab.active {
    color: var(--text);
    background: var(--bg);
    border-color: var(--border);
  }
  .tab.active :global(svg) { color: var(--accent); }
  .x {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 4px;
    opacity: 0.4;
  }
  .x:hover { opacity: 1; background: var(--bg-hover); }
</style>
