<script lang="ts">
  import { tick } from 'svelte';
  import type { SceneObject } from '$lib/features/map-editor/state/scene';

  type ContextMenuState = {
    objectId: string;
    x: number;
    y: number;
  } | null;

  let {
    objects,
    selectedId,
    selectedIds,
    onSelect,
    onSelectionChange,
    onToggleVisibility,
    onToggleLock,
    onDelete,
    onSetVisibility,
    onSetLock,
    onDeleteMany,
    onSetParent,
    onDetach
  }: {
    objects: SceneObject[];
    selectedId: string | null;
    selectedIds: string[];
    onSelect: (id: string | null) => void;
    onSelectionChange: (ids: string[]) => void;
    onToggleVisibility: (id: string) => void;
    onToggleLock: (id: string) => void;
    onDelete: (id: string) => void;
    onSetVisibility: (ids: string[], visible: boolean) => void;
    onSetLock: (ids: string[], locked: boolean) => void;
    onDeleteMany: (ids: string[]) => void;
    onSetParent: (childIds: string[], parentId: string) => boolean;
    onDetach: (ids: string[]) => boolean;
  } = $props();

  let contextMenu = $state<ContextMenuState>(null);
  let selectionAnchorId = $state<string | null>(null);
  let contextMenuElement = $state<HTMLDivElement | null>(null);
  let contextTrigger = $state<HTMLElement | null>(null);
  let collapsedIds = $state<Set<string>>(new Set());
  let draggedIds = $state<string[]>([]);
  let dragOverId = $state<string | null>(null);

  const contextObject = $derived(
    objects.find((object) => object.id === contextMenu?.objectId) ?? null
  );
  const selectedObjects = $derived(objects.filter((object) => selectedIds.includes(object.id)));
  const displayObjects = $derived.by(() => {
    const children = new Map<string | null, SceneObject[]>();
    for (const object of objects) {
      const parentId = object.parentId && objects.some((candidate) => candidate.id === object.parentId)
        ? object.parentId
        : null;
      const group = children.get(parentId) ?? [];
      group.push(object);
      children.set(parentId, group);
    }

    const result: Array<{ object: SceneObject; depth: number; hasChildren: boolean; collapsed: boolean }> = [];
    const visited = new Set<string>();
    const visit = (parentId: string | null, depth: number) => {
      for (const object of children.get(parentId) ?? []) {
        if (visited.has(object.id)) continue;
        visited.add(object.id);
        const hasChildren = (children.get(object.id)?.length ?? 0) > 0;
        const collapsed = collapsedIds.has(object.id);
        result.push({ object, depth, hasChildren, collapsed });
        // Свёрнутая ветка остаётся в сцене, но её потомки скрываются только в дереве.
        if (!collapsed) visit(object.id, depth + 1);
      }
    };
    visit(null, 0);
    return result;
  });
  const activeParent = $derived(objects.find((object) => object.id === selectedId) ?? null);
  const attachableChildren = $derived(
    selectedObjects.filter((object) => object.id !== activeParent?.id && !object.locked)
  );
  const canAttachSelection = $derived(
    selectedObjects.length > 1 && Boolean(activeParent && !activeParent.locked) &&
    attachableChildren.length > 0
  );
  const hasVisibleSelected = $derived(selectedObjects.some((object) => object.visible));
  const hasUnlockedSelected = $derived(selectedObjects.some((object) => !object.locked));

  /** Сворачивает или раскрывает ветку иерархии. */
  function toggleCollapsed(objectId: string) {
    const next = new Set(collapsedIds);
    if (next.has(objectId)) next.delete(objectId);
    else next.add(objectId);
    collapsedIds = next;
  }

  /** Начинает перенос одного объекта или всей текущей группы выделения. */
  function handleObjectDragStart(object: SceneObject, event: DragEvent) {
    if (object.locked) {
      event.preventDefault();
      return;
    }
    if (!selectedIds.includes(object.id)) {
      onSelectionChange([object.id]);
      onSelect(object.id);
      selectionAnchorId = object.id;
      draggedIds = [object.id];
    } else {
      draggedIds = selectedIds.filter((id) => {
        const candidate = objects.find((item) => item.id === id);
        return Boolean(candidate && !candidate.locked);
      });
    }
    event.dataTransfer?.setData('text/plain', object.id);
    if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
  }

  /** Подсвечивает допустимую строку назначения родителя. */
  function handleObjectDragOver(object: SceneObject, event: DragEvent) {
    if (draggedIds.length === 0 || draggedIds.includes(object.id) || object.locked) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
    dragOverId = object.id;
  }

  /** Назначает объектам нового родителя через drop. */
  function handleObjectDrop(object: SceneObject, event: DragEvent) {
    event.preventDefault();
    if (draggedIds.length === 0 || object.locked) return;
    const children = draggedIds.filter((id) => id !== object.id);
    if (children.length > 0 && onSetParent(children, object.id)) {
      onSelectionChange([object.id, ...children]);
    }
    draggedIds = [];
    dragOverId = null;
  }

  function clearObjectDrag() {
    draggedIds = [];
    dragOverId = null;
  }

  /** Выделяет объект с поддержкой Ctrl/Cmd и Shift. */
  function handleObjectSelect(objectId: string, event: MouseEvent) {
    const currentIndex = objects.findIndex((object) => object.id === objectId);
    const anchorIndex = objects.findIndex((object) => object.id === selectionAnchorId);

    if (event.shiftKey && currentIndex >= 0) {
      const selectedIndex = objects.findIndex((object) => object.id === selectedId);
      const start = anchorIndex >= 0
        ? anchorIndex
        : selectedIndex >= 0
          ? selectedIndex
          : currentIndex;
      const [from, to] = [Math.min(start, currentIndex), Math.max(start, currentIndex)];
      const rangeIds = objects.slice(from, to + 1).map((object) => object.id);
      const nextIds = event.ctrlKey || event.metaKey
        ? Array.from(new Set([...selectedIds, ...rangeIds]))
        : rangeIds;

      onSelectionChange(nextIds);
      onSelect(objectId);
      return;
    }

    if (event.ctrlKey || event.metaKey) {
      const nextIds = selectedIds.includes(objectId)
        ? selectedIds.filter((id) => id !== objectId)
        : [...selectedIds, objectId];

      selectionAnchorId = objectId;
      onSelectionChange(nextIds);
      onSelect(nextIds.includes(objectId) ? objectId : nextIds.at(-1) ?? null);
      return;
    }

    selectionAnchorId = objectId;
    onSelectionChange([objectId]);
    onSelect(objectId);
  }

  /** Открывает меню мышью или клавишей контекстного меню. */
  function openContextMenu(object: SceneObject, event: MouseEvent | KeyboardEvent) {
    event.preventDefault();
    if (!selectedIds.includes(object.id)) {
      onSelectionChange([object.id]);
      onSelect(object.id);
      selectionAnchorId = object.id;
    }

    const target = event.currentTarget;
    contextTrigger = target instanceof HTMLElement
      ? target.matches('.object-select')
        ? target
        : target.querySelector<HTMLButtonElement>('.object-select')
      : null;

    let x = 0;
    let y = 0;

    if (event instanceof MouseEvent) {
      x = event.clientX;
      y = event.clientY;
    } else {
      const target = event.currentTarget;
      if (!(target instanceof HTMLElement)) return;

      const rect = target.getBoundingClientRect();
      x = rect.left;
      y = rect.bottom;
    }

    // Не даём меню выходить за границы окна.
    contextMenu = {
      objectId: object.id,
      x: Math.max(8, Math.min(x, window.innerWidth - 196)),
      y: Math.max(8, Math.min(y, window.innerHeight - 164))
    };

    // После отрисовки переносим фокус внутрь меню, чтобы им можно было управлять без мыши.
    void tick().then(() => {
      contextMenuElement?.querySelector<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')?.focus();
    });
  }

  /** Поддерживает стандартное открытие меню клавишей ContextMenu и Shift+F10. */
  function handleObjectKeydown(object: SceneObject, event: KeyboardEvent) {
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
      openContextMenu(object, event);
    }
  }

  function closeContextMenu(restoreFocus = false) {
    contextMenu = null;

    if (restoreFocus) {
      // Возвращаем фокус на строку, с которой было открыто контекстное меню.
      void tick().then(() => contextTrigger?.focus());
    }

    contextTrigger = null;
  }

  function handleWindowClick(event: MouseEvent) {
    const target = event.target;
    if (!(target instanceof Element)) return;

    if (!target.closest('.context-menu')) {
      closeContextMenu();
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (!contextMenu) return;

    if (event.key === 'Escape') {
      event.preventDefault();
      closeContextMenu(true);
      return;
    }

    // Стрелки и Home/End перемещают фокус между доступными пунктами меню.
    const navigationKeys = ['ArrowDown', 'ArrowUp', 'Home', 'End'];
    if (!navigationKeys.includes(event.key)) return;

    const menuItems = contextMenuElement
      ? Array.from(contextMenuElement.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'))
      : [];
    if (menuItems.length === 0) return;

    event.preventDefault();
    const currentIndex = menuItems.indexOf(document.activeElement as HTMLButtonElement);
    let nextIndex = currentIndex < 0 ? 0 : currentIndex;

    if (event.key === 'ArrowDown') {
      nextIndex = (nextIndex + 1) % menuItems.length;
    } else if (event.key === 'ArrowUp') {
      nextIndex = (nextIndex - 1 + menuItems.length) % menuItems.length;
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = menuItems.length - 1;
    }

    menuItems[nextIndex]?.focus();
  }

  function toggleVisibilityFromMenu() {
    if (!contextObject) return;
    onToggleVisibility(contextObject.id);
    closeContextMenu(true);
  }

  function toggleLockFromMenu() {
    if (!contextObject) return;
    onToggleLock(contextObject.id);
    closeContextMenu(true);
  }

  function deleteFromMenu() {
    if (!contextObject || contextObject.locked) return;

    const deletedId = contextObject.id;
    const nextSelection = selectedIds.filter((id) => id !== deletedId);
    const nextActive = objects.find((object) => nextSelection.includes(object.id));

    onDelete(deletedId);
    onSelectionChange(nextSelection);
    // При удалении активного элемента оставляем фокус на другом объекте группы.
    if (selectedId === deletedId) {
      onSelect(nextActive?.id ?? null);
    }

    closeContextMenu(true);
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleWindowKeydown} />

<section class="hierarchy" aria-label="Иерархия сцены">
  <header class="section-header">
    <div>
      <span class="eyebrow">Текущий уровень</span>
      <span class="section-title">Объекты сцены</span>
    </div>
    <span class="count">{objects.length}</span>
  </header>

  {#if selectedObjects.length > 1}
    <div class="selection-actions" aria-label="Действия с выделенными объектами">
      <span class="selection-count">Выделено: {selectedObjects.length}</span>
      <button type="button" onclick={() => onSetVisibility(selectedObjects.map((object) => object.id), !hasVisibleSelected)}>
        {hasVisibleSelected ? 'Скрыть' : 'Показать'}
      </button>
      <button type="button" onclick={() => onSetLock(selectedObjects.map((object) => object.id), hasUnlockedSelected)}>
        {hasUnlockedSelected ? 'Заблокировать' : 'Разблокировать'}
      </button>
      <button
        type="button"
        class="danger"
        disabled={!hasUnlockedSelected}
        onclick={() => onDeleteMany(selectedObjects.map((object) => object.id))}
      >
        Удалить
      </button>
    </div>
  {/if}

  <div class="object-list">
    {#if canAttachSelection && activeParent}
      <div class="selection-actions hierarchy-actions">
        <span class="selection-count">Родитель: {activeParent.name}</span>
        <button type="button" onclick={() => {
          const children = attachableChildren.map((object) => object.id);
          if (onSetParent(children, activeParent.id)) {
            onSelectionChange([activeParent.id, ...children]);
          }
        }}>Сделать дочерними</button>
      </div>
    {/if}
    {#each displayObjects as entry (entry.object.id)}
      {@const object = entry.object}
      <div
        class="object-row"
        class:selected={selectedIds.includes(object.id) || selectedId === object.id}
        class:hidden={!object.visible}
        class:locked={object.locked}
        class:drag-over={dragOverId === object.id}
        style:padding-left={`${7 + entry.depth * 16}px`}
        role="group"
        aria-label={`Объект сцены: ${object.name}`}
        oncontextmenu={(event) => openContextMenu(object, event)}
        ondragover={(event) => handleObjectDragOver(object, event)}
        ondragleave={() => { if (dragOverId === object.id) dragOverId = null; }}
        ondrop={(event) => handleObjectDrop(object, event)}
      >
        {#if entry.hasChildren}
          <button
            type="button"
            class="tree-toggle"
            aria-label={entry.collapsed ? `Раскрыть ${object.name}` : `Свернуть ${object.name}`}
            aria-expanded={!entry.collapsed}
            title={entry.collapsed ? 'Раскрыть ветку' : 'Свернуть ветку'}
            onclick={() => toggleCollapsed(object.id)}
          >{entry.collapsed ? '▸' : '▾'}</button>
        {:else}
          <span class="tree-toggle-placeholder" aria-hidden="true"></span>
        {/if}
        <button
          class="object-select"
          draggable={!object.locked}
          ondragstart={(event) => handleObjectDragStart(object, event)}
          ondragend={clearObjectDrag}
          aria-current={selectedIds.includes(object.id) || selectedId === object.id ? 'true' : undefined}
          aria-pressed={selectedIds.includes(object.id) || selectedId === object.id}
          onclick={(event) => handleObjectSelect(object.id, event)}
          onkeydown={(event) => handleObjectKeydown(object, event)}
          title={object.name}
        >
          <span class="object-icon" aria-hidden="true">◇</span>
          <span class="object-name">{object.name}</span>
          <span class="model-id">#{object.modelId}</span>
        </button>
        {#if object.parentId}
        <button class="row-action" aria-label="Отсоединить от родителя" title="Отсоединить от родителя" onclick={() => onDetach([object.id])}>↥</button>
      {/if}
      <button
          class="row-action"
          class:active={!object.visible}
          aria-label={object.visible ? 'Скрыть объект' : 'Показать объект'}
          aria-pressed={!object.visible}
          title={object.visible ? 'Скрыть объект' : 'Показать объект'}
          onclick={() => onToggleVisibility(object.id)}
        >{object.visible ? '◉' : '○'}</button>
        <button
          class="row-action"
          class:active={object.locked}
          aria-label={object.locked ? 'Разблокировать объект' : 'Заблокировать объект'}
          aria-pressed={object.locked}
          title={object.locked ? 'Разблокировать объект' : 'Заблокировать объект'}
          onclick={() => onToggleLock(object.id)}
        >{object.locked ? '▣' : '▢'}</button>
      </div>
    {/each}

    {#if objects.length === 0}
      <div class="empty-state">
        <span class="empty-icon">◇</span>
        <span>Сцена пока пуста</span>
        <small>Добавьте объект из библиотеки ассетов</small>
      </div>
    {/if}
  </div>

  {#if contextMenu && contextObject}
    <div
      bind:this={contextMenuElement}
      class="context-menu"
      role="menu"
      tabindex="-1"
      aria-label={`Действия для объекта ${contextObject.name}`}
      style:left={`${contextMenu.x}px`}
      style:top={`${contextMenu.y}px`}
      oncontextmenu={(event) => event.preventDefault()}
    >
      <div class="context-menu-heading">{contextObject.name}</div>
      <button role="menuitem" onclick={toggleVisibilityFromMenu}>
        <span aria-hidden="true">{contextObject.visible ? '○' : '◉'}</span>
        {contextObject.visible ? 'Скрыть объект' : 'Показать объект'}
      </button>
      {#if contextObject.parentId}
        <button role="menuitem" onclick={() => {
          onDetach([contextObject.id]);
          closeContextMenu(true);
        }}>
          <span aria-hidden="true">↥</span>
          Отсоединить от родителя
        </button>
      {/if}
      <button role="menuitem" onclick={toggleLockFromMenu}>
        <span aria-hidden="true">{contextObject.locked ? '▢' : '▣'}</span>
        {contextObject.locked ? 'Разблокировать' : 'Заблокировать'}
      </button>
      <div class="context-menu-divider"></div>
      <button
        class="danger"
        role="menuitem"
        disabled={contextObject.locked}
        onclick={deleteFromMenu}
      >
        <span aria-hidden="true">⌫</span>
        Удалить объект
      </button>
    </div>
  {/if}
</section>

<style>
  .hierarchy {
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 110px;
    border-top: 1px solid var(--border-soft);
    background: var(--bg-panel);
  }

  .section-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 13px 9px;
  }
  .section-header > div { display: flex; flex-direction: column; gap: 3px; }
  .eyebrow { color: var(--text-muted); font-size: 9px; font-weight: 700; letter-spacing: 0.8px; text-transform: uppercase; }
  .section-title { color: var(--text); font-size: 12px; font-weight: 700; }
  .count {
    min-width: 22px;
    padding: 3px 6px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font-size: 10px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .selection-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
    padding: 0 9px 8px;
  }
  .selection-count {
    flex: 1 0 100%;
    color: var(--text-muted);
    font-size: 9px;
  }
  .selection-actions button {
    min-height: 25px;
    padding: 3px 7px;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--bg-elevated);
    color: var(--text-dim);
    font: inherit;
    font-size: 9px;
  }
  .selection-actions button:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--text);
  }
  .selection-actions button.danger { color: var(--danger, #e06c75); }
  .selection-actions button:disabled { cursor: not-allowed; opacity: 0.4; }

  .object-list { flex: 1; min-height: 0; overflow: auto; padding: 2px 6px 8px; }
  .hierarchy-actions { padding-top: 5px; }
  .object-row {
    display: flex;
    align-items: center;
    gap: 3px;
    width: 100%;
    min-height: 31px;
    padding: 2px 3px 2px 7px;
    border: 1px solid transparent;
    border-radius: 6px;
    color: var(--text-dim);
    font-size: 11px;
  }
  .object-row:hover { background: var(--bg-hover); color: var(--text); }
  .object-row.drag-over { border-color: var(--accent); background: var(--accent-soft); }
  .tree-toggle, .tree-toggle-placeholder { display: grid; flex: 0 0 16px; width: 16px; height: 22px; padding: 0; place-items: center; border: 0; background: transparent; color: var(--text-muted); font: inherit; font-size: 11px; }
  .tree-toggle:hover { color: var(--text); }
  .object-row.selected { border-color: color-mix(in srgb, var(--accent) 25%, transparent); background: var(--accent-soft); color: var(--text); }
  .object-row.hidden .object-name { opacity: 0.48; }
  .object-row.locked .object-icon { color: var(--warning, var(--text-muted)); }
  .object-select { display: flex; flex: 1; align-items: center; gap: 8px; min-width: 0; min-height: 26px; padding: 2px 3px; border: 0; background: transparent; color: inherit; text-align: left; font-size: inherit; }
  .object-select:focus-visible, .row-action:focus-visible, .context-menu button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .object-icon { color: var(--accent); font-size: 14px; }
  .object-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .model-id { color: var(--text-muted); font-size: 9px; font-variant-numeric: tabular-nums; }
  .row-action { display: grid; flex: 0 0 22px; width: 22px; height: 24px; padding: 0; place-items: center; border: 0; border-radius: 4px; background: transparent; color: var(--text-muted); font-size: 13px; }
  .row-action:hover, .row-action.active { background: var(--bg-elevated); color: var(--text); }

  .context-menu {
    position: fixed;
    z-index: 1000;
    display: flex;
    flex-direction: column;
    width: 188px;
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg-elevated);
    box-shadow: 0 10px 28px rgb(0 0 0 / 28%);
  }
  .context-menu-heading {
    overflow: hidden;
    padding: 7px 9px 8px;
    color: var(--text-muted);
    font-size: 10px;
    font-weight: 700;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .context-menu button {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 30px;
    padding: 5px 9px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 11px;
    text-align: left;
  }
  .context-menu button:hover:not(:disabled) { background: var(--bg-hover); }
  .context-menu button:disabled { cursor: not-allowed; opacity: 0.42; }
  .context-menu button.danger { color: var(--danger, #e06c75); }
  .context-menu-divider { height: 1px; margin: 4px 3px; background: var(--border-soft); }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 5px;
    min-height: 110px;
    padding: 16px;
    color: var(--text-muted);
    font-size: 10.5px;
    text-align: center;
  }
  .empty-icon { color: var(--accent); font-size: 20px; opacity: 0.7; }
  .empty-state small { color: var(--text-muted); font-size: 9px; }
</style>
