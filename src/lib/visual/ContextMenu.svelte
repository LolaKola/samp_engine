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
    currentView,
    getInsertableNodeKinds,
    insertNodeIntoConnection,
    project
  } from './store';

  import { addArrayOperation, type ArrayOperationKind } from '$lib/features/visual/commands/variables';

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

  // Сразу используем точку открытия: меню не должно мигать из угла экрана.
  let menuPosition = $state<{ x: number; y: number }>({ x, y });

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

  // Координаты не сбрасываются во время поиска: список скроллится внутри панели.
  $effect(() => {
    const requestedX = x;
    const requestedY = y;
    let cancelled = false;

    const updatePosition = async (): Promise<void> => {
      await tick();
      if (cancelled || !menuElement) return;
      const rect = menuElement.getBoundingClientRect();
      const viewportWidth = document.documentElement.clientWidth;
      const viewportHeight = document.documentElement.clientHeight;
      menuPosition = {
        x: Math.min(Math.max(8, requestedX), Math.max(8, viewportWidth - rect.width - 8)),
        y: Math.min(Math.max(8, requestedY), Math.max(8, viewportHeight - rect.height - 8))
      };
    };

    void updatePosition();
    window.addEventListener('resize', updatePosition);
    return () => {
      cancelled = true;
      window.removeEventListener('resize', updatePosition);
    };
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

  // Единый набор иконок для всех верхнеуровневых категорий Blueprint.
  const catIcons: Record<string, typeof Box> = {
    'samp.inc': Cpu,
    'Samp Engine': Cpu,
    Variables: Variable,
    Functions: FunctionSquare,
    Array: Box,
    "Include's": BookOpen
  };

  // Подкатегории тоже получают визуальный маркер.
  const subcategoryIcons: Record<string, typeof Box> = {
    Events: Cpu,
    Players: Variable,
    Debug: BookOpen,
    Flow: Box,
    Math: Box,
    String: BookOpen,
    Array: Box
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

  // Доступные цели: globals + locals только текущего Function Graph.
  const availableArrays = $derived.by(() => {
    const locals = $project.functions
      .filter((fn) => fn.id === $currentView)
      .flatMap((fn) => fn.localVariables);
    return [...$project.globals, ...locals].filter(
      (variable) => Number.isInteger(variable.arrayCapacity) && (variable.arrayCapacity ?? 0) > 0
    );
  });

  const arrayOperations: {
    id: ArrayOperationKind;
    title: string;
    group: string;
    mode: 'EXEC' | 'PURE';
  }[] = [
    {id:'add',title:'Add',group:'Mutation',mode:'EXEC'},
    {id:'add_unique',title:'Add Unique',group:'Mutation',mode:'EXEC'},
    {id:'insert',title:'Insert',group:'Mutation',mode:'EXEC'},
    {id:'set',title:'Set',group:'Mutation',mode:'EXEC'},
    {id:'remove_at',title:'Remove At',group:'Mutation',mode:'EXEC'},
    {id:'remove_value',title:'Remove Item',group:'Mutation',mode:'EXEC'},
    {id:'clear',title:'Clear',group:'Mutation',mode:'EXEC'},
    {id:'swap',title:'Swap',group:'Algorithms',mode:'EXEC'},
    {id:'reverse',title:'Reverse',group:'Algorithms',mode:'EXEC'},
    {id:'shuffle',title:'Shuffle',group:'Algorithms',mode:'EXEC'},
    {id:'get',title:'Get',group:'Access',mode:'PURE'},
    {id:'length',title:'Length',group:'Access',mode:'PURE'},
    {id:'is_valid_index',title:'Is Valid Index',group:'Access',mode:'PURE'},
    {id:'contains',title:'Contains',group:'Search',mode:'PURE'},
    {id:'find_index',title:'Find Index',group:'Search',mode:'PURE'},
    {id:'random_index',title:'Random Index',group:'Search',mode:'PURE'}
  ];

  const visibleArrayOperations = $derived.by(() => {
    if (!q || q === 'array') return arrayOperations;
    return arrayOperations.filter((operation) =>
      `${operation.title} ${operation.group} array ${operation.mode}`.toLowerCase().includes(q)
    );
  });

  let pendingArrayOperation = $state<ArrayOperationKind | null>(null);
  let arraySelectionError = $state('');

  function placeArray(variableId: string, operation: ArrayOperationKind): void {
    const nodeId = addArrayOperation(variableId, operation, worldX, worldY);
    if (!nodeId) {
      arraySelectionError = 'Не удалось создать Array Node. Проверьте активный граф и доступность массива.';
      return;
    }
    pendingArrayOperation = null;
    arraySelectionError = '';
    onClose();
  }

  function selectArrayOperation(operation: ArrayOperationKind): void {
    arraySelectionError = '';
    if (availableArrays.length === 1) {
      placeArray(availableArrays[0].id, operation);
      return;
    }
    pendingArrayOperation = operation;
  }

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
      'Math',
      'String'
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

    if (!connectionId && (!q || visibleArrayOperations.length > 0)) {
      result.set('Samp Engine', result.get('Samp Engine') ?? []);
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
    // Читаем только connectionId: изменение строки поиска не должно
    // перезапускать индексирование и пересоздавать Tauri-подписку.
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
              // Полный индекс загружается один раз.
              // Поиск выполняется локально через includeFiles.
              query: '',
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

  <div class="menu-heading">
    <div class="menu-heading-copy">
      <span class="menu-eyebrow">BLUEPRINT EDITOR</span>
      <strong>{connectionId ? 'Вставить узел в соединение' : 'Добавить узел'}</strong>
    </div>
    <kbd>ESC</kbd>
  </div>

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

  <div class="menu-content">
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
    {@const categoryNodeCount = subs.reduce((total, group) => total + group.items.length, 0) +
      (cat === 'Samp Engine' && !connectionId ? visibleArrayOperations.length : 0)}
    {@const categoryLabel = cat === 'samp.inc' ? 'SAMP' : cat}
    <button class="cat" onclick={() => toggle(catKey)} style="--cc: {col}">
      {#if isOpen(catKey)}
        <ChevronDown size={13} strokeWidth={2} />
      {:else}
        <ChevronRight size={13} strokeWidth={2} />
      {/if}
      <span class="cat-icon"><Icon size={13} strokeWidth={2} /></span>
      <span>{categoryLabel}</span>
      <span class="count category-count">{categoryNodeCount}</span>
      <span class="dot" style="background: {col}"></span>
    </button>

    {#if isOpen(catKey)}
      {#each subs as g}
        {@const subKey = `sub:${cat}:${g.subcategory}`}
        {@const SubcategoryIcon = subcategoryIcons[g.subcategory] ?? Box}
        <button class="sub" onclick={() => toggle(subKey)}>
          {#if isOpen(subKey)}
            <ChevronDown size={12} strokeWidth={2} />
          {:else}
            <ChevronRight size={12} strokeWidth={2} />
          {/if}
          <span class="sub-icon"><SubcategoryIcon size={12} strokeWidth={1.9} /></span>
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

    {#if cat === 'Samp Engine' && !connectionId}
      {@const arraySubKey = 'sub:Samp Engine:Array'}
      <button class="sub array-subcategory" onclick={() => {
        pendingArrayOperation = null;
        arraySelectionError = '';
        toggle(arraySubKey);
      }}>
        {#if isOpen(arraySubKey)}
          <ChevronDown size={12} strokeWidth={2} />
        {:else}
          <ChevronRight size={12} strokeWidth={2} />
        {/if}
        <span class="array-subcategory-icon"><Box size={12} strokeWidth={2} /></span>
        <span>Array</span>
        <span class="count">{visibleArrayOperations.length}</span>
      </button>

      {#if isOpen(arraySubKey)}
        {#if pendingArrayOperation}
          <div class="array-target-picker">
            <div class="array-target-heading">
              <span>Целевой массив · {arrayOperations.find((item) => item.id === pendingArrayOperation)?.title}</span>
              <button type="button" class="array-target-cancel" onclick={() => {
                pendingArrayOperation = null;
                arraySelectionError = '';
              }}>Назад</button>
            </div>
            {#if availableArrays.length === 0}
              <div class="array-target-empty">
                Создайте Blueprint Variable с Capacity больше нуля. Действия станут доступны после создания массива.
              </div>
            {:else}
              {#each availableArrays as array (array.id)}
                <button type="button" class="item array-target-item" onclick={() => {
                  if (pendingArrayOperation) placeArray(array.id, pendingArrayOperation);
                }} title={`${array.name}: ${array.type}[${array.arrayCapacity}]`}>
                  <span class="ibar"></span>
                  <span class="array-target-name">{array.name}</span>
                  <span class="type-tag">{array.type}[{array.arrayCapacity}]</span>
                </button>
              {/each}
            {/if}
            {#if arraySelectionError}
              <div class="array-target-error">{arraySelectionError}</div>
            {/if}
          </div>
        {:else}
          <div class="array-operation-list">
            {#each visibleArrayOperations as operation (operation.id)}
              <button type="button" class="item array-operation" style="--ic: #b58ad9"
                onclick={() => selectArrayOperation(operation.id)}
                title={`Создать функциональный Array Node: ${operation.title}`}>
                <span class="ibar"></span>
                <span>{operation.title}</span>
                <span class="array-operation-group">{operation.mode}</span>
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    {/if}
  {/each}

  {#if !connectionId}

  <!-- Variables -->
  

  <button class="cat" onclick={() => toggle('cat:Variables')} style="--cc: {CATEGORY_COLORS.Variables}">
    {#if isOpen('cat:Variables')}
      <ChevronDown size={13} strokeWidth={2} />
    {:else}
      <ChevronRight size={13} strokeWidth={2} />
    {/if}
    <span class="cat-icon"><Variable size={13} strokeWidth={2} /></span>
    <span>Variables</span>
    <span class="count">{filteredVars.length}</span>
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
    <span class="count">{filteredFns.length}</span>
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

  {#if !connectionId}
  <!-- ====================================================================== -->
  <!-- RUST PAWN INCLUDE LIBRARY                                             -->
  <!-- ====================================================================== -->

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

      {#if includeError && includeFiles.length === 0}
        <div class="include-library-error">
          {includeError}
        </div>

      {:else if includeFiles.length === 0 && includeLoading}
        <div class="include-library-status">
          <span class="include-loading-indicator"></span>
          Загрузка функций из .inc...
        </div>

      {:else if includeFiles.length === 0}
        <div class="include-library-empty">
          {q
            ? 'Подходящие функции не найдены.'
            : 'В активном Pawn Workspace нет вызываемых символов из .inc.'}
        </div>

      {:else}
        {#if includeLoading}
          <div class="include-library-refreshing">
            <span class="include-loading-indicator"></span>
            Обновление Include Index...
          </div>
        {/if}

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
</div>

<style>
  :global(:root) {
    --ctx-bg: #171b24;
    --ctx-panel: #1d2330;
    --ctx-panel-hover: #252e3d;
    --ctx-border: rgba(148, 163, 184, 0.16);
    --ctx-text: #e8edf5;
    --ctx-muted: #8793a6;
    --ctx-dim: #647187;
    --ctx-accent: #f08a4b;
    --ctx-blue: #79aaff;
  }

.array-operation-group {
    margin-left: auto;
    color: #77869b;
    font-size: 9px;
  }

  .menu {
    position: fixed;
    z-index: 200;
    display: flex;
    flex-direction: column;
    gap: 3px;
    width: 370px;
    min-width: 310px;
    max-width: min(420px, calc(100vw - 16px));
    height: min(760px, calc(100dvh - 16px));
    min-height: min(480px, calc(100dvh - 16px));
    max-height: calc(100dvh - 16px);
    box-sizing: border-box;
    padding: 10px;
    overflow: hidden;
    color: var(--ctx-text);
    background:
      radial-gradient(ellipse at 12% 0%, rgba(86, 126, 190, 0.12), transparent 42%),
      linear-gradient(155deg, #1d2430 0%, #171b24 55%, #151922 100%);
    border: 1px solid rgba(151, 170, 197, 0.2);
    border-radius: 14px;
    box-shadow:
      0 24px 70px rgba(0, 0, 0, 0.58),
      0 5px 16px rgba(0, 0, 0, 0.3),
      inset 0 1px 0 rgba(255, 255, 255, 0.035);
    scrollbar-width: thin;
    scrollbar-color: #3a4659 transparent;
    animation: contextMenuAppear 110ms ease-out;
  }

  .menu-content {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 3px;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
    scrollbar-gutter: stable;
    scrollbar-width: thin;
    scrollbar-color: #3a4659 transparent;
    contain: layout paint;
  }

  .menu-content::-webkit-scrollbar,
  .include-library::-webkit-scrollbar { width: 7px; }

  .menu-content::-webkit-scrollbar-thumb,
  .include-library::-webkit-scrollbar-thumb {
    background: #3a4659;
    border: 2px solid transparent;
    border-radius: 10px;
    background-clip: padding-box;
  }

  @keyframes contextMenuAppear {
    from { opacity: 0.72; }
    to { opacity: 1; }
  }

  .menu::-webkit-scrollbar { width: 7px; }
  .menu::-webkit-scrollbar-thumb {
    background: #3a4659;
    border: 2px solid transparent;
    border-radius: 10px;
    background-clip: padding-box;
  }

  .menu button {
    min-width: 0;
    border: 0;
    font: inherit;
    cursor: pointer;
  }

  .menu-heading {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 3px 4px 9px;
  }

  .menu-heading-copy {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .menu-eyebrow {
    color: #8493a8;
    font-size: 8px;
    font-weight: 800;
    letter-spacing: 1.15px;
  }

  .menu-heading-copy strong {
    color: #f1f5fb;
    font-size: 13px;
    font-weight: 750;
    letter-spacing: -0.15px;
  }

  .menu-heading kbd {
    flex-shrink: 0;
    padding: 3px 6px;
    color: #94a1b4;
    background: rgba(255, 255, 255, 0.045);
    border: 1px solid rgba(148, 163, 184, 0.17);
    border-radius: 5px;
    font: 700 9px/1.2 inherit;
  }

  .search {
    position: sticky;
    top: 0;
    z-index: 5;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 9px;
    flex-shrink: 0;
    min-height: 39px;
    padding: 0 11px;
    margin-bottom: 6px;
    color: #91a0b5;
    background: rgba(10, 14, 21, 0.78);
    border: 1px solid rgba(135, 157, 190, 0.2);
    border-radius: 9px;
    box-shadow: 0 3px 10px rgba(0, 0, 0, 0.12);
    backdrop-filter: blur(12px);
  }

  .search:focus-within {
    border-color: rgba(121, 170, 255, 0.58);
    box-shadow: 0 0 0 3px rgba(91, 145, 226, 0.1);
  }

  .search input {
    flex: 1;
    min-width: 0;
    padding: 8px 0;
    color: #edf2fa;
    background: transparent;
    border: 0;
    outline: none;
    font-size: 12px;
  }

  .search input::placeholder { color: #657187; }

  .cat {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 34px;
    padding: 7px 9px;
    color: #b6c1d1;
    background: transparent;
    border: 1px solid transparent !important;
    border-radius: 8px;
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 0.65px;
    text-align: left;
    text-transform: uppercase;
    transition: background 100ms ease, color 100ms ease, border-color 100ms ease;
  }

  .cat:hover {
    color: #f1f5fb;
    background: rgba(255, 255, 255, 0.045);
    border-color: rgba(148, 163, 184, 0.1) !important;
  }

  .cat-icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    color: var(--cc, #8ca4c4);
  }

  .sub-icon {
    display: inline-grid;
    place-items: center;
    flex-shrink: 0;
    color: #788da8;
  }

  .category-count {
    margin-left: auto;
  }

  .dot {
    width: 7px;
    height: 7px;
    margin-left: auto;
    border-radius: 50%;
    box-shadow: 0 0 9px color-mix(in srgb, var(--cc, #8ca4c4) 45%, transparent);
  }

  .sub {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    min-height: 30px;
    padding: 5px 9px 5px 25px;
    color: #91a0b4;
    background: transparent;
    border: 1px solid transparent !important;
    border-radius: 7px;
    font-size: 11px;
    font-weight: 650;
    text-align: left;
    transition: background 100ms ease, color 100ms ease;
  }

  .sub:hover {
    color: #dce5f2;
    background: rgba(255, 255, 255, 0.035);
  }

  .count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 21px;
    min-height: 18px;
    padding: 1px 6px;
    margin-left: auto;
    color: #8e9db2;
    background: rgba(8, 12, 19, 0.42);
    border: 1px solid rgba(148, 163, 184, 0.1);
    border-radius: 6px;
    font-size: 9px;
    font-weight: 750;
    font-variant-numeric: tabular-nums;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 32px;
    padding: 6px 9px 6px 39px;
    color: #d9e1ec;
    background: transparent;
    border: 1px solid transparent !important;
    border-radius: 7px;
    font-size: 11.5px;
    font-weight: 520;
    text-align: left;
    transition: background 100ms ease, color 100ms ease, border-color 100ms ease;
  }

  .item:hover {
    color: #fff;
    background: linear-gradient(90deg, rgba(240, 138, 75, 0.18), rgba(240, 138, 75, 0.07));
    border-color: rgba(240, 138, 75, 0.2) !important;
  }

  .item:focus-visible,
  .cat:focus-visible,
  .sub:focus-visible,
  .wire-action:focus-visible {
    outline: 2px solid rgba(121, 170, 255, 0.75);
    outline-offset: 1px;
  }

  .item.dim { color: #8e9aab; }
  .item.dim:hover { color: #e5ebf4; }

  .ibar {
    width: 3px;
    height: 15px;
    flex-shrink: 0;
    background: var(--ic, #7d91ac);
    border-radius: 3px;
    box-shadow: 0 0 8px color-mix(in srgb, var(--ic, #7d91ac) 35%, transparent);
  }

  .type-tag {
    flex-shrink: 0;
    margin-left: auto;
    color: #8d9bb0;
    font-size: 8px;
    font-weight: 800;
    letter-spacing: 0.45px;
    text-transform: uppercase;
  }

  .item:hover .type-tag { color: #dbe5f2; }

  .empty {
    padding: 9px 10px 9px 39px;
    color: #748197;
    font-size: 10.5px;
  }

  /* Панель действий для вставки узла в существующее соединение. */
  .wire-tools {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 9px;
    margin-bottom: 5px;
    background: rgba(85, 125, 180, 0.09);
    border: 1px solid rgba(112, 153, 210, 0.22);
    border-radius: 10px;
  }

  .wire-tools-title {
    padding: 3px 4px 5px;
    color: #9dbce5;
    font-size: 9px;
    font-weight: 850;
    letter-spacing: 0.8px;
    text-transform: uppercase;
  }

  .wire-action {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 8px 9px;
    color: #c6d3e5;
    background: transparent;
    border: 1px solid transparent !important;
    border-radius: 7px;
    font-size: 11px;
    font-weight: 550;
    text-align: left;
  }

  .wire-action:hover {
    color: #f5f8ff;
    background: rgba(113, 157, 218, 0.13);
    border-color: rgba(113, 157, 218, 0.2) !important;
  }

  .wire-reconnect {
    display: grid;
    grid-template-columns: 1fr;
    gap: 3px;
  }

  .wire-action.danger { color: #e9a0a0; }
  .wire-action.danger:hover {
    color: #ffd1d1;
    background: rgba(220, 65, 65, 0.13);
    border-color: rgba(220, 65, 65, 0.25) !important;
  }

  .wire-tools-hint {
    padding: 5px 4px 8px;
    color: #8292a8;
    font-size: 10px;
    line-height: 1.5;
  }

  .wire-empty {
    padding: 12px;
    color: #8795a8;
    line-height: 1.5;
  }

  /* Библиотека функций из активных Pawn Includes. */
  .include-library {
    display: flex;
    flex: 0 0 min(190px, 26dvh);
    flex-direction: column;
    gap: 3px;
    min-height: 78px;
    max-height: min(210px, 26dvh);
    padding: 8px 6px 6px;
    margin: auto 0 0;
    overflow: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
    scrollbar-color: #3a4659 transparent;
    contain: layout paint;
    background: linear-gradient(145deg, rgba(83, 137, 215, 0.085), rgba(83, 137, 215, 0.025));
    border: 1px solid rgba(105, 157, 230, 0.19);
    border-radius: 10px;
  }

  .include-library-heading {
    position: sticky;
    top: -8px;
    z-index: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 7px 7px;
    color: #b4c9e8;
    font-size: 9px;
    font-weight: 850;
    letter-spacing: 0.7px;
    text-transform: uppercase;
  }

  .include-library-icon {
    display: grid;
    place-items: center;
    color: #82b4ff;
  }

  .include-library-count {
    display: grid;
    place-items: center;
    min-width: 22px;
    height: 18px;
    padding: 0 5px;
    margin-left: auto;
    color: #a9ccff;
    background: rgba(91, 156, 255, 0.13);
    border: 1px solid rgba(91, 156, 255, 0.2);
    border-radius: 6px;
    font-size: 9px;
    font-variant-numeric: tabular-nums;
  }

  .array-subcategory-icon {
    display: grid;
    place-items: center;
    color: #c5a1ed;
  }

  .array-subcategory { color: #c9b2e0; }

  .array-operation-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 2px 0 5px;
  }

  .array-operation {
    min-height: 31px;
    padding-left: 42px;
  }

  .array-operation-group {
    margin-left: auto;
    color: #9c87b3;
    font-size: 8px;
    font-weight: 850;
    letter-spacing: 0.6px;
  }

  .array-target-picker {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 5px 6px 7px 34px;
    margin: 2px 0 6px;
    background: rgba(181, 138, 217, 0.055);
    border: 1px solid rgba(181, 138, 217, 0.17);
    border-radius: 8px;
  }

  .array-target-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 3px;
    color: #cdb8e4;
    font-size: 9px;
    font-weight: 800;
  }

  .array-target-cancel {
    padding: 3px 6px;
    color: #aa96c2;
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(181, 138, 217, 0.18) !important;
    border-radius: 5px;
    font-size: 9px;
  }

  .array-target-item { min-height: 30px; padding-left: 8px; }

  .array-target-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .array-target-empty,
  .array-target-error {
    padding: 7px 5px;
    color: #9b8ba9;
    font-size: 10px;
    line-height: 1.45;
  }

  .array-target-error { color: #efa0a0; }

  .include-library-status,
  .include-library-empty,
  .include-library-error,
  .include-library-refreshing {
    padding: 8px 9px;
    color: #8797ad;
    font-size: 10px;
    line-height: 1.5;
  }

  .include-library-error { color: #efa0a0; }
  .include-library-refreshing { padding: 4px 9px 7px; color: #90b8ee; }

  .include-loading-indicator {
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 7px;
    background: #83b4ff;
    border-radius: 50%;
    box-shadow: 0 0 8px rgba(91, 156, 255, 0.45);
    animation: includePulse 900ms ease-in-out infinite alternate;
  }

  @keyframes includePulse {
    from { opacity: 0.4; }
    to { opacity: 1; }
  }

  .include-file {
    min-height: 33px;
    color: #b5c8e3;
  }

  .include-file-open {
    color: #e5efff;
    background: rgba(91, 156, 255, 0.09);
  }

  .include-file .cat-icon { color: #83b4ff; }

  .include-file-name,
  .include-symbol-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .include-item {
    min-height: 31px;
    padding-left: 37px;
    text-transform: none;
  }

  .include-item.include-native:hover {
    color: #edf5ff;
    background: rgba(91, 156, 255, 0.17);
    border-color: rgba(91, 156, 255, 0.2) !important;
  }

  .include-item.include-function:hover {
    color: #f2edff;
    background: rgba(167, 139, 250, 0.16);
    border-color: rgba(167, 139, 250, 0.2) !important;
  }

  .include-item .type-tag {
    color: #91a5c1;
    font-size: 8px;
  }

  @media (max-width: 520px) {
    .menu {
      width: calc(100vw - 16px);
      min-width: 0;
      height: calc(100dvh - 16px);
      min-height: min(420px, calc(100dvh - 16px));
      max-height: calc(100dvh - 16px);
    }

    .include-library {
      flex-basis: min(160px, 24dvh);
      max-height: min(180px, 24dvh);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .menu,
    .include-loading-indicator {
      animation: none;
    }

    .cat,
    .sub,
    .item {
      transition: none;
    }
  }
</style>
