<script lang="ts">
  import { tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';

  import {
    NODE_LIBRARY,
    CATEGORY_COLORS,
    PIN_COLORS
  } from './types';

  import {
    addNodeFromTemplate,
    addVariableGet,
    addVariableSet,
    addFunctionCall,
    addNativeCall,
    getInsertableNodeKinds,
    insertNodeIntoConnection,
    project
  } from './store';

  import type {
    PawnWorkspaceIncludeSymbol,PawnWorkspaceIncludeSymbolsPage
  } from './include-types';

  import {
    getIncludeSymbolKind,
    isPawnIncludeSymbol,
    includeUriToName
  } from './include-types';

  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Search from '@lucide/svelte/icons/search';
  import Box from '@lucide/svelte/icons/box';
  import Cpu from '@lucide/svelte/icons/cpu';
  import Variable from '@lucide/svelte/icons/variable';
  import FunctionSquare from '@lucide/svelte/icons/function-square';
  import BookOpen from '@lucide/svelte/icons/book-open';

  let {
    x,
    y,
    worldX,
    worldY,
    onClose,

    connectionId = null,

    onSelectConnected,
    onReconnect,
    onDeleteConnection
  }: {
    x: number;
    y: number;
    worldX: number;
    worldY: number;

    onClose: () => void;

    connectionId?: string | null;

    onSelectConnected?: (
      connectionId: string
    ) => void;

    onReconnect?: (
      connectionId: string,
      endpoint: 'source' | 'target'
    ) => void;

    onDeleteConnection?: (
      connectionId: string
    ) => void;
  } = $props();

  // ==========================================================================
  // CATEGORY STATE
  // ==========================================================================

  const STORAGE_KEY = 'samp_engine_ctx_cats_v3';

  function loadOpen(): Record<string, boolean> {
    try {
      if (typeof localStorage === 'undefined') {
        return {};
      }

      const raw = localStorage.getItem(STORAGE_KEY);

      if (!raw) {
        return {};
      }

      const parsed: unknown = JSON.parse(raw);

      if (
        typeof parsed !== 'object' ||
        parsed === null ||
        Array.isArray(parsed)
      ) {
        return {};
      }

      const validEntries = Object.entries(parsed).filter(
        ([, value]) => typeof value === 'boolean'
      );

      return Object.fromEntries(validEntries);
    } catch (error) {
      console.warn(
        'Не удалось восстановить категории Blueprint ContextMenu:',
        error
      );

      return {};
    }
  }

  let openState = $state<Record<string, boolean>>(loadOpen());

  let query = $state('');

  let searchEl: HTMLInputElement | undefined = $state();

  let menuElement: HTMLDivElement | undefined = $state();

  let menuPosition = $state({
    x: 0,
    y: 0
  });

  const q = $derived(
    query.trim().toLowerCase()
  );

  /**
   * При активном поиске раскрываем подходящие группы автоматически.
   */
  function isOpen(
    key: string,
    defaultOpen = true
  ): boolean {
    if (q) {
      return true;
    }

    return openState[key] ?? defaultOpen;
  }

  /**
   * Сохраняет раскрытие категорий между открытиями меню.
   */
  function toggle(
    key: string,
    defaultOpen = true
  ): void {
    const current = isOpen(key, defaultOpen);

    openState = {
      ...openState,
      [key]: !current
    };

    try {
      localStorage.setItem(
        STORAGE_KEY,
        JSON.stringify(openState)
      );
    } catch (error) {
      console.warn(
        'Не удалось сохранить категории ContextMenu:',
        error
      );
    }
  }

  // ==========================================================================
  // MENU LIFECYCLE
  // ==========================================================================

  // Фокусируем поиск при открытии ContextMenu.
  $effect(() => {
    void tick().then(() => {
      searchEl?.focus();
    });
  });

  // Ограничиваем позицию меню размерами окна.
  // Сначала измеряем реальную высоту, потом применяем координаты.
  $effect(() => {
    const requestedX = x;
    const requestedY = y;

    void tick().then(() => {
      if (!menuElement) {
        return;
      }

      const rect = menuElement.getBoundingClientRect();

      const maxX = Math.max(
        8,
        window.innerWidth - rect.width - 8
      );

      const maxY = Math.max(
        8,
        window.innerHeight - rect.height - 8
      );

      menuPosition = {
        x: Math.min(
          Math.max(8, requestedX),
          maxX
        ),

        y: Math.min(
          Math.max(8, requestedY),
          maxY
        )
      };
    });
  });

  /**
   * Escape закрывает меню.
   */
  function handleMenuKeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();

      onClose();
    }
  }

  /**
   * Обработка клавиатуры в поле поиска.
   */
  function handleSearchKeydown(event: KeyboardEvent): void {
    event.stopPropagation();

    if (event.key === 'Escape') {
      event.preventDefault();
      onClose();
      return;
    }

    if (event.key === 'ArrowDown') {
      event.preventDefault();

      const firstItem = menuElement?.querySelector<HTMLButtonElement>(
        '.item:not(:disabled)'
      );

      firstItem?.focus();
    }
  }

  // ==========================================================================
  // BUILT-IN NODE LIBRARY
  // ==========================================================================

  const catIcons: Record<string, typeof Box> = {
    'samp.inc': Box,
    'Samp Engine': Cpu,
    Variables: Variable,
    Functions: FunctionSquare
  };

  /**
   * Если меню открыто над Wire, оставляем только совместимые Node.
   */
  const insertableKinds = $derived.by(() => {
    if (!connectionId) {
      return null;
    }

    return new Set(
      getInsertableNodeKinds(connectionId)
    );
  });

  type Group = {
    category: string;
    subcategory: string;
    items: typeof NODE_LIBRARY;
  };

  const groups = $derived.by(() => {
    const map = new Map<string, Group>();

    for (const template of NODE_LIBRARY) {
      if (
        connectionId &&
        !insertableKinds?.has(template.kind)
      ) {
        continue;
      }

      const searchText = [
        template.title,
        template.kind,
        template.subcategory,
        template.category
      ]
        .join(' ')
        .toLowerCase();

      if (q && !searchText.includes(q)) {
        continue;
      }

      const key =
        `${template.category}::${template.subcategory}`;

      let group = map.get(key);

      if (!group) {
        group = {
          category: template.category,
          subcategory: template.subcategory,
          items: []
        };

        map.set(key, group);
      }

      group.items.push(template);
    }

    const categoryOrder = [
      'samp.inc',
      'Samp Engine'
    ];

    const subcategoryOrder = [
      'Events',
      'Players',
      'Debug',
      'Flow',
      'Math'
    ];

    return [...map.values()].sort((left, right) => {
      const leftCategory = categoryOrder.indexOf(left.category);
      const rightCategory = categoryOrder.indexOf(right.category);

      if (leftCategory !== rightCategory) {
        return (
          (leftCategory === -1 ? 99 : leftCategory) -
          (rightCategory === -1 ? 99 : rightCategory)
        );
      }

      const leftSubcategory = subcategoryOrder.indexOf(
        left.subcategory
      );

      const rightSubcategory = subcategoryOrder.indexOf(
        right.subcategory
      );

      return (
        (leftSubcategory === -1 ? 99 : leftSubcategory) -
        (rightSubcategory === -1 ? 99 : rightSubcategory)
      );
    });
  });

  const byCategory = $derived.by(() => {
    const result = new Map<string, Group[]>();

    for (const group of groups) {
      let category = result.get(group.category);

      if (!category) {
        category = [];
        result.set(group.category, category);
      }

      category.push(group);
    }

    return result;
  });

  // ==========================================================================
  // PAWN INCLUDE LIBRARY
  // ==========================================================================

  // ==========================================================================
  // PAWN INCLUDE LIBRARY
  // ==========================================================================

  let includeSymbols = $state<PawnWorkspaceIncludeSymbol[]>([]);

  let includeLoading = $state(false);

  let includeError = $state('');

  // Размер одной страницы Rust Include Index.
  const INCLUDE_PAGE_SIZE = 500;

  // Защита от ответов старых запросов.
  let includeRequestRevision = 0;

  /**
   * Загружает все вызываемые Pawn-функции из Rust Workspace.
   *
   * Backend уже отфильтровал Native / Function / Forward.
   * Здесь не отбрасываем символы по типу после первой страницы.
   */
  $effect(() => {
    const query = q;

    if (connectionId) {
      includeRequestRevision++;

      includeSymbols = [];
      includeLoading = false;
      includeError = '';

      return;
    }

    let requestActive = true;

    let unlisten: (() => void) | null = null;

    /**
     * Загружает все страницы результатов.
     */
    const reloadIncludes = async (): Promise<void> => {
      const requestRevision = ++includeRequestRevision;

      includeLoading = true;
      includeError = '';

      const collected: PawnWorkspaceIncludeSymbol[] = [];

      let offset = 0;

      try {
        while (true) {
          const page = await invoke<PawnWorkspaceIncludeSymbolsPage>(
            'pawn_workspace_search_include_callable_symbols',
            {
              query,
              offset,
              limit: INCLUDE_PAGE_SIZE
            }
          );

          // Не применяем результат старого запроса.
          if (
            !requestActive ||
            requestRevision !== includeRequestRevision
          ) {
            return;
          }

          collected.push(...page.items);

          // Защита от ошибочной или пустой следующей страницы.
          if (
            !page.has_more ||
            page.items.length === 0
          ) {
            break;
          }

          const nextOffset = page.offset + page.items.length;

          if (nextOffset <= offset) {
            console.warn(
              'Pawn Include Index вернул некорректное смещение страницы.'
            );

            break;
          }

          offset = nextOffset;
        }

        if (
          !requestActive ||
          requestRevision !== includeRequestRevision
        ) {
          return;
        }

        // Дополнительная проверка URI на Frontend.
        includeSymbols = collected.filter(isPawnIncludeSymbol);

      } catch (error: unknown) {
        if (
          !requestActive ||
          requestRevision !== includeRequestRevision
        ) {
          return;
        }

        includeSymbols = [];

        includeError =
          error instanceof Error
            ? error.message
            : String(error);

      } finally {
        if (
          requestActive &&
          requestRevision === includeRequestRevision
        ) {
          includeLoading = false;
        }
      }
    };

    // Первичная загрузка при открытии ContextMenu.
    void reloadIncludes();

    // Обновление после изменения Pawn Workspace.
    void listen(
      'pawn-workspace-updated',
      () => {
        if (requestActive) {
          void reloadIncludes();
        }
      }
    )
      .then((dispose) => {
        if (requestActive) {
          unlisten = dispose;
        } else {
          dispose();
        }
      })
      .catch((error: unknown) => {
        // Не ломаем уже загруженный список из-за ошибки подписки.
        console.warn(
          'Не удалось подписаться на обновления Pawn Workspace:',
          error
        );
      });

    // Убираем подписку при закрытии меню или смене поискового запроса.
    return () => {
      requestActive = false;

      includeRequestRevision++;

      unlisten?.();
    };
  });

  type IncludeMenuFile = {
    uri: string;
    name: string;
    symbols: PawnWorkspaceIncludeSymbol[];
  };

  /**
   * В ContextMenu показываем только вызываемые Native и Function.
   *
   * Все остальные типы символов доступны в отдельной вкладке Includes.
   */
  const includeFiles = $derived.by(() => {
    const map = new Map<string, IncludeMenuFile>();

    for (const symbol of includeSymbols) {
      const symbolKind = getIncludeSymbolKind(symbol.kind);

      // Forward также содержит вызываемую Function Signature.
      if (
        symbolKind !== 'Native' &&
        symbolKind !== 'Function' &&
        symbolKind !== 'Forward'
      ) {
        continue;
      }

      const name = includeUriToName(symbol.uri);

      const fileMatches = q !== '' &&
        `${name} ${symbol.uri}`.toLowerCase().includes(q);

      const symbolText = [
        symbol.name,
        symbol.detail ?? '',
        symbol.tag ?? '',
        ...symbol.params.map((parameter) => parameter.name)
      ]
        .join(' ')
        .toLowerCase();

      if (
        q &&
        !fileMatches &&
        !symbolText.includes(q)
      ) {
        continue;
      }

      let file = map.get(symbol.uri);

      if (!file) {
        file = {
          uri: symbol.uri,
          name,
          symbols: []
        };

        map.set(symbol.uri, file);
      }

      file.symbols.push(symbol);
    }

    return [...map.values()]
      .map((file) => ({
        ...file,
        symbols: [...file.symbols].sort((a, b) =>
          a.name.localeCompare(b.name)
        )
      }))
      .sort((a, b) =>
        a.name.localeCompare(b.name)
      );
  });

  const includeSymbolCount = $derived(
    includeFiles.reduce(
      (total, file) => total + file.symbols.length,
      0
    )
  );

  /**
   * Создаёт Node по символу из Include Index.
   *
   * Native использует native ABI.
   * Обычная Pawn Function использует user function ABI.
   */
  function placeIncludeSymbol(
    symbol: PawnWorkspaceIncludeSymbol
  ): void {
    const kind = getIncludeSymbolKind(symbol.kind);

    if (
      kind !== 'Native' &&
      kind !== 'Function' &&
      kind !== 'Forward'
    ) {
      return;
    }

    addNativeCall(
      symbol.name,
      symbol.return_type,
      symbol.params.map((parameter) => ({
        name: parameter.name,
        type_hint: parameter.type_hint,
        is_ref: parameter.is_ref,
        is_const: parameter.is_const,
        is_variadic: parameter.is_variadic
      })),
      worldX,
      worldY,
      kind === 'Native' ? 'native' : 'function'
    );

    onClose();
  }

  // ==========================================================================
  // NODE PLACEMENT
  // ==========================================================================

  /**
   * Создаёт встроенную Samp Engine Node
   * или вставляет совместимую Node прямо в Wire.
   */
  function place(kind: string): void {
    if (connectionId) {
      const inserted = insertNodeIntoConnection(
        connectionId,
        kind,
        worldX,
        worldY
      );

      // Если Wire изменился, меню остаётся открытым.
      if (!inserted) {
        return;
      }

      onClose();
      return;
    }

    addNodeFromTemplate(
      kind,
      worldX,
      worldY
    );

    onClose();
  }

  function placeGet(id: string): void {
    addVariableGet(id, worldX, worldY);
    onClose();
  }

  function placeSet(id: string): void {
    addVariableSet(id, worldX, worldY);
    onClose();
  }

  function placeCall(id: string): void {
    addFunctionCall(id, worldX, worldY);
    onClose();
  }

  // ==========================================================================
  // PROJECT VARIABLES / FUNCTIONS
  // ==========================================================================

  const filteredVars = $derived(
    $project.globals.filter((variable) => {
      if (!q) {
        return true;
      }

      return (
        variable.name.toLowerCase().includes(q) ||
        variable.type.toLowerCase().includes(q)
      );
    })
  );

  const filteredFns = $derived(
    $project.functions.filter((fn) =>
      !q || fn.name.toLowerCase().includes(q)
    )
  );
