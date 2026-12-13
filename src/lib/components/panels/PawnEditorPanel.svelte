<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { get } from 'svelte/store';

  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { open as openNativeFileDialog } from '@tauri-apps/plugin-dialog';

  import {
    pawnEditorTabs,
    activePawnEditorPath,
    openPawnDocument,
    updatePawnDocument,
    savePawnDocument,
    cancelPawnDocumentAutosave,
    removePawnDocumentTab,
    type PawnEditorDocument
  } from '$lib/stores/pawnEditor';

  import {
    isWindowsAbsoluteProjectPath,
    sameProjectPath
  } from '$lib/utils/project-paths.js';

  import { projectInfo, refreshTree } from '$lib/stores/project';

  import FileCode from '@lucide/svelte/icons/file-code';
  import FolderOpen from '@lucide/svelte/icons/folder-open';
  import X from '@lucide/svelte/icons/x';
  import Save from '@lucide/svelte/icons/save';
  import Search from '@lucide/svelte/icons/search';
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import Code2 from '@lucide/svelte/icons/code-2';
  import Layers from '@lucide/svelte/icons/layers';
  import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
  import BookOpen from '@lucide/svelte/icons/book-open';
  import List from '@lucide/svelte/icons/list';
  import AlertCircle from '@lucide/svelte/icons/alert-circle';
  import CheckCircle2 from '@lucide/svelte/icons/check-circle-2';

  type PawnCompletionItem = {
    label: string;
    kind: string;
    detail?: string | null;
    insert_text: string;
    is_external: boolean;
  };

  type SourcePosition = {
    line: number;
    character: number;
  };

  type SourceRange = {
    start: SourcePosition;
    end: SourcePosition;
  };

  type PawnDiagnosticSeverity =
    | 'error'
    | 'warning'
    | 'information'
    | 'hint';

  type PawnDiagnosticLocation = {
    uri: string;
    range: SourceRange;
  };

  type PawnDiagnostic = {
    severity: PawnDiagnosticSeverity;
    source: string;
    code: string;
    message: string;
    location?: PawnDiagnosticLocation | null;
  };

  type PawnSyntaxToken = {
    range: SourceRange;
    kind: string;
  };

  type PawnDocumentAnalysis = {
    diagnostics: PawnDiagnostic[];
    syntax_tokens: PawnSyntaxToken[];
  };

  type PawnSyntaxSegment = {
    text: string;
    kind: string;
  };

  type PawnDefinition = {
    name: string;
    uri: string;
    range: SourceRange;
    is_external: boolean;
  };

  type PawnHover = {
    name: string;
    contents: string;
    range: SourceRange;
    definition?: PawnDefinition | null;
  };

  type PawnReference = {
    uri: string;
    range: SourceRange;
    is_declaration: boolean;
    is_external: boolean;
  };

  type PawnWorkspaceSymbol = {
    name: string;
    uri: string;
    kind: string;
    detail?: string | null;
    range: SourceRange;
    selection_range: SourceRange;
    is_external: boolean;
  };

  type PawnProjectIndexReport = {
    scanned_files: number;
    indexed_files: number;
    unchanged_files: number;
    added_files: number;
    changed_files: number;
    removed_files: number;
    failed_files: number;
    elapsed_ms: number;
    issues: string[];
  };

  let editor = $state<HTMLTextAreaElement>(null!);
  let gutter = $state<HTMLDivElement>(null!);
  let syntaxLayer = $state<HTMLPreElement>(null!);

  let completions = $state<PawnCompletionItem[]>([]);
  let completionVisible = $state(false);
  let selectedCompletion = $state(0);

  let hoverInfo = $state<PawnHover | null>(null);

  let references = $state<PawnReference[]>([]);
  let referencesVisible = $state(false);

  // Текущая позиция курсора в активном Pawn-документе.
  // Храним её реактивно, чтобы статусная строка обновлялась
  // при перемещении курсора без изменения текста.
  let cursorPosition = $state<SourcePosition>({
    line: 0,
    character: 0
  });

  let searchText = $state('');
  let workspaceSymbols = $state<PawnWorkspaceSymbol[]>([]);
  let searchVisible = $state(false);

  let statusMessage = $state('');
  let watcherMessage = $state('Workspace активен');

  let saving = $state(false);
  let searching = $state(false);

  // --------------------------------------------------------------------------
  // DIAGNOSTICS / SYNTAX HIGHLIGHTING
  // --------------------------------------------------------------------------

  let diagnostics = $state<PawnDiagnostic[]>([]);
  let diagnosticsVisible = $state(false);
  let diagnosticsLoading = $state(false);
  let diagnosticsError = $state('');

  let syntaxTokens = $state<PawnSyntaxToken[]>([]);

  let diagnosticsTimer: ReturnType<typeof setTimeout> | null = null;

  // Идентификатор последней запрошенной версии документа.
  // Защищает редактор от ответов устаревшего анализа.
  let diagnosticsRevision = '';

  const errorCount = $derived(
    diagnostics.filter((item) => item.severity === 'error').length
  );

  const warningCount = $derived(
    diagnostics.filter((item) => item.severity === 'warning').length
  );

  const informationCount = $derived(
    diagnostics.filter((item) => item.severity === 'information').length
  );

  let completionTimer: ReturnType<typeof setTimeout> | null = null;

  const activeDocument = $derived(
    $pawnEditorTabs.find(
      (document) => document.path === $activePawnEditorPath
    ) ?? null
  );

  const sourceLines = $derived(
    (activeDocument?.source ?? '').split('\n')
  );

  // --------------------------------------------------------------------------
  // SYNTAX HIGHLIGHTING RENDERER
  // --------------------------------------------------------------------------

  const syntaxSegments = $derived.by(() => {
    const source = activeDocument?.source ?? '';

    const segments: PawnSyntaxSegment[] = [];

    let cursor = 0;

    for (const token of syntaxTokens) {
      // Token.range использует UTF-16 координаты.
      // getOffset преобразует их в смещения JavaScript-строки.
      const rawStart = getOffset(source, token.range.start);
      const rawEnd = getOffset(source, token.range.end);

      const start = Math.max(
        cursor,
        Math.min(rawStart, source.length)
      );

      const end = Math.max(
        start,
        Math.min(rawEnd, source.length)
      );

      // Lexer не возвращает отдельные токены для пробелов,
      // табуляций и переводов строк. Сохраняем их как plain.
      if (start > cursor) {
        segments.push({
          text: source.slice(cursor, start),
          kind: 'plain'
        });
      }

      if (end > start) {
        segments.push({
          text: source.slice(start, end),
          kind: token.kind
        });

        cursor = end;
      }
    }

    // Остаток текста после последнего токена.
    if (cursor < source.length) {
      segments.push({
        text: source.slice(cursor),
        kind: 'plain'
      });
    }

    if (segments.length === 0) {
      segments.push({
        text: source,
        kind: 'plain'
      });
    }

    return segments;
  });

  // --------------------------------------------------------------------------
  // CURSOR POSITION
  // --------------------------------------------------------------------------

  function syncCursorPosition() {
    if (!editor || !activeDocument) {
      cursorPosition = {
        line: 0,
        character: 0
      };

      return;
    }

    cursorPosition = getPosition(
      activeDocument.source,
      editor.selectionStart
    );
  }

  // --------------------------------------------------------------------------
  // POSITION HELPERS
  // --------------------------------------------------------------------------

  function getPosition(
    source: string,
    offset: number
  ): SourcePosition {
    const safeOffset = Math.max(
      0,
      Math.min(offset, source.length)
    );

    const before = source.slice(0, safeOffset);

    const line = before.split('\n').length - 1;
    const lastNewline = before.lastIndexOf('\n');

    return {
      line,
      character: safeOffset - lastNewline - 1
    };
  }

  function getOffset(
    source: string,
    position: SourcePosition
  ): number {
    const lines = source.split('\n');

    const targetLine = Math.max(
      0,
      Math.min(position.line, lines.length - 1)
    );

    let offset = 0;

    for (let index = 0; index < targetLine; index += 1) {
      offset += lines[index].length + 1;
    }

    return offset + Math.min(
      position.character,
      lines[targetLine]?.length ?? 0
    );
  }

  function getPrefix(
    source: string,
    offset: number
  ): string {
    const safeOffset = Math.max(
      0,
      Math.min(offset, source.length)
    );

    const lineStart = source.lastIndexOf('\n', safeOffset - 1) + 1;
    const beforeCursor = source.slice(lineStart, safeOffset);

    return beforeCursor.match(/[A-Za-z_][A-Za-z0-9_]*$/)?.[0] ?? '';
  }

  function syncGutterScroll() {
    if (editor && gutter) {
      gutter.scrollTop = editor.scrollTop;
    }

    if (editor && syntaxLayer) {
      syntaxLayer.scrollTop = editor.scrollTop;
      syntaxLayer.scrollLeft = editor.scrollLeft;
    }
  }

  // --------------------------------------------------------------------------
  // PAWN DOCUMENT ANALYSIS
  // --------------------------------------------------------------------------

  function resetDocumentAnalysis() {
    if (diagnosticsTimer) {
      clearTimeout(diagnosticsTimer);
      diagnosticsTimer = null;
    }

    diagnosticsRevision = '';

    diagnostics = [];
    syntaxTokens = [];

    diagnosticsLoading = false;
    diagnosticsError = '';

    diagnosticsVisible = false;
  }

  async function requestDocumentAnalysis(
    document: PawnEditorDocument,
    revision: string
  ) {
    try {
      const result = await invoke<PawnDocumentAnalysis>(
        'pawn_document_analysis',
        {
          path: document.path,
          source: document.source,
          version: document.version
        }
      );

      // Не позволяем старому запросу заменить результат
      // нового текста или другого активного документа.
      if (
        diagnosticsRevision !== revision ||
        get(activePawnEditorPath) !== document.path
      ) {
        return;
      }

      diagnostics = result.diagnostics;
      syntaxTokens = result.syntax_tokens;

      diagnosticsError = '';

      // При обнаружении проблем автоматически открываем Problems.
      if (result.diagnostics.length > 0) {
        diagnosticsVisible = true;
      }
    } catch (error) {
      if (
        diagnosticsRevision !== revision ||
        get(activePawnEditorPath) !== document.path
      ) {
        return;
      }

      diagnostics = [];
      syntaxTokens = [];

      diagnosticsError = String(error);
    } finally {
      if (
        diagnosticsRevision === revision &&
        get(activePawnEditorPath) === document.path
      ) {
        diagnosticsLoading = false;
      }
    }
  }

  function scheduleDocumentAnalysis(
    document: PawnEditorDocument
  ) {
    if (diagnosticsTimer) {
      clearTimeout(diagnosticsTimer);
      diagnosticsTimer = null;
    }

    const revision = `${document.path}:${document.version}`;

    diagnosticsRevision = revision;

    // Старые диапазоны токенов уже не соответствуют новому тексту.
    // Очищаем их до получения результата свежего анализа.
    diagnostics = [];
    syntaxTokens = [];

    diagnosticsError = '';
    diagnosticsLoading = true;

    diagnosticsTimer = setTimeout(() => {
      diagnosticsTimer = null;

      void requestDocumentAnalysis(
        document,
        revision
      );
    }, 300);
  }

  function syncActiveDocumentAnalysis() {
    const activePath = get(activePawnEditorPath);

    const document = get(pawnEditorTabs).find(
      (item) => item.path === activePath
    );

    if (!document) {
      resetDocumentAnalysis();
      return;
    }

    const revision = `${document.path}:${document.version}`;

    // Один и тот же документ с той же версией повторно
    // анализировать не нужно.
    if (diagnosticsRevision === revision) {
      return;
    }

    scheduleDocumentAnalysis(document);
  }

  function hideCompletion() {
    completionVisible = false;
    completions = [];
    selectedCompletion = 0;
  }

  // --------------------------------------------------------------------------
  // COMPLETION
  // --------------------------------------------------------------------------

  async function requestCompletions(
    showEmpty = false,
    documentOverride?: PawnEditorDocument
  ) {
    const document = documentOverride ?? activeDocument;

    if (!document || !editor) {
      return;
    }

    const offset = editor.selectionStart;
    const position = getPosition(document.source, offset);
    const prefix = getPrefix(document.source, offset);

    try {
      const result = await invoke<PawnCompletionItem[]>(
        'pawn_document_completion',
        {
          path: document.path,
          source: document.source,
          version: document.version,
          line: position.line,
          character: position.character,
          prefix: prefix || null
        }
      );

      // Старый ответ не должен заменять подсказки нового текста.
      const currentDocument = activeDocument;

      if (
        !currentDocument ||
        currentDocument.path !== document.path ||
        currentDocument.version !== document.version
      ) {
        return;
      }

      completions = result;
      selectedCompletion = 0;
      completionVisible = showEmpty || result.length > 0;
    } catch (error) {
      hideCompletion();
      statusMessage = `Completion: ${String(error)}`;
    }
  }

  function scheduleCompletions(document: PawnEditorDocument) {
    if (completionTimer) {
      clearTimeout(completionTimer);
    }

    completionVisible = false;

    completionTimer = setTimeout(() => {
      requestCompletions(false, document);
    }, 220);
  }

  async function acceptCompletion(
    item: PawnCompletionItem
  ) {
    const document = activeDocument;

    if (!document || !editor) {
      return;
    }

    const cursor = editor.selectionStart;
    const selectionEnd = editor.selectionEnd;

    const prefix = getPrefix(document.source, cursor);
    const start = cursor - prefix.length;

    const nextSource =
      document.source.slice(0, start) +
      item.insert_text +
      document.source.slice(selectionEnd);

    const nextDocument = updatePawnDocument(
      document.path,
      nextSource
    );

    hideCompletion();

    if (!nextDocument) {
      return;
    }

    await tick();

    const nextCursor = start + item.insert_text.length;

    editor.focus();
    editor.setSelectionRange(nextCursor, nextCursor);

    cursorPosition = getPosition(
      nextDocument.source,
      nextCursor
    );
  }

  // --------------------------------------------------------------------------
  // TEXT EDITING
  // --------------------------------------------------------------------------

  function handleInput(event: Event) {
    const document = activeDocument;

    if (!document) {
      return;
    }

    const target = event.currentTarget as HTMLTextAreaElement;

    const nextDocument = updatePawnDocument(
      document.path,
      target.value
    );

    if (!nextDocument) {
      return;
    }

    // Обновляем координаты после изменения текста.
    cursorPosition = getPosition(
      nextDocument.source,
      target.selectionStart
    );

    hoverInfo = null;
    referencesVisible = false;
    searchVisible = false;

    scheduleCompletions(nextDocument);
  }

  async function insertTextAtSelection(value: string) {
    const document = activeDocument;

    if (!document || !editor) {
      return;
    }

    const start = editor.selectionStart;
    const end = editor.selectionEnd;

    const nextSource =
      document.source.slice(0, start) +
      value +
      document.source.slice(end);

    const nextDocument = updatePawnDocument(
      document.path,
      nextSource
    );

    if (!nextDocument) {
      return;
    }

    await tick();

    const cursor = start + value.length;

    editor.focus();
    editor.setSelectionRange(cursor, cursor);

    cursorPosition = getPosition(
      nextDocument.source,
      cursor
    );
  }

  // --------------------------------------------------------------------------
  // SAVE
  // --------------------------------------------------------------------------

  async function saveDocument() {
    const document = activeDocument;
    const info = get(projectInfo);

    if (!document || !info) {
      statusMessage = 'Сначала открой Pawn-документ';
      return;
    }

    if (saving) {
      return;
    }

    saving = true;
    statusMessage = 'Сохранение...';

    try {
      // Единый механизм записи используется и Ctrl+S, и автосохранением.
      await savePawnDocument(document.path);

      if (get(projectInfo)?.root !== info.root) {
        throw new Error(
          'Активный проект изменился во время сохранения'
        );
      }

      // Проверяем, не появился ли новый текст во время записи.
      const latestDocument = get(pawnEditorTabs).find(
        (item) => item.path === document.path
      );

      if (latestDocument?.isDirty) {
        statusMessage =
          'Сохранена предыдущая версия. Новые изменения будут сохранены автоматически.';

        return;
      }

      // Обновляем индекс после ручного сохранения.
      const report = await invoke<PawnProjectIndexReport>(
        'index_pawn_workspace'
      );

      await refreshTree();

      statusMessage = report.failed_files > 0
        ? `Сохранено, ошибок индексации: ${report.failed_files}`
        : 'Файл сохранён и проиндексирован';
    } catch (error) {
      statusMessage = `Ошибка сохранения: ${String(error)}`;
    } finally {
      saving = false;
    }
  }

  // --------------------------------------------------------------------------
  // HOVER
  // --------------------------------------------------------------------------

  async function requestHover() {
    const document = activeDocument;

    if (!document || !editor) {
      return;
    }

    const position = getPosition(
      document.source,
      editor.selectionStart
    );

    try {
      const result = await invoke<PawnHover | null>(
        'pawn_document_hover',
        {
          path: document.path,
          source: document.source,
          version: document.version,
          line: position.line,
          character: position.character
        }
      );

      const currentDocument = activeDocument;

      if (
        !currentDocument ||
        currentDocument.path !== document.path ||
        currentDocument.version !== document.version
      ) {
        return;
      }

      hoverInfo = result;

      referencesVisible = false;
      searchVisible = false;

      if (!result) {
        statusMessage = 'Символ в текущей позиции не найден';
      }
    } catch (error) {
      statusMessage = `Hover: ${String(error)}`;
    }
  }

  // --------------------------------------------------------------------------
  // URI / NAVIGATION
  // --------------------------------------------------------------------------

  function uriToPath(uri: string): string | null {
    try {
      if (!uri.startsWith('file://')) {
        return null;
      }

      const parsed = new URL(uri);

      let path = decodeURIComponent(parsed.pathname);

      // file:///C:/Project/main.pwn -> C:/Project/main.pwn
      if (/^\/[a-zA-Z]:\//.test(path)) {
        path = path.slice(1);
      }

      // UNC file URI.
      if (parsed.hostname) {
        path = `//${parsed.hostname}${path}`;
      }

      const root = get(projectInfo)?.root ?? '';
      const windowsPath = isWindowsAbsoluteProjectPath(root);

      return windowsPath
        ? path.replace(/\//g, '\\')
        : path;
    } catch {
      return null;
    }
  }

  function samePath(left: string, right: string): boolean {
    return sameProjectPath(left, right);
  }

  async function navigateTo(
    uri: string,
    position: SourcePosition
  ) {
    const path = uriToPath(uri);

    if (!path) {
      statusMessage = `Неподдерживаемый URI: ${uri}`;
      return;
    }

    try {
      let targetDocument = activeDocument;

      if (
        !targetDocument ||
        !samePath(targetDocument.path, path)
      ) {
        targetDocument = await openPawnDocument(path);
      }

      await tick();

      if (!editor) {
        return;
      }

      const offset = getOffset(
        targetDocument.source,
        position
      );

      editor.focus();
      editor.setSelectionRange(offset, offset);

      cursorPosition = getPosition(
        targetDocument.source,
        offset
      );

      hoverInfo = null;
      completionVisible = false;

      statusMessage = `Переход: ${targetDocument.name}:${position.line + 1}`;
    } catch (error) {
      statusMessage = `Не удалось открыть определение: ${String(error)}`;
    }
  }

  // --------------------------------------------------------------------------
  // GO TO DEFINITION
  // --------------------------------------------------------------------------

  async function goToDefinition() {
    const document = activeDocument;

    if (!document || !editor) {
      return;
    }

    const position = getPosition(
      document.source,
      editor.selectionStart
    );

    try {
      const definition = await invoke<PawnDefinition | null>(
        'pawn_document_definition',
        {
          path: document.path,
          source: document.source,
          version: document.version,
          line: position.line,
          character: position.character
        }
      );

      if (!definition) {
        statusMessage = 'Определение не найдено';
        return;
      }

      await navigateTo(
        definition.uri,
        definition.range.start
      );
    } catch (error) {
      statusMessage = `Definition: ${String(error)}`;
    }
  }

  // --------------------------------------------------------------------------
  // REFERENCES
  // --------------------------------------------------------------------------

  async function findReferences() {
    const document = activeDocument;

    if (!document || !editor) {
      return;
    }

    const position = getPosition(
      document.source,
      editor.selectionStart
    );

    try {
      const result = await invoke<PawnReference[]>(
        'pawn_document_references',
        {
          path: document.path,
          source: document.source,
          version: document.version,
          line: position.line,
          character: position.character,
          includeDeclaration: true
        }
      );

      references = result;
      referencesVisible = true;

      hoverInfo = null;
      searchVisible = false;

      statusMessage = `Найдено ссылок: ${result.length}`;
    } catch (error) {
      statusMessage = `References: ${String(error)}`;
    }
  }

  // --------------------------------------------------------------------------
  // WORKSPACE SYMBOL SEARCH
  // --------------------------------------------------------------------------

  async function searchWorkspace() {
    const query = searchText.trim();

    if (!query) {
      workspaceSymbols = [];
      searchVisible = false;
      return;
    }

    searching = true;

    try {
      const result = await invoke<PawnWorkspaceSymbol[]>(
        'pawn_workspace_search_symbols',
        {
          query,
          limit: 100
        }
      );

      workspaceSymbols = result;
      searchVisible = true;

      referencesVisible = false;
      hoverInfo = null;

      statusMessage = `Символов найдено: ${result.length}`;
    } catch (error) {
      statusMessage = `Workspace Search: ${String(error)}`;
    } finally {
      searching = false;
    }
  }

  // --------------------------------------------------------------------------
  // TAB MANAGEMENT
  // --------------------------------------------------------------------------

  async function closeTab(document: PawnEditorDocument) {
    if (document.isDirty) {
      const discard = window.confirm(
        `В файле ${document.name} есть несохранённые изменения. Закрыть вкладку без сохранения?`
      );

      if (!discard) {
        return;
      }
    }

    try {
      await cancelPawnDocumentAutosave(document.path);

      await invoke<void>('pawn_document_close', {
        path: document.path
      });

      removePawnDocumentTab(document.path);

      hideCompletion();
      hoverInfo = null;
      references = [];
      referencesVisible = false;
    } catch (error) {
      statusMessage = `Не удалось закрыть документ: ${String(error)}`;
    }
  }

  function activateTab(path: string) {
    activePawnEditorPath.set(path);

    const document = $pawnEditorTabs.find(
      (item) => item.path === path
    );

    cursorPosition = document
      ? getPosition(document.source, 0)
      : { line: 0, character: 0 };

    hideCompletion();
    hoverInfo = null;
    referencesVisible = false;
    searchVisible = false;
  }

  // --------------------------------------------------------------------------
  // OPEN PAWN FILE
  // --------------------------------------------------------------------------

  async function openPawnFile() {
    const info = get(projectInfo);

    if (!info) {
      statusMessage = 'Сначала открой или создай проект';
      return;
    }

    try {
      const selectedPath = await openNativeFileDialog({
        title: 'Открыть Pawn-файл проекта',
        defaultPath: info.root,
        multiple: false,
        directory: false,
        filters: [
          {
            name: 'Pawn Source',
            extensions: ['pwn', 'inc']
          }
        ]
      });

      // Пользователь закрыл диалог или отменил выбор.
      if (typeof selectedPath !== 'string') {
        return;
      }

      // За время работы диалога проект мог переключиться.
      if (get(projectInfo)?.root !== info.root) {
        throw new Error(
          'Активный проект изменился во время выбора файла'
        );
      }

      // Store проверит расширение, принадлежность проекта,
      // прочитает исходник и зарегистрирует документ в Workspace.
      const document = await openPawnDocument(selectedPath);

      // Дополнительная защита от переключения проекта
      // во время асинхронного открытия документа.
      if (get(projectInfo)?.root !== info.root) {
        throw new Error(
          'Активный проект изменился во время открытия файла'
        );
      }

      hideCompletion();

      hoverInfo = null;
      references = [];
      referencesVisible = false;
      searchVisible = false;

      statusMessage = `Открыт файл: ${document.relativePath}`;

      // Даём Svelte обновить активную вкладку и textarea.
      await tick();

      editor?.focus();
    } catch (error) {
      statusMessage = `Не удалось открыть Pawn-файл: ${String(error)}`;
    }
  }

  // --------------------------------------------------------------------------
  // KEYBOARD
  // --------------------------------------------------------------------------

  async function handleKeydown(event: KeyboardEvent) {
    const control = event.ctrlKey || event.metaKey;

    // Ctrl + O — открыть Pawn-файл проекта.
    if (control && event.key.toLowerCase() === 'o') {
      event.preventDefault();
      event.stopPropagation();

      await openPawnFile();
      return;
    }

    // Ctrl + S
    if (control && event.key.toLowerCase() === 's') {
      event.preventDefault();
      event.stopPropagation();

      await saveDocument();
      return;
    }

    // Ctrl + Space
    if (
      control &&
      event.code === 'Space'
    ) {
      event.preventDefault();
      event.stopPropagation();

      await requestCompletions(true);
      return;
    }

    // F12
    if (event.key === 'F12') {
      event.preventDefault();
      event.stopPropagation();

      await goToDefinition();
      return;
    }

    // Ctrl + Shift + F
    if (
      control &&
      event.shiftKey &&
      event.key.toLowerCase() === 'f'
    ) {
      event.preventDefault();
      event.stopPropagation();

      await findReferences();
      return;
    }

    // Ctrl + H
    if (control && event.key.toLowerCase() === 'h') {
      event.preventDefault();
      event.stopPropagation();

      await requestHover();
      return;
    }

    // Completion navigation.
    if (completionVisible && completions.length > 0) {
      if (event.key === 'ArrowDown') {
        event.preventDefault();

        selectedCompletion = Math.min(
          selectedCompletion + 1,
          completions.length - 1
        );

        return;
      }

      if (event.key === 'ArrowUp') {
        event.preventDefault();

        selectedCompletion = Math.max(
          selectedCompletion - 1,
          0
        );

        return;
      }

      if (event.key === 'Enter') {
        event.preventDefault();

        const item = completions[selectedCompletion];

        if (item) {
          await acceptCompletion(item);
        }

        return;
      }

      if (event.key === 'Escape') {
        event.preventDefault();
        hideCompletion();
        return;
      }
    }

    // Tab inserts Pawn indentation instead of changing focus.
    if (event.key === 'Tab') {
      event.preventDefault();

      await insertTextAtSelection('    ');
    }
  }

  function handleSearchKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault();
      searchWorkspace();
    }

    if (event.key === 'Escape') {
      searchVisible = false;
    }
  }

  // --------------------------------------------------------------------------
  // WATCHER EVENTS
  // --------------------------------------------------------------------------

  onMount(() => {
    // Следим за переключением документов и изменением их версий.
    // Store вызывает подписчика при каждом изменении pawnEditorTabs.
    const unsubscribeTabs = pawnEditorTabs.subscribe(
      syncActiveDocumentAnalysis
    );

    const unsubscribeActivePath = activePawnEditorPath.subscribe(
      syncActiveDocumentAnalysis
    );

    let disposed = false;
    let unlisten: (() => void) | undefined;

    listen<PawnProjectIndexReport>(
      'pawn-workspace-updated',
      (event) => {
        const report = event.payload;

        watcherMessage = report.failed_files > 0
          ? `Workspace: ${report.failed_files} ошибок`
          : `Workspace: +${report.added_files} ~${report.changed_files} -${report.removed_files}`;

        // Обновление дерева после добавления или удаления файлов.
        if (
          report.added_files > 0 ||
          report.removed_files > 0
        ) {
          refreshTree().catch(console.warn);
        }
      }
    ).then((cleanup) => {
      if (disposed) {
        cleanup();
      } else {
        unlisten = cleanup;
      }
    }).catch(console.warn);

    return () => {
      unsubscribeTabs();
      unsubscribeActivePath();

      if (diagnosticsTimer) {
        clearTimeout(diagnosticsTimer);
        diagnosticsTimer = null;
      }

      disposed = true;

      unlisten?.();

      if (completionTimer) {
        clearTimeout(completionTimer);
        completionTimer = null;
      }
    };
  });
