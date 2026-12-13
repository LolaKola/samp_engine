
<script lang="ts">
  import { onMount } from 'svelte';
  import { get } from 'svelte/store';

  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';

  import {
    projectInfo
  } from '$lib/stores/project';

  import {
    activeModule,
    editorMode
  } from '$lib/stores/app';

  import {
    openPawnDocument
  } from '$lib/stores/pawnEditor';

  import PanelShell from '$lib/components/PanelShell.svelte';

  import BookOpen from '@lucide/svelte/icons/book-open';
  import FileCode from '@lucide/svelte/icons/file-code';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Search from '@lucide/svelte/icons/search';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import Code2 from '@lucide/svelte/icons/code-2';
  import Layers from '@lucide/svelte/icons/layers';

    import type {
        PawnWorkspaceIncludeSymbol,
        PawnWorkspaceIncludeSymbolsPage
    } from '$lib/visual/include-types';

  import {
    getIncludeSymbolKind,
    isPawnIncludeSymbol,
    includeUriToName,
    includeUriToPath,
    formatIncludeSignature
  } from '$lib/visual/include-types';

  // ==========================================================================
  // INCLUDE CATEGORIES
  // ==========================================================================

  type IncludeCategory =
    | 'Natives'
    | 'Functions'
    | 'Forwards'
    | 'Variables'
    | 'Constants'
    | 'Enums'
    | 'Enum Members'
    | 'Macros'
    | 'Other';

  const INCLUDE_CATEGORIES: IncludeCategory[] = [
    'Natives',
    'Functions',
    'Forwards',
    'Variables',
    'Constants',
    'Enums',
    'Enum Members',
    'Macros',
    'Other'
  ];

  type IncludeFileGroup = {
    uri: string;
    name: string;
    path: string;

    categories: Record<
      IncludeCategory,
      PawnWorkspaceIncludeSymbol[]
    >;
  };

  function createEmptyCategories(): Record<
    IncludeCategory,
    PawnWorkspaceIncludeSymbol[]
  > {
    return {
      Natives: [],
      Functions: [],
      Forwards: [],
      Variables: [],
      Constants: [],
      Enums: [],
      'Enum Members': [],
      Macros: [],
      Other: []
    };
  }

  /**
   * Преобразует Rust WorkspaceSymbolKind в категорию Browser.
   */
  function getIncludeCategory(
    kind: string
  ): IncludeCategory {
    const normalized = getIncludeSymbolKind(kind);

    switch (normalized) {
      case 'Native':
        return 'Natives';

      case 'Function':
        return 'Functions';

      case 'Forward':
        return 'Forwards';

      case 'Variable':
        return 'Variables';

      case 'Constant':
        return 'Constants';

      case 'Enum':
        return 'Enums';

      case 'EnumMember':
        return 'Enum Members';

      case 'Macro':
        return 'Macros';

      default:
        return 'Other';
    }
  }

  // ==========================================================================
  // REACTIVE STATE
  // ==========================================================================

  let includeSymbols = $state<PawnWorkspaceIncludeSymbol[]>([]);

  let loading = $state(false);

  let loadError = $state('');

  let search = $state('');

  let selectedSymbolKey = $state<string | null>(null);

  let expandedFiles = $state<Record<string, boolean>>({});

  let expandedCategories = $state<Record<string, boolean>>({});

  let loadRevision = 0;

  const normalizedSearch = $derived(
    search.trim().toLowerCase()
  );

  const selectedSymbol = $derived(
    includeSymbols.find(
      (symbol) => symbolKey(symbol) === selectedSymbolKey
    ) ?? null
  );

  const symbolCount = $derived(
    includeSymbols.length
  );

  // ==========================================================================
  // SYMBOL HELPERS
  // ==========================================================================

  function symbolKey(
    symbol: PawnWorkspaceIncludeSymbol
  ): string {
    return [
      symbol.uri,
      symbol.kind,
      symbol.name,
      symbol.selection_range.start.line,
      symbol.selection_range.start.character
    ].join('::');
  }

  function symbolKindLabel(
    symbol: PawnWorkspaceIncludeSymbol
  ): string {
    return getIncludeSymbolKind(symbol.kind);
  }

  function symbolLine(
    symbol: PawnWorkspaceIncludeSymbol
  ): number {
    return symbol.selection_range.start.line + 1;
  }

  function symbolDescription(
    symbol: PawnWorkspaceIncludeSymbol
  ): string {
    if (symbol.detail?.trim()) {
      return symbol.detail;
    }

    if (symbol.params.length > 0) {
      return formatIncludeSignature(symbol);
    }

    return symbol.name;
  }

  function categoryForSymbol(
    symbol: PawnWorkspaceIncludeSymbol
  ): IncludeCategory {
    return getIncludeCategory(symbol.kind);
  }

  // ==========================================================================
  // GROUPING
  // ==========================================================================

  /**
   * Группирует символы по полному URI файла.
   *
   * Не объединяем одноимённые файлы из разных директорий.
   */
  const groupedIncludes = $derived.by(() => {
    const map = new Map<string, IncludeFileGroup>();

    for (const symbol of includeSymbols) {
      if (!isPawnIncludeSymbol(symbol)) {
        continue;
      }

      let file = map.get(symbol.uri);

      if (!file) {
        file = {
          uri: symbol.uri,
          name: includeUriToName(symbol.uri),
          path: includeUriToPath(symbol.uri),
          categories: createEmptyCategories()
        };

        map.set(symbol.uri, file);
      }

      const category = categoryForSymbol(symbol);

      file.categories[category].push(symbol);
    }

    const query = normalizedSearch;

    return [...map.values()]
      .map((file) => {
        const fileMatches =
          query.length > 0 &&
          `${file.name} ${file.path}`
            .toLowerCase()
            .includes(query);

        const categories = createEmptyCategories();

        for (const category of INCLUDE_CATEGORIES) {
          categories[category] = file.categories[category].filter(
            (symbol) => {
              if (!query || fileMatches) {
                return true;
              }

              const searchText = [
                symbol.name,
                symbol.kind,
                symbol.detail ?? '',
                symbol.tag ?? '',
                ...symbol.params.map((parameter) => parameter.name)
              ]
                .join(' ')
                .toLowerCase();

              return searchText.includes(query);
            }
          );
        }

        return {
          ...file,
          categories
        };
      })
      .filter((file) =>
        INCLUDE_CATEGORIES.some(
          (category) => file.categories[category].length > 0
        )
      )
      .sort((a, b) =>
        a.name.localeCompare(b.name)
      );
  });

  const visibleSymbolCount = $derived(
    groupedIncludes.reduce((total, file) => {
      return total + INCLUDE_CATEGORIES.reduce(
        (fileTotal, category) =>
          fileTotal + file.categories[category].length,
        0
      );
    }, 0)
  );

  // ==========================================================================
  // TREE EXPANSION
  // ==========================================================================

  function isFileExpanded(uri: string): boolean {
    if (normalizedSearch) {
      return true;
    }

    return expandedFiles[uri] ?? true;
  }

  function toggleFile(uri: string): void {
    expandedFiles = {
      ...expandedFiles,
      [uri]: !isFileExpanded(uri)
    };
  }

  function isCategoryExpanded(
    uri: string,
    category: IncludeCategory
  ): boolean {
    if (normalizedSearch) {
      return true;
    }

    const key = `${uri}::${category}`;

    // Основные вызываемые функции открыты по умолчанию.
    const defaultOpen =
      category === 'Natives' ||
      category === 'Functions';

    return expandedCategories[key] ?? defaultOpen;
  }

  function toggleCategory(
    uri: string,
    category: IncludeCategory
  ): void {
    const key = `${uri}::${category}`;

    expandedCategories = {
      ...expandedCategories,
      [key]: !isCategoryExpanded(uri, category)
    };
  }

  // ==========================================================================
  // RUST WORKSPACE INDEX
  // ==========================================================================


  /**
   * Загружает все страницы Rust Include Index.
   *
   * Нет произвольного ограничения в 1000 символов.
   * При смене проекта или повторном обновлении устаревшие
   * ответы не могут перезаписать актуальные данные.
   */
  async function reloadIncludes(): Promise<void> {
    const info = get(projectInfo);

    if (!info) {
      loadRevision++;

      includeSymbols = [];
      selectedSymbolKey = null;

      loading = false;
      loadError = '';

      return;
    }

    const revision = ++loadRevision;
    const expectedRoot = info.root;

    const pageSize = 500;

    let offset = 0;
    let total = 0;

    const collected: PawnWorkspaceIncludeSymbol[] = [];

    loading = true;
    loadError = '';

    try {
      while (true) {
        const page = await invoke<PawnWorkspaceIncludeSymbolsPage>(
          'pawn_workspace_search_include_symbols',
          {
            query: '',
            offset,
            limit: pageSize
          }
        );

        // Отменяем устаревший результат сразу после каждого ответа.
        if (
          revision !== loadRevision ||
          get(projectInfo)?.root !== expectedRoot
        ) {
          return;
        }

        collected.push(...page.items);

        total = page.total;

        // Не допускаем бесконечный цикл при некорректном ответе.
        if (
          !page.has_more ||
          page.items.length === 0
        ) {
          break;
        }

        offset = page.offset + page.items.length;
      }

      if (
        revision !== loadRevision ||
        get(projectInfo)?.root !== expectedRoot
      ) {
        return;
      }

      includeSymbols = collected.filter(
        isPawnIncludeSymbol
      );

      if (
        selectedSymbolKey &&
        !includeSymbols.some(
          (symbol) => symbolKey(symbol) === selectedSymbolKey
        )
      ) {
        selectedSymbolKey = null;
      }

      // Важно: total — количество всех индексированных символов .inc,
      // а includeSymbols содержит все успешно загруженные страницы.
      if (includeSymbols.length < total) {
        console.warn(
          `Include Index вернул ${includeSymbols.length} из ${total} символов`
        );
      }
    } catch (error) {
      if (revision !== loadRevision) {
        return;
      }

      includeSymbols = [];

      loadError =
        error instanceof Error
          ? error.message
          : String(error);
    } finally {
      if (revision === loadRevision) {
        loading = false;
      }
    }
  }

  /**
   * Подписываемся на смену проекта и события Rust Workspace Watcher.
   */
  onMount(() => {
    let disposed = false;

    let unlisten: (() => void) | null = null;

    let observedRoot: string | null | undefined;

    const unsubscribeProject = projectInfo.subscribe((info) => {
      const nextRoot = info?.root ?? null;

      if (nextRoot !== observedRoot) {
        observedRoot = nextRoot;

        void reloadIncludes();
      }
    });

    void listen(
      'pawn-workspace-updated',
      () => {
        if (!disposed) {
          void reloadIncludes();
        }
      }
    )
      .then((dispose) => {
        if (disposed) {
          dispose();
        } else {
          unlisten = dispose;
        }
      })
      .catch((error: unknown) => {
        console.warn(
          'Не удалось подключить Pawn Workspace Watcher:',
          error
        );
      });

    return () => {
      disposed = true;

      unsubscribeProject();

      unlisten?.();
      unlisten = null;

      // Аннулируем незавершённые запросы.
      loadRevision++;
    };
  });

  // ==========================================================================
  // OPEN INCLUDE SOURCE
  // ==========================================================================

  /**
   * Открывает исходный .inc в Pawn Editor.
   *
   * Сам файл не изменяется. Используем штатный Pawn Document Store.
   */
  async function openIncludeSource(
    symbol: PawnWorkspaceIncludeSymbol
  ): Promise<void> {
    try {
      await openPawnDocument(
        includeUriToPath(symbol.uri)
      );

      editorMode.set('pawn');
      activeModule.set('editor');
    } catch (error) {
      loadError =
        `Не удалось открыть ${includeUriToName(symbol.uri)}: ` +
        String(error);
    }
  }