</script>

<div
  class="menu"
  role="menu"
  aria-label="Blueprint node menu"
  tabindex="-1"
  bind:this={menuElement}
  style={`left: ${menuPosition.x}px; top: ${menuPosition.y}px;`}
  onkeydown={handleMenuKeydown}
  onpointerdown={(event) => event.stopPropagation()}
>

  <div class="search">
    <Search size={14} strokeWidth={2} />
    <input
      bind:this={searchEl}
      bind:value={query}
      placeholder={connectionId
        ? 'Поиск совместимых узлов…'
        : 'Поиск узлов, событий, функций…'}
      onkeydown={handleSearchKeydown}
    />
  </div>

  <!-- ====================================================================== -->
  <!-- WIRE ASSISTANT TOOLS                                                   -->
  <!-- ====================================================================== -->

  {#if connectionId}
    <div class="wire-tools">
      <div class="wire-tools-title">
        Инструменты соединения
      </div>

      <button
        type="button"
        class="wire-action"
        onclick={() => {
          onSelectConnected?.(connectionId);
        }}
      >
        Выбрать всю связанную цепочку
      </button>

      <div class="wire-reconnect">
        <button
          type="button"
          class="wire-action"
          onclick={() => {
            onReconnect?.(
              connectionId,
              'source'
            );
          }}
        >
          Переподключить источник
        </button>

        <button
          type="button"
          class="wire-action"
          onclick={() => {
            onReconnect?.(
              connectionId,
              'target'
            );
          }}
        >
          Переподключить получатель
        </button>
      </div>

      <button
        type="button"
        class="wire-action danger"
        onclick={() => {
          onDeleteConnection?.(connectionId);
        }}
      >
        Удалить это соединение
      </button>

      <div class="wire-tools-hint">
        Новый узел будет вставлен между исходными пинами.
        Совместимость определяется по типу данных.
      </div>

      <div class="wire-tools-title">
        Совместимые узлы
      </div>
    </div>

    {#if groups.length === 0}
      <div class="empty wire-empty">
        Нет совместимых узлов для этого типа соединения.
      </div>
    {/if}
  {/if}

  {#each [...byCategory.entries()] as [cat, subs]}
    {@const Icon = catIcons[cat] ?? Box}
    {@const col = CATEGORY_COLORS[cat] ?? '#888'}
    {@const catKey = `cat:${cat}`}
    <button class="cat" onclick={() => toggle(catKey)} style="--cc: {col}">
      {#if isOpen(catKey)}
        <ChevronDown size={13} strokeWidth={2} />
      {:else}
        <ChevronRight size={13} strokeWidth={2} />
      {/if}
      <span class="cat-icon"><Icon size={13} strokeWidth={2} /></span>
      <span>{cat}</span>
      <span class="dot" style="background: {col}"></span>
    </button>

    {#if isOpen(catKey)}
      {#each subs as g}
        {@const subKey = `sub:${cat}:${g.subcategory}`}
        <button class="sub" onclick={() => toggle(subKey)}>
          {#if isOpen(subKey)}
            <ChevronDown size={12} strokeWidth={2} />
          {:else}
            <ChevronRight size={12} strokeWidth={2} />
          {/if}
          <span>{g.subcategory}</span>
          <span class="count">{g.items.length}</span>
        </button>
        {#if isOpen(subKey)}
          {#each g.items as t}
            <button class="item" onclick={() => place(t.kind)} style="--ic: {t.color ?? col}">
              <span class="ibar"></span>
              {t.title}
            </button>
          {/each}
        {/if}
      {/each}
    {/if}
  {/each}

  {#if !connectionId}

  <!-- Variables -->
  

  <!-- ====================================================================== -->
  <!-- RUST PAWN INCLUDE LIBRARY                                             -->
  <!-- ====================================================================== -->

  {#if !connectionId}
    <section class="include-library">
      <div class="include-library-heading">
        <span class="include-library-icon">
          <BookOpen size={13} strokeWidth={2} />
        </span>

        <span>Подключённые Includes</span>

        <span class="include-library-count">
          {includeSymbolCount}
        </span>
      </div>

      {#if includeLoading}
        <div class="include-library-status">
          <span class="include-loading-indicator"></span>
          Индексация Pawn Include Index...
        </div>

      {:else if includeError}
        <div class="include-library-error">
          {includeError}
        </div>

      {:else if includeFiles.length === 0}
        <div class="include-library-empty">
          {q
            ? 'Подходящие функции не найдены.'
            : 'В активном Pawn Workspace нет вызываемых символов из .inc.'}
        </div>

      {:else}
        {#each includeFiles as file (file.uri)}
          {@const fileKey = `include:${file.uri}`}

          <button
            type="button"
            class="cat include-file"
            class:include-file-open={isOpen(fileKey, false)}
            onclick={() => toggle(fileKey, false)}
            title={file.uri}
          >
            {#if isOpen(fileKey, false)}
              <ChevronDown size={13} strokeWidth={2} />
            {:else}
              <ChevronRight size={13} strokeWidth={2} />
            {/if}

            <span class="cat-icon">
              <Box size={13} strokeWidth={2} />
            </span>

            <span class="include-file-name">
              {file.name}
            </span>

            <span class="count">
              {file.symbols.length}
            </span>
          </button>

          {#if isOpen(fileKey, false)}
            {#each file.symbols as symbol (`${symbol.uri}:${symbol.name}:${symbol.kind}:${symbol.selection_range.start.line}`)}
              {@const symbolKind = getIncludeSymbolKind(symbol.kind)}

              <button
                type="button"
                class="item include-item"
                class:include-native={symbolKind === 'Native'}
                class:include-function={
                  symbolKind === 'Function' || symbolKind === 'Forward'
                }
                onclick={() => placeIncludeSymbol(symbol)}
                title={symbol.detail ?? symbol.name}
              >
                <span
                  class="ibar"
                  style={`--ic: ${symbolKind === 'Native' ? '#5b9cff' : '#a78bfa'}`}
                ></span>

                <span class="include-symbol-name">
                  {symbol.name}
                </span>

                <span class="type-tag">
                  {symbolKind === 'Native'
                    ? 'NATIVE'
                    : symbolKind === 'Forward'
                      ? 'FORWARD'
                      : 'FUNCTION'}
                </span>
              </button>
            {/each}
          {/if}
        {/each}
      {/if}
    </section>
  {/if}

  <button class="cat" onclick={() => toggle('cat:Variables')} style="--cc: {CATEGORY_COLORS.Variables}">
    {#if isOpen('cat:Variables')}
      <ChevronDown size={13} strokeWidth={2} />
    {:else}
      <ChevronRight size={13} strokeWidth={2} />
    {/if}
    <span class="cat-icon"><Variable size={13} strokeWidth={2} /></span>
    <span>Variables</span>
    <span class="dot" style="background: {CATEGORY_COLORS.Variables}"></span>
  </button>
  {#if isOpen('cat:Variables')}
    {#each filteredVars as v}
      <button class="item" onclick={() => placeGet(v.id)} style="--ic: {PIN_COLORS[v.type]}">
        <span class="ibar"></span>
        Get {v.name}
        <span class="type-tag" style="color: {PIN_COLORS[v.type]}">{v.type}</span>
      </button>
      <button class="item dim" onclick={() => placeSet(v.id)} style="--ic: {PIN_COLORS[v.type]}">
        <span class="ibar"></span>
        Set {v.name}
      </button>
    {/each}
    {#if filteredVars.length === 0}
      <div class="empty">Нет переменных</div>
    {/if}
  {/if}

  <!-- Functions -->
  <button class="cat" onclick={() => toggle('cat:Functions')} style="--cc: {CATEGORY_COLORS.Functions}">
    {#if isOpen('cat:Functions')}
      <ChevronDown size={13} strokeWidth={2} />
    {:else}
      <ChevronRight size={13} strokeWidth={2} />
    {/if}
    <span class="cat-icon"><FunctionSquare size={13} strokeWidth={2} /></span>
    <span>Functions</span>
    <span class="dot" style="background: {CATEGORY_COLORS.Functions}"></span>
  </button>
    {#if isOpen('cat:Functions')}
      {#each filteredFns as f}
        <button class="item" onclick={() => placeCall(f.id)} style="--ic: {CATEGORY_COLORS.Functions}">
          <span class="ibar"></span>
          {f.name}
        </button>
      {/each}
      {#if filteredFns.length === 0}
        <div class="empty">Нет функций</div>
      {/if}
    {/if}
  {/if}
</div>

<style>
  /* ========================================================================
     WIRE ASSISTANT TOOLS
     ======================================================================== */

  .wire-tools {
    display: flex;
    flex-direction: column;
    gap: 5px;

    padding: 8px 7px 10px;
    margin-bottom: 5px;

    border: 1px solid #39485c;
    border-radius: 8px;

    background: rgba(54, 75, 101, 0.12);
  }

  .wire-tools-title {
    padding: 3px 4px;

    color: #a9bfd9;

    font-size: 9px;
    font-weight: 800;

    text-transform: uppercase;
    letter-spacing: 0.75px;
  }

  .wire-action {
    display: flex;
    align-items: center;

    width: 100%;

    padding: 7px 9px;

    border: 1px solid transparent;
    border-radius: 6px;

    background: transparent;

    color: #c5d0df;

    font-size: 11.5px;
    font-weight: 550;

    text-align: left;
  }

  .wire-action:hover {
    background: #29394c;
    border-color: #435b76;
    color: #ffffff;
  }

  .wire-reconnect {
    display: grid;
    grid-template-columns: 1fr;
    gap: 3px;
  }

  .wire-action.danger {
    color: #e58b8b;
  }

  .wire-action.danger:hover {
    background: rgba(220, 65, 65, 0.14);
    border-color: rgba(220, 65, 65, 0.3);
    color: #ffaaaa;
  }

  .wire-tools-hint {
    padding: 5px 4px 8px;

    color: #78889d;

    font-size: 10px;
    line-height: 1.45;
  }

  .wire-empty {
    padding: 9px 10px;

    color: #8995a5;

    line-height: 1.5;
  }

  .menu {
    position: fixed;
    z-index: 200;

    display: flex;
    flex-direction: column;

    width: 350px;
    min-width: 290px;
    max-width: min(390px, calc(100vw - 16px));

    max-height: min(620px, calc(100vh - 16px));

    overflow-x: hidden;
    overflow-y: auto;

    overscroll-behavior: contain;

    background: #1a1e26;

    border: 1px solid #2e3542;
    border-radius: 12px;

    box-shadow:
      0 16px 48px rgba(0, 0, 0, 0.55),
      0 2px 8px rgba(0, 0, 0, 0.24);

    padding: 7px;

    scrollbar-width: thin;
    scrollbar-color: #3b4658 transparent;
  }

  .menu::-webkit-scrollbar {
    width: 7px;
  }

  .menu::-webkit-scrollbar-thumb {
    background: #3b4658;
    border-radius: 10px;
  }

  .search {
    position: sticky;
    top: 0;
    z-index: 5;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    margin-bottom: 4px;
    background: #12151a;
    border: 1px solid #2e3542;
    border-radius: 8px;
    color: #8f96a3;
  }
  .search input {
    flex: 1;
    border: none;
    background: transparent;
    color: #e8eaef;
    font-size: 13px;
    outline: none;
    min-width: 0;
  }
  .search input::placeholder { color: #5c6573; }
  .cat {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 7px 10px;
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.4px;
    color: #8f96a3;
    text-align: left;
    border-radius: 6px;
  }
  .cat:hover { background: #222833; color: #e8eaef; }
  .cat-icon { color: var(--cc); display: grid; place-items: center; }
  .dot { width: 6px; height: 6px; border-radius: 50%; margin-left: auto; }
  .sub {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 6px 10px 6px 22px;
    font-size: 11.5px;
    font-weight: 600;
    color: #a0a6b0;
    text-align: left;
    border-radius: 6px;
  }
  .sub:hover { background: #222833; color: #e8eaef; }
  .count {
    margin-left: auto;
    font-size: 10px;
    color: #5c6573;
    background: #12151a;
    padding: 1px 6px;
    border-radius: 8px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 10px 6px 36px;
    font-size: 12.5px;
    color: #e8eaef;
    text-align: left;
    border-radius: 6px;
  }
  .item:hover { background: #ff7a2f; color: #0c0e12; }
  .item:hover .type-tag { color: #0c0e12 !important; opacity: 0.7; }
  .item.dim { color: #8f96a3; }
  .ibar {
    width: 3px;
    height: 14px;
    border-radius: 2px;
    background: var(--ic);
    flex-shrink: 0;
  }
  .type-tag {
    margin-left: auto;
    font-size: 10px;
    font-weight: 600;
    text-transform: uppercase;
  }
  .empty { padding: 6px 10px 6px 36px; font-size: 11.5px; color: #5c6573; }

  /* ========================================================================
     PAWN INCLUDE LIBRARY
     ======================================================================== */

  .include-library {
    display: flex;
    flex-direction: column;

    gap: 3px;

    margin: 7px 0 8px;
    padding: 7px 5px 5px;

    background: rgba(91, 156, 255, 0.045);

    border: 1px solid rgba(91, 156, 255, 0.13);
    border-radius: 8px;
  }

  .include-library-heading {
    display: flex;
    align-items: center;

    gap: 7px;

    padding: 4px 7px 7px;

    color: #a9bfd9;

    font-size: 9px;
    font-weight: 800;

    text-transform: uppercase;
    letter-spacing: 0.65px;
  }

  .include-library-icon {
    display: grid;
    place-items: center;

    color: #7eafff;
  }

  .include-library-count {
    display: grid;
    place-items: center;

    min-width: 20px;
    height: 17px;

    padding: 0 5px;

    margin-left: auto;

    color: #9dc5ff;

    background: rgba(91, 156, 255, 0.13);

    border: 1px solid rgba(91, 156, 255, 0.2);
    border-radius: 5px;

    font-size: 9px;
  }

  .include-library-status,
  .include-library-empty,
  .include-library-error {
    padding: 8px 9px;

    color: #8795a8;

    font-size: 10px;
    line-height: 1.5;
  }

  .include-library-error {
    color: #e58b8b;
  }

  .include-loading-indicator {
    display: inline-block;

    width: 7px;
    height: 7px;

    margin-right: 7px;

    background: #7eafff;

    border-radius: 50%;

    box-shadow: 0 0 8px rgba(91, 156, 255, 0.55);

    animation: includePulse 1s ease-in-out infinite alternate;
  }

  @keyframes includePulse {
    from {
      opacity: 0.35;
    }

    to {
      opacity: 1;
    }
  }

  .include-file {
    min-height: 31px;

    color: #aabbd2;
  }

  .include-file-open {
    color: #e0eaff;
    background: rgba(91, 156, 255, 0.08);
  }

  .include-file .cat-icon {
    color: #7eafff;
  }

  .include-file-name {
    min-width: 0;

    overflow: hidden;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .include-item {
    min-height: 29px;

    padding-left: 35px;

    text-transform: none;
  }

  /* Подсветка Native-функций из Pawn Includes. */
  .include-item.include-native:hover {
    background: rgba(91, 156, 255, 0.2);
    color: #eaf3ff;
  }

  /* Подсветка обычных Pawn-функций из Pawn Includes. */
  .include-item.include-function:hover {
    background: rgba(167, 139, 250, 0.2);
    color: #f0eaff;
  }

  .include-symbol-name {
    min-width: 0;

    overflow: hidden;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .include-item .type-tag {
    flex-shrink: 0;

    color: #8395ad;

    font-size: 8px;
    letter-spacing: 0.35px;
  }

</style>