</script>

<div class="pawn-editor">
  {#if $pawnEditorTabs.length > 0}
    <div class="tabs">
      {#each $pawnEditorTabs as document (document.path)}
        <div
          class="tab"
          class:active={document.path === $activePawnEditorPath}
        >
          <button
            class="tab-main"
            onclick={() => activateTab(document.path)}
            title={document.path}
          >
            <FileCode size={13} />
            <span>{document.name}</span>

            {#if document.isDirty}
              <span class="dirty-dot">●</span>
            {/if}
          </button>

          <button
            class="tab-close"
            onclick={() => closeTab(document)}
            title="Закрыть вкладку"
            aria-label={`Закрыть ${document.name}`}
          >
            <X size={12} />
          </button>
        </div>
      {/each}
    </div>
  {/if}

  <div class="toolbar">
    <div class="toolbar-left">
      <button
        class="tool-button"
        onclick={openPawnFile}
        disabled={!$projectInfo}
        title="Открыть Pawn-файл (Ctrl+O)"
      >
        <FolderOpen size={14} />
        <span>Открыть</span>
      </button>

      <button
        class="tool-button primary"
        onclick={saveDocument}
        disabled={!activeDocument || saving || !activeDocument.isDirty}
        title="Сохранить (Ctrl+S)"
      >
        <Save size={14} />
        <span>Сохранить</span>
      </button>

      <button
        class="tool-button"
        onclick={() => requestCompletions(true)}
        disabled={!activeDocument}
        title="Автодополнение (Ctrl+Space)"
      >
        <Code2 size={14} />
        <span>Completion</span>
      </button>

      <button
        class="tool-button"
        onclick={requestHover}
        disabled={!activeDocument}
        title="Информация о символе (Ctrl+H)"
      >
        <BookOpen size={14} />
        <span>Hover</span>
      </button>

      <button
        class="tool-button"
        onclick={goToDefinition}
        disabled={!activeDocument}
        title="Перейти к определению (F12)"
      >
        <ArrowUpRight size={14} />
        <span>Definition</span>
      </button>

      <button
        class="tool-button"
        onclick={findReferences}
        disabled={!activeDocument}
        title="Найти ссылки (Ctrl+Shift+F)"
      >
        <List size={14} />
        <span>References</span>
      </button>

      <button
        class="tool-button"
        class:active={diagnosticsVisible}
        onclick={() => diagnosticsVisible = !diagnosticsVisible}
        disabled={!activeDocument}
        title="Проблемы текущего Pawn-документа"
      >
        <AlertCircle size={14} />

        <span>Problems</span>

        <span
          class="diagnostic-count"
          class:has-errors={errorCount > 0}
          class:has-warnings={errorCount === 0 && warningCount > 0}
        >
          {#if diagnosticsLoading}
            ...
          {:else}
            {diagnostics.length}
          {/if}
        </span>
      </button>
    </div>

    <div class="toolbar-search">
      <Search size={14} />

      <input
        bind:value={searchText}
        onkeydown={handleSearchKeydown}
        placeholder="Поиск символов Workspace..."
        aria-label="Поиск символов Workspace"
      />

      <button
        onclick={searchWorkspace}
        disabled={searching || !searchText.trim()}
        title="Найти символы"
      >
        {#if searching}
          <RefreshCw size={13} class="spinning" />
        {:else}
          <Search size={13} />
        {/if}
      </button>
    </div>
  </div>

  {#if activeDocument}
    <div class="document-header">
      <div class="document-path">
        <FileCode size={13} />
        <span>{activeDocument.relativePath}</span>
      </div>

      <div class="document-version">
        v{activeDocument.version}
        {#if activeDocument.isDirty}
          <span class="unsaved">Не сохранено</span>
        {:else}
          <span class="saved">Сохранено</span>
        {/if}
      </div>
    </div>

    <div class="editor-main">
      <div class="gutter" bind:this={gutter}>
        {#each sourceLines as _, index}
          <div class="line-number">{index + 1}</div>
        {/each}
      </div>

      <div class="editor-surface">
        <!--
          Syntax Highlighting Layer.

          Отображает токены из Pawn Lexer.
          Сам textarea остаётся интерактивным и находится поверх слоя.
        -->
        <pre
          bind:this={syntaxLayer}
          class="syntax-highlight"
          aria-hidden="true"
        >{#each syntaxSegments as segment, index}<span class={`syntax-token syntax-${segment.kind}`}>{segment.text}</span>{/each}</pre>

        <textarea
          bind:this={editor}
          value={activeDocument.source}
          oninput={handleInput}
          onkeydown={handleKeydown}
          onkeyup={syncCursorPosition}
          onclick={syncCursorPosition}
          onscroll={syncGutterScroll}
          spellcheck={false}
          autocapitalize="off"
          autocomplete="off"
          autocorrect="off"
          aria-label={`Редактор ${activeDocument.name}`}
          class="source-input"
        ></textarea>

        {#if completionVisible && completions.length > 0}
          <div class="completion-popup">
            <div class="completion-heading">
              <Code2 size={13} />
              <span>Pawn Completion</span>
              <kbd>↑</kbd>
              <kbd>↓</kbd>
              <kbd>Enter</kbd>
              <kbd>Esc</kbd>
            </div>

            <div class="completion-list">
              {#each completions.slice(0, 60) as item, index}
                <button
                  class="completion-item"
                  class:selected={selectedCompletion === index}
                  onclick={() => acceptCompletion(item)}
                >
                  <span class="completion-kind">{item.kind}</span>

                  <span class="completion-name">
                    {item.label}
                  </span>

                  {#if item.is_external}
                    <span class="external-label">include</span>
                  {/if}

                  {#if item.detail}
                    <span class="completion-detail">
                      {item.detail}
                    </span>
                  {/if}
                </button>
              {/each}
            </div>
          </div>
        {/if}
      </div>
    </div>
  {:else}
    <div class="empty-editor">
      <FileCode size={38} strokeWidth={1.4} />

      <div class="empty-title">Pawn Editor</div>

      <div class="empty-description">
        Открой файл .pwn или .inc из дерева проекта.
      </div>

      <div class="empty-actions">
        <button
          class="tool-button primary empty-open-button"
          onclick={openPawnFile}
          disabled={!$projectInfo}
        >
          <FolderOpen size={15} />

          <span>Открыть Pawn-файл</span>
        </button>

        {#if $projectInfo}
          <div class="empty-hint">
            Выбери файл .pwn или .inc из текущего проекта.
            Можно также открыть его через раздел «Проект».
          </div>
        {:else}
          <div class="empty-hint">
            Сначала открой или создай проект Samp Engine.
          </div>
        {/if}
      </div>
    </div>
  {/if}

  {#if hoverInfo || referencesVisible || searchVisible || diagnosticsVisible}
    <aside class="intellisense-panel">
      {#if hoverInfo}
        <div class="panel-heading">
          <BookOpen size={14} />
          <span>Информация о символе</span>
          <button onclick={() => hoverInfo = null} aria-label="Закрыть">
            <X size={13} />
          </button>
        </div>

        <div class="hover-content">
          <div class="hover-name">{hoverInfo.name}</div>
          <pre>{hoverInfo.contents}</pre>

          {#if hoverInfo.definition}
            <div class="hover-location">
              {hoverInfo.definition.uri}
            </div>
          {/if}
        </div>
      {/if}

      {#if referencesVisible}
        <div class="panel-heading">
          <List size={14} />
          <span>References ({references.length})</span>
          <button onclick={() => referencesVisible = false} aria-label="Закрыть">
            <X size={13} />
          </button>
        </div>

        <div class="result-list">
          {#each references as reference, index}
            <button
              class="result-item"
              onclick={() => navigateTo(
                reference.uri,
                reference.range.start
              )}
            >
              <span class="result-index">{index + 1}</span>

              <span class="result-main">
                <strong>
                  {reference.is_declaration ? 'Объявление' : 'Использование'}
                </strong>
                <small>
                  {reference.uri}
                </small>
              </span>

              <span class="result-line">
                {reference.range.start.line + 1}
              </span>
            </button>
          {:else}
            <div class="empty-result">Ссылки не найдены</div>
          {/each}
        </div>
      {/if}

      {#if searchVisible}
        <div class="panel-heading">
          <Layers size={14} />
          <span>Workspace Symbols ({workspaceSymbols.length})</span>
          <button onclick={() => searchVisible = false} aria-label="Закрыть">
            <X size={13} />
          </button>
        </div>

        <div class="result-list">
          {#each workspaceSymbols as symbol, index}
            <button
              class="result-item"
              onclick={() => navigateTo(
                symbol.uri,
                symbol.selection_range.start
              )}
            >
              <span class="result-index">{index + 1}</span>

              <span class="result-main">
                <strong>{symbol.name}</strong>
                <small>
                  {symbol.kind}
                  {#if symbol.detail}
                    · {symbol.detail}
                  {/if}
                </small>
                <small>{symbol.uri}</small>
              </span>

              <span class="result-line">
                {symbol.selection_range.start.line + 1}
              </span>
            </button>
          {:else}
            <div class="empty-result">Совпадений нет</div>
          {/each}
        </div>
      {/if}

      {#if diagnosticsVisible}
        <section class="diagnostics-section">
          <div class="panel-heading">
            <AlertCircle size={14} />

            <span>
              Problems ({diagnostics.length})
            </span>

            <span class="diagnostics-summary">
              E: {errorCount}
              · W: {warningCount}
              · I: {informationCount}
            </span>

            <button
              onclick={() => diagnosticsVisible = false}
              aria-label="Закрыть Problems"
              title="Закрыть"
            >
              <X size={13} />
            </button>
          </div>

          <div class="diagnostics-list">
            {#if diagnosticsLoading}
              <div class="empty-result">
                Анализ Pawn-документа...
              </div>

            {:else if diagnosticsError}
              <div class="empty-result">
                Ошибка анализа: {diagnosticsError}
              </div>

            {:else}
              {#each diagnostics as diagnostic, index (`${diagnostic.code}:${index}`)}
                <button
                  type="button"
                  class="diagnostic-item"
                  disabled={!diagnostic.location}
                  onclick={() => {
                    if (diagnostic.location) {
                      void navigateTo(
                        diagnostic.location.uri,
                        diagnostic.location.range.start
                      );
                    }
                  }}
                  title={diagnostic.message}
                >
                  <span
                    class={`diagnostic-severity severity-${diagnostic.severity}`}
                  >
                    {diagnostic.severity}
                  </span>

                  <span class="diagnostic-text">
                    <strong>
                      {diagnostic.message}
                    </strong>

                    <small>
                      {diagnostic.code}
                      ·
                      {diagnostic.source}
                    </small>
                  </span>

                  {#if diagnostic.location}
                    <span class="diagnostic-position">
                      {diagnostic.location.range.start.line + 1}:
                      {diagnostic.location.range.start.character + 1}
                    </span>
                  {/if}
                </button>
              {:else}
                <div class="empty-result">
                  Проблем не найдено
                </div>
              {/each}
            {/if}
          </div>
        </section>
      {/if}
    </aside>
  {/if}

  <footer class="editor-status">
    <div class="status-left">
      {#if saving}
        <RefreshCw size={12} class="spinning" />
      {:else if activeDocument?.isDirty}
        <AlertCircle size={12} class="warning-icon" />
      {:else}
        <CheckCircle2 size={12} class="success-icon" />
      {/if}

      <span>{statusMessage || 'Pawn Editor готов'}</span>
    </div>

    <div class="status-right">
      <span>{watcherMessage}</span>

      {#if activeDocument}
        <span title="Ошибки / предупреждения">
          E: {errorCount}
          W: {warningCount}
        </span>
      {/if}

      {#if activeDocument}
        <span>
          {cursorPosition.line + 1} : {cursorPosition.character + 1}
        </span>
      {/if}

      <span>UTF-8</span>
      <span>Pawn</span>
    </div>
  </footer>
</div>

<style>
  .pawn-editor {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--bg);
    color: var(--text);
  }

  .tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    min-height: 36px;
    padding: 4px 8px 0;
    overflow-x: auto;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
  }

  .tab {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
    background: transparent;
  }

  .tab.active {
    background: var(--bg);
    border-color: var(--border);
  }

  .tab-main {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    padding: 7px 8px;
    color: var(--text-dim);
    font-size: 11.5px;
  }

  .tab.active .tab-main {
    color: var(--text);
  }

  .tab-main span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dirty-dot {
    color: var(--warning);
    font-size: 9px;
  }

  .tab-close {
    display: grid;
    place-items: center;
    width: 23px;
    height: 24px;
    color: var(--text-muted);
    border-radius: 4px;
  }

  .tab-close:hover {
    color: var(--text);
    background: var(--bg-hover);
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    min-height: 42px;
    padding: 6px 10px;
    background: var(--bg-panel);
    border-bottom: 1px solid var(--border);
  }

  .toolbar-left {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .tool-button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    color: var(--text-dim);
    background: var(--bg-elevated);
    font-size: 11px;
    white-space: nowrap;
  }

  .tool-button:hover:not(:disabled) {
    color: var(--text);
    border-color: var(--accent);
  }

  .tool-button.primary {
    color: var(--text);
  }

  .tool-button:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .toolbar-search {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 190px;
    width: min(320px, 100%);
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: 7px;
    color: var(--text-muted);
    background: var(--bg);
  }

  .toolbar-search input {
    flex: 1;
    min-width: 0;
    outline: none;
    border: 0;
    color: var(--text);
    background: transparent;
    font-size: 11px;
  }

  .toolbar-search button {
    display: grid;
    place-items: center;
    color: var(--text-dim);
  }

  .document-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    min-height: 28px;
    padding: 4px 14px;
    background: var(--bg);
    border-bottom: 1px solid var(--border-soft);
    color: var(--text-muted);
    font-size: 10.5px;
  }

  .document-path,
  .document-version {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }

  .document-path span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .unsaved {
    color: var(--warning);
  }

  .saved {
    color: var(--success);
  }

  .editor-main {
    position: relative;
    flex: 1;
    display: flex;
    min-height: 0;
    overflow: hidden;
    background: var(--bg);
  }

  .gutter {
    width: 54px;
    flex-shrink: 0;
    overflow: hidden;
    padding: 12px 0;
    border-right: 1px solid var(--border-soft);
    background: var(--bg-panel);
    color: var(--text-muted);
    font: 12.5px/22px 'Cascadia Code', 'Fira Code', Consolas, monospace;
    text-align: right;
    user-select: none;
  }

  .line-number {
    height: 22px;
    padding: 0 12px 0 4px;
  }

  .editor-surface {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .source-input {
    display: block;
    width: 100%;
    height: 100%;
    min-height: 0;
    resize: none;
    overflow: auto;
    outline: none;
    border: 0;
    padding: 12px 16px;
    color: var(--text);
    background: transparent;
    font: 12.5px/22px 'Cascadia Code', 'Fira Code', Consolas, monospace;
    tab-size: 4;
    white-space: pre;
    caret-color: var(--accent);
    user-select: text;
  }

  .source-input::selection {
    background: rgba(255, 122, 47, 0.25);
  }

  .completion-popup {
    position: absolute;
    z-index: 20;
    top: 10px;
    left: 18px;
    width: min(520px, calc(100% - 36px));
    max-height: min(420px, 70%);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: 9px;
    background: var(--bg-panel);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.35);
  }

  .completion-heading {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
    font-size: 10px;
  }

  .completion-heading span {
    flex: 1;
  }

  kbd {
    padding: 2px 4px;
    border: 1px solid var(--border);
    border-radius: 4px;
    color: var(--text-dim);
    font: inherit;
    font-size: 9px;
  }

  .completion-list {
    overflow-y: auto;
    padding: 4px;
  }

  .completion-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 30px;
    padding: 5px 7px;
    border-radius: 5px;
    text-align: left;
    color: var(--text-dim);
    font-size: 11px;
  }

  .completion-item:hover,
  .completion-item.selected {
    background: var(--bg-hover);
    color: var(--text);
  }

  .completion-kind {
    width: 68px;
    flex-shrink: 0;
    color: var(--accent);
    font-size: 9px;
  }

  .completion-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
    font-family: 'Cascadia Code', Consolas, monospace;
  }

  .completion-detail {
    margin-left: auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }

  .external-label {
    color: var(--info, #65a9ff);
    font-size: 9px;
  }

  .empty-editor {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    color: var(--text-muted);
  }

  .empty-title {
    color: var(--text);
    font-size: 16px;
    font-weight: 600;
  }

  .empty-description {
    font-size: 12px;
  }

  .empty-hint {
    font-size: 10px;
    opacity: 0.65;
  }

  .empty-actions {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    margin-top: 4px;
  }

  .empty-actions .empty-open-button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 36px;
    padding: 8px 14px;
    font-size: 12px;
  }

  .empty-actions .empty-open-button:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .empty-actions .empty-hint {
    max-width: 360px;
    text-align: center;
    line-height: 1.6;
  }

  .intellisense-panel {
    max-height: 260px;
    flex-shrink: 0;
    overflow: hidden;
    border-top: 1px solid var(--border);
    background: var(--bg-panel);
  }

  .panel-heading {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border-soft);
    color: var(--text-dim);
    font-size: 11px;
  }

  .panel-heading span {
    flex: 1;
  }

  .panel-heading button {
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }

  .hover-content {
    padding: 12px;
  }

  .hover-name {
    margin-bottom: 7px;
    color: var(--accent);
    font: 600 12px 'Cascadia Code', Consolas, monospace;
  }

  .hover-content pre {
    overflow: auto;
    margin: 0;
    color: var(--text);
    font: 11px/1.6 'Cascadia Code', Consolas, monospace;
    white-space: pre-wrap;
  }

  .hover-location {
    margin-top: 8px;
    color: var(--text-muted);
    font-size: 10px;
    overflow-wrap: anywhere;
  }

  .result-list {
    max-height: 210px;
    overflow-y: auto;
  }

  .result-item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border-soft);
    color: var(--text-dim);
    text-align: left;
  }

  .result-item:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .result-index {
    width: 20px;
    color: var(--text-muted);
    font-size: 10px;
  }

  .result-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .result-main strong {
    color: var(--text);
    font-size: 11px;
  }

  .result-main small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
    font-size: 9.5px;
  }

  .result-line {
    color: var(--text-muted);
    font: 10px 'Cascadia Code', Consolas, monospace;
  }

  .empty-result {
    padding: 16px;
    color: var(--text-muted);
    text-align: center;
    font-size: 11px;
  }

  .editor-status {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 25px;
    padding: 4px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text-muted);
    font-size: 10px;
  }

  .status-left,
  .status-right {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }

  .status-left span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-right {
    flex-shrink: 0;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  /* --------------------------------------------------------------------------
     PAWN SYNTAX HIGHLIGHTING
     -------------------------------------------------------------------------- */

  .syntax-highlight {
    position: absolute;
    inset: 0;
    z-index: 0;

    display: block;

    width: max-content;
    min-width: 100%;
    height: 100%;

    margin: 0;
    padding: 12px 16px;

    overflow: hidden;

    color: var(--text);
    background: transparent;

    font: 12.5px/22px 'Cascadia Code', 'Fira Code', Consolas, monospace;

    tab-size: 4;
    white-space: pre;

    pointer-events: none;
    user-select: none;
  }

  .syntax-token {
    font: inherit;
  }

  /* Pawn keywords: new, public, native, return, stock и т.д. */
  .syntax-keyword {
    color: #c792ea;
    font-weight: 600;
  }

  /* Встроенные Pawn / SA-MP tags. */
  .syntax-tag {
    color: #82aaff;
  }

  /* Обычные идентификаторы. */
  .syntax-identifier {
    color: var(--text);
  }

  /* #include, #define, #if и другие директивы. */
  .syntax-directive {
    color: #ffcb6b;
    font-weight: 600;
  }

  /* Числовые литералы. */
  .syntax-number {
    color: #f78c6c;
  }

  /* Строковые литералы. */
  .syntax-string {
    color: #c3e88d;
  }

  /* Символьные литералы. */
  .syntax-character {
    color: #c3e88d;
  }

  /* Комментарии. */
  .syntax-comment {
    color: #7f9675;
    font-style: italic;
  }

  /* Операторы. */
  .syntax-operator {
    color: #89ddff;
  }

  /* Скобки, запятые, точки с запятой и прочая пунктуация. */
  .syntax-punctuation {
    color: var(--text-dim);
  }

  /* Некорректные токены Lexer. */
  .syntax-invalid {
    color: #ff5370;
    text-decoration: underline wavy #ff5370;
  }

  .syntax-plain {
    color: var(--text);
  }

  /*
   * Textarea сохраняет редактирование, выделение, горячие клавиши,
   * позицию курсора и стандартное поведение браузера.
   *
   * Его текст прозрачный: пользователь видит текст нижнего
   * syntax-highlight слоя.
   */
  .source-input {
    position: absolute;
    inset: 0;
    z-index: 1;

    color: transparent;
    background: transparent;
  }

  .source-input::selection {
    color: transparent;
    background: rgba(255, 122, 47, 0.25);
  }

  /* Активная кнопка панели. */
  .tool-button.active {
    color: var(--text);
    border-color: var(--accent);
    background: var(--bg-hover);
  }

  /* --------------------------------------------------------------------------
     DIAGNOSTICS / PROBLEMS
     -------------------------------------------------------------------------- */

  .diagnostics-section {
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .diagnostics-list {
    max-height: 210px;
    overflow-y: auto;
  }

  .diagnostics-summary {
    flex: 0 0 auto;
    color: var(--text-muted);
    font-size: 9px;
  }

  .diagnostic-item {
    display: flex;
    align-items: center;
    gap: 10px;

    width: 100%;
    min-height: 38px;

    padding: 6px 12px;

    border-bottom: 1px solid var(--border-soft);

    color: var(--text-dim);
    background: transparent;

    text-align: left;
    cursor: pointer;
  }

  .diagnostic-item:hover:not(:disabled) {
    color: var(--text);
    background: var(--bg-hover);
  }

  .diagnostic-item:disabled {
    opacity: 0.7;
    cursor: default;
  }

  .diagnostic-severity {
    flex: 0 0 66px;

    font-size: 9px;
    font-weight: 700;
    text-transform: uppercase;
  }

  .severity-error {
    color: #ff5370;
  }

  .severity-warning {
    color: #ffcb6b;
  }

  .severity-information {
    color: #82aaff;
  }

  .severity-hint {
    color: #89ddff;
  }

  .diagnostic-text {
    flex: 1;
    min-width: 0;

    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .diagnostic-text strong {
    overflow: hidden;
    text-overflow: ellipsis;

    color: var(--text);
    font-size: 10.5px;
    font-weight: 500;
  }

  .diagnostic-text small {
    overflow: hidden;
    text-overflow: ellipsis;

    color: var(--text-muted);
    font-size: 9px;
  }

  .diagnostic-position {
    flex: 0 0 auto;

    color: var(--text-muted);

    font: 10px 'Cascadia Code', Consolas, monospace;
  }

  .diagnostic-count {
    min-width: 18px;
    padding: 2px 5px;

    border-radius: 4px;

    color: var(--text-dim);
    background: var(--bg-hover);

    font-size: 9px;
    text-align: center;
  }

  .diagnostic-count.has-errors {
    color: #ff5370;
  }

  .diagnostic-count.has-warnings {
    color: #ffcb6b;
  }
</style>