</script>

<PanelShell
  icon={BookOpen}
  title="Includes"
  subtitle="Функции, native, объявления и символы подключённых Pawn .inc"
>
  {#snippet actions()}
    <div class="includes-summary">
      <span>{groupedIncludes.length} файлов</span>
      <span class="summary-divider"></span>
      <span>{visibleSymbolCount} символов</span>
    </div>

    <button
      type="button"
      class="includes-refresh"
      onclick={() => void reloadIncludes()}
      disabled={loading}
      title="Обновить Pawn Include Index"
    >
      <RefreshCw size={14} />
      Обновить
    </button>
  {/snippet}

  <div class="includes-page">
    <!-- SEARCH -->
    <div class="includes-search">
      <Search size={15} strokeWidth={1.8} />

      <input
        bind:value={search}
        placeholder="Поиск Include, функций, native, констант..."
        spellcheck="false"
      />

      {#if search}
        <button
          type="button"
          class="search-clear"
          onclick={() => search = ''}
          title="Очистить поиск"
        >
          ×
        </button>
      {/if}
    </div>

    {#if loadError}
      <div class="includes-error">
        {loadError}
      </div>
    {/if}

    <div class="includes-workspace">
      <!-- INCLUDE TREE -->
      <section class="includes-tree">
        {#if loading && includeSymbols.length === 0}
          <div class="includes-empty">
            <span class="include-spinner"></span>
            <strong>Индексация Includes</strong>
            <span>Получаем символы из Rust Pawn Workspace.</span>
          </div>

        {:else if !$projectInfo}
          <div class="includes-empty">
            <BookOpen size={28} />
            <strong>Проект не открыт</strong>
            <span>Открой проект, чтобы увидеть его Include-файлы.</span>
          </div>

        {:else if groupedIncludes.length === 0}
          <div class="includes-empty">
            <Search size={25} />
            <strong>
              {normalizedSearch
                ? 'Ничего не найдено'
                : 'Include-файлы не найдены'}
            </strong>
            <span>
              {normalizedSearch
                ? 'Измени поисковый запрос.'
                : 'Проверь #include и пути include в настройках проекта.'}
            </span>
          </div>

        {:else}
          {#each groupedIncludes as file (file.uri)}
            <section class="include-file">
              <button
                type="button"
                class="include-file-header"
                class:expanded={isFileExpanded(file.uri)}
                onclick={() => toggleFile(file.uri)}
                title={file.path}
              >
                {#if isFileExpanded(file.uri)}
                  <ChevronDown size={14} />
                {:else}
                  <ChevronRight size={14} />
                {/if}

                <FileCode size={16} />

                <span class="include-file-name">
                  {file.name}
                </span>

                <span class="include-file-count">
                  {INCLUDE_CATEGORIES.reduce(
                    (total, category) =>
                      total + file.categories[category].length,
                    0
                  )}
                </span>
              </button>

              {#if isFileExpanded(file.uri)}
                <div class="include-file-content">
                  {#each INCLUDE_CATEGORIES as category (category)}
                    {@const items = file.categories[category]}

                    {#if items.length > 0}
                      <div class="include-category">
                        <button
                          type="button"
                          class="include-category-header"
                          onclick={() => toggleCategory(file.uri, category)}
                        >
                          {#if isCategoryExpanded(file.uri, category)}
                            <ChevronDown size={12} />
                          {:else}
                            <ChevronRight size={12} />
                          {/if}

                          <span>{category}</span>

                          <span class="category-count">
                            {items.length}
                          </span>
                        </button>

                        {#if isCategoryExpanded(file.uri, category)}
                          <div class="include-symbol-list">
                            {#each items as symbol (symbolKey(symbol))}
                              <button
                                type="button"
                                class="include-symbol"
                                class:selected={selectedSymbolKey === symbolKey(symbol)}
                                onclick={() => selectedSymbolKey = symbolKey(symbol)}
                                title={symbol.detail ?? symbol.name}
                              >
                                <span class="symbol-indicator"></span>

                                <span class="symbol-name">
                                  {symbol.name}
                                </span>

                                {#if symbol.params.length > 0}
                                  <span class="symbol-params">
                                    {symbol.params.length}
                                  </span>
                                {/if}

                                <span class="symbol-line">
                                  L{symbolLine(symbol)}
                                </span>
                              </button>
                            {/each}
                          </div>
                        {/if}
                      </div>
                    {/if}
                  {/each}
                </div>
              {/if}
            </section>
          {/each}
        {/if}
      </section>

      <!-- SYMBOL INSPECTOR -->
      <aside class="include-inspector">
        {#if selectedSymbol}
          <div class="inspector-header">
            <div class="inspector-icon">
              <Code2 size={19} />
            </div>

            <div class="inspector-heading">
              <span class="inspector-kind">
                {symbolKindLabel(selectedSymbol)}
              </span>

              <h3>{selectedSymbol.name}</h3>
            </div>
          </div>

          <div class="inspector-section">
            <span class="inspector-label">Include</span>

            <div class="inspector-file">
              <FileCode size={14} />

              <span title={includeUriToPath(selectedSymbol.uri)}>
                {includeUriToName(selectedSymbol.uri)}
              </span>
            </div>
          </div>

          <div class="inspector-section">
            <span class="inspector-label">Сигнатура</span>

            <code class="signature">
              {selectedSymbol.params.length > 0
                ? formatIncludeSignature(selectedSymbol)
                : selectedSymbol.name}
            </code>
          </div>

          <div class="inspector-metadata">
            <div class="metadata-row">
              <span>Возвращаемый тип</span>
              <strong>{selectedSymbol.return_type}</strong>
            </div>

            {#if selectedSymbol.tag}
              <div class="metadata-row">
                <span>Pawn Tag</span>
                <strong>{selectedSymbol.tag}</strong>
              </div>
            {/if}

            <div class="metadata-row">
              <span>Размерность</span>
              <strong>{selectedSymbol.dimensions}</strong>
            </div>

            <div class="metadata-row">
              <span>Положение</span>
              <strong>
                {symbolLine(selectedSymbol)}:
                {selectedSymbol.selection_range.start.character + 1}
              </strong>
            </div>

            <div class="metadata-row">
              <span>Состояние</span>
              <strong>
                {selectedSymbol.is_definition
                  ? 'Definition'
                  : 'Declaration'}
              </strong>
            </div>
          </div>

          {#if selectedSymbol.detail}
            <div class="inspector-section">
              <span class="inspector-label">Описание</span>
              <p class="inspector-description">
                {selectedSymbol.detail}
              </p>
            </div>
          {/if}

          {#if selectedSymbol.params.length > 0}
            <div class="inspector-section">
              <div class="inspector-section-heading">
                <span class="inspector-label">Параметры</span>

                <span class="parameter-count">
                  {selectedSymbol.params.length}
                </span>
              </div>

              <div class="parameter-list">
                {#each selectedSymbol.params as parameter (`${parameter.name}:${parameter.type_hint}`)}
                  <div class="parameter-row">
                    <div class="parameter-main">
                      <strong>{parameter.name}</strong>

                      {#if parameter.is_variadic}
                        <span class="parameter-flag">VARARGS</span>
                      {:else if parameter.is_ref}
                        <span class="parameter-flag output">REF / OUT</span>
                      {:else if parameter.is_const}
                        <span class="parameter-flag">CONST</span>
                      {/if}
                    </div>

                    <span class="parameter-type">
                      {parameter.tag ?? parameter.type_hint}
                      {#if parameter.dimensions > 0}
                        {'[]'.repeat(parameter.dimensions)}
                      {/if}
                    </span>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <button
            type="button"
            class="open-include-source"
            onclick={() => void openIncludeSource(selectedSymbol)}
          >
            <ExternalLink size={14} />
            Открыть исходный .inc
          </button>

        {:else}
          <div class="inspector-empty">
            <Layers size={30} />

            <strong>Symbol Inspector</strong>

            <span>
              Выбери функцию, native, переменную или другой символ,
              чтобы посмотреть его описание и параметры.
            </span>
          </div>
        {/if}
      </aside>
    </div>
  </div>
</PanelShell>

<style>
  .includes-page {
    display: flex;
    flex-direction: column;

    flex: 1;
    min-height: 0;

    gap: 12px;
  }

  .includes-summary {
    display: flex;
    align-items: center;

    gap: 8px;

    color: var(--text-muted);

    font-size: 10px;
    font-weight: 600;
  }

  .summary-divider {
    width: 1px;
    height: 12px;

    background: var(--border-soft);
  }

  .includes-refresh {
    display: inline-flex;
    align-items: center;
    justify-content: center;

    gap: 7px;

    min-height: 32px;
    padding: 0 10px;

    color: var(--text-primary);

    background: var(--bg-elevated);

    border: 1px solid var(--border-soft);
    border-radius: 7px;

    font-size: 11px;
    font-weight: 600;
  }

  .includes-refresh:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--bg-hover);
  }

  .includes-refresh:disabled {
    opacity: 0.55;
    cursor: wait;
  }

  .includes-search {
    display: flex;
    align-items: center;

    gap: 9px;

    min-height: 39px;
    padding: 0 12px;

    color: var(--text-muted);

    background: var(--bg-panel);

    border: 1px solid var(--border-soft);
    border-radius: 8px;
  }

  .includes-search:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .includes-search input {
    flex: 1;
    min-width: 0;

    color: var(--text-primary);

    background: transparent;
    border: 0;
    outline: none;

    font-size: 12px;
  }

  .includes-search input::placeholder {
    color: var(--text-muted);
  }

  .search-clear {
    width: 23px;
    height: 23px;

    display: grid;
    place-items: center;

    color: var(--text-muted);

    background: transparent;
    border-radius: 5px;

    font-size: 19px;
  }

  .search-clear:hover {
    color: var(--text-primary);
    background: var(--bg-hover);
  }

  .includes-error {
    padding: 9px 12px;

    color: var(--danger);

    background: var(--danger-soft);

    border: 1px solid rgba(239, 98, 104, 0.2);
    border-radius: 7px;

    font-size: 11px;
  }

  .includes-workspace {
    display: grid;

    grid-template-columns: minmax(0, 1fr) minmax(270px, 330px);

    flex: 1;
    min-height: 0;

    gap: 12px;
  }

  .includes-tree,
  .include-inspector {
    min-width: 0;
    min-height: 0;

    overflow: auto;

    background: var(--bg-panel);

    border: 1px solid var(--border-soft);
    border-radius: 9px;

    scrollbar-width: thin;
  }

  .includes-tree {
    padding: 7px;
  }

  .include-file {
    margin-bottom: 5px;
  }

  .include-file-header {
    display: flex;
    align-items: center;

    width: 100%;
    min-height: 36px;

    gap: 9px;

    padding: 0 10px;

    color: var(--text-dim);

    background: transparent;

    border: 1px solid transparent;
    border-radius: 7px;

    text-align: left;
  }

  .include-file-header:hover,
  .include-file-header.expanded {
    color: var(--text-primary);
    background: var(--bg-elevated);
  }

  .include-file-header > :global(svg:first-child) {
    color: var(--text-muted);
  }

  .include-file-header > :global(svg:nth-child(2)) {
    flex-shrink: 0;
    color: #78a8ee;
  }

  .include-file-name {
    overflow: hidden;

    flex: 1;
    min-width: 0;

    font-size: 12px;
    font-weight: 700;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .include-file-count,
  .category-count,
  .parameter-count {
    display: grid;
    place-items: center;

    min-width: 20px;
    min-height: 18px;

    padding: 0 5px;

    color: var(--text-muted);

    background: var(--bg-secondary);

    border: 1px solid var(--border-soft);
    border-radius: 5px;

    font-size: 9px;
    font-weight: 700;
  }

  .include-file-content {
    padding: 3px 0 4px 16px;
  }

  .include-category {
    margin-top: 2px;
  }

  .include-category-header {
    display: flex;
    align-items: center;

    width: 100%;
    min-height: 28px;

    gap: 7px;

    padding: 0 9px;

    color: var(--text-muted);

    background: transparent;
    border-radius: 5px;

    font-size: 10px;
    font-weight: 750;

    text-align: left;
    text-transform: uppercase;
    letter-spacing: 0.45px;
  }

  .include-category-header:hover {
    color: var(--text-primary);
    background: var(--bg-elevated);
  }

  .category-count {
    margin-left: auto;
  }

  .include-symbol-list {
    display: flex;
    flex-direction: column;

    gap: 1px;

    padding: 2px 0 5px 15px;
  }

  .include-symbol {
    display: flex;
    align-items: center;

    min-width: 0;
    min-height: 30px;

    gap: 9px;

    padding: 0 9px;

    color: var(--text-dim);

    background: transparent;

    border: 1px solid transparent;
    border-radius: 5px;

    text-align: left;
  }

  .include-symbol:hover {
    color: var(--text-primary);
    background: var(--bg-elevated);
  }

  .include-symbol.selected {
    color: var(--text-primary);

    background: var(--accent-soft);
    border-color: rgba(255, 152, 84, 0.2);
  }

  .symbol-indicator {
    width: 6px;
    height: 6px;

    flex-shrink: 0;

    background: var(--accent);
    border-radius: 50%;
  }

  .include-symbol:nth-child(odd) .symbol-indicator {
    background: #79a8ed;
  }

  .symbol-name {
    flex: 1;
    min-width: 0;

    overflow: hidden;

    font-size: 11px;
    font-weight: 550;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .symbol-params,
  .symbol-line {
    flex-shrink: 0;

    color: var(--text-muted);

    font-family: var(--font-mono);
    font-size: 9px;
  }

  .include-inspector {
    display: flex;
    flex-direction: column;

    gap: 15px;

    padding: 14px;
  }

  .inspector-header {
    display: flex;
    align-items: center;

    gap: 11px;
  }

  .inspector-icon {
    display: grid;
    place-items: center;

    width: 38px;
    height: 38px;

    flex-shrink: 0;

    color: var(--accent);

    background: var(--accent-soft);

    border: 1px solid var(--border-soft);
    border-radius: 9px;
  }

  .inspector-heading {
    min-width: 0;
  }

  .inspector-kind {
    color: var(--text-muted);

    font-size: 9px;
    font-weight: 750;

    letter-spacing: 0.6px;
    text-transform: uppercase;
  }

  .inspector-heading h3 {
    overflow: hidden;

    margin-top: 3px;

    color: var(--text-primary);

    font-size: 14px;
    font-weight: 750;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .inspector-section {
    display: flex;
    flex-direction: column;

    gap: 7px;
  }

  .inspector-label {
    color: var(--text-muted);

    font-size: 9px;
    font-weight: 800;

    letter-spacing: 0.55px;
    text-transform: uppercase;
  }

  .inspector-file {
    display: flex;
    align-items: center;

    min-width: 0;

    gap: 8px;

    color: var(--text-dim);

    font-size: 11px;
  }

  .inspector-file :global(svg) {
    flex-shrink: 0;
    color: #78a8ee;
  }

  .inspector-file span {
    overflow: hidden;

    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .signature {
    display: block;

    padding: 10px;

    overflow-wrap: anywhere;

    color: #b6d2f2;

    background: var(--bg-secondary);

    border: 1px solid var(--border-soft);
    border-radius: 6px;

    font-family: var(--font-mono);
    font-size: 10px;
    line-height: 1.6;
  }

  .inspector-metadata {
    display: flex;
    flex-direction: column;

    gap: 8px;

    padding: 10px;

    background: var(--bg-secondary);

    border: 1px solid var(--border-soft);
    border-radius: 7px;
  }

  .metadata-row {
    display: flex;
    align-items: center;
    justify-content: space-between;

    gap: 10px;

    font-size: 10px;
  }

  .metadata-row span {
    color: var(--text-muted);
  }

  .metadata-row strong {
    color: var(--text-primary);

    text-align: right;
    overflow-wrap: anywhere;
  }

  .inspector-description {
    color: var(--text-dim);

    font-size: 10px;
    line-height: 1.55;

    overflow-wrap: anywhere;
  }

  .inspector-section-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .parameter-list {
    display: flex;
    flex-direction: column;

    gap: 4px;
  }

  .parameter-row {
    display: flex;
    flex-direction: column;

    gap: 3px;

    padding: 7px 8px;

    background: var(--bg-secondary);

    border: 1px solid var(--border-soft);
    border-radius: 6px;
  }

  .parameter-main {
    display: flex;
    align-items: center;

    gap: 7px;
  }

  .parameter-main strong {
    color: var(--text-primary);
    font-size: 10px;
  }

  .parameter-type {
    color: var(--text-muted);

    font-family: var(--font-mono);
    font-size: 9px;
  }

  .parameter-flag {
    color: #8db4e9;

    font-size: 8px;
    font-weight: 800;
  }

  .parameter-flag.output {
    color: #7fd8b2;
  }

  .open-include-source {
    display: flex;
    align-items: center;
    justify-content: center;

    gap: 8px;

    min-height: 34px;

    margin-top: auto;
    padding: 0 10px;

    color: var(--text-primary);

    background: var(--bg-elevated);

    border: 1px solid var(--border-soft);
    border-radius: 7px;

    font-size: 10px;
    font-weight: 650;
  }

  .open-include-source:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .inspector-empty,
  .includes-empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;

    min-height: 190px;

    gap: 10px;

    padding: 25px;

    color: var(--text-muted);

    text-align: center;
  }

  .inspector-empty {
    flex: 1;
    min-height: 240px;
  }

  .inspector-empty strong,
  .includes-empty strong {
    color: var(--text-primary);
    font-size: 12px;
  }

  .inspector-empty span,
  .includes-empty span {
    max-width: 300px;

    font-size: 10px;
    line-height: 1.55;
  }

  .include-spinner {
    width: 22px;
    height: 22px;

    border: 2px solid var(--border-soft);
    border-top-color: var(--accent);
    border-radius: 50%;

    animation: includeSpin 0.8s linear infinite;
  }

  @keyframes includeSpin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (max-width: 900px) {
    .includes-workspace {
      grid-template-columns: minmax(0, 1fr);
    }

    .include-inspector {
      min-height: 220px;
    }
  }
</style>
