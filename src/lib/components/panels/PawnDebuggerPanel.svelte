<script lang="ts">
  import { onMount } from 'svelte';
  import type {
    PawnDebugRuntime,
    PawnDebugSession,
    PawnDebugRuntimeCapabilities,
    PawnDebugBreakpoint,
    PawnDebugWatch
  } from '$lib/features/pawn-debugger';
  import {
    createPawnDebugSession,
    listPawnDebugSessions,
    getPawnDebugRuntimeCapabilities,
    upsertPawnDebugBreakpoint,
    removePawnDebugBreakpoint,
    upsertPawnDebugWatch,
    removePawnDebugWatch,
    removePawnDebugSession
  } from '$lib/features/pawn-debugger';

  type Props = {
    documentPath: string;
    currentLine: number;
    breakpointRequest: { id: number; line: number } | null;
    onBreakpointsChange: (breakpoints: PawnDebugBreakpoint[]) => void;
    onBreakpointRequestHandled: (requestId: number) => void;
  };

  let {
    documentPath,
    currentLine,
    breakpointRequest,
    onBreakpointsChange,
    onBreakpointRequestHandled
  }: Props = $props();

  let sessions = $state<PawnDebugSession[]>([]);
  let selectedSessionId = $state('');
  let runtime = $state<PawnDebugRuntime>('local_amx');
  let capabilities = $state<PawnDebugRuntimeCapabilities | null>(null);
  let watchExpression = $state('');
  let loading = $state(false);
  let busy = $state(false);
  let errorMessage = $state('');
  let infoMessage = $state('');

  const selectedSession = $derived(
    sessions.find((session) => session.id === selectedSessionId) ?? null
  );

  const sortedEvents = $derived(
    selectedSession?.events.slice().sort((left, right) => right.sequence - left.sequence) ?? []
  );

  function createId(prefix: string): string {
    // UUID предотвращает коллизии идентификаторов между открытыми сессиями.
    return `${prefix}-${crypto.randomUUID()}`;
  }

  async function loadSessions(preferredId?: string) {
    loading = true;
    errorMessage = '';
    try {
      sessions = await listPawnDebugSessions();
      const nextId = preferredId && sessions.some((item) => item.id === preferredId)
        ? preferredId
        : selectedSessionId && sessions.some((item) => item.id === selectedSessionId)
          ? selectedSessionId
          : sessions[0]?.id ?? '';
      selectedSessionId = nextId;
      runtime = sessions.find((item) => item.id === nextId)?.runtime ?? runtime;
      await loadCapabilities();
    } catch (error) {
      errorMessage = `Не удалось получить debug sessions: ${String(error)}`;
    } finally {
      loading = false;
    }
  }

  async function loadCapabilities() {
    try {
      capabilities = await getPawnDebugRuntimeCapabilities(runtime);
    } catch (error) {
      capabilities = null;
      errorMessage = `Не удалось получить capabilities: ${String(error)}`;
    }
  }

  async function selectSession(session: PawnDebugSession) {
    selectedSessionId = session.id;
    runtime = session.runtime;
    await loadCapabilities();
  }

  async function createSession() {
    if (busy) return;
    busy = true;
    errorMessage = '';
    infoMessage = '';
    const sessionId = createId('pawn-debug');
    try {
      await createPawnDebugSession(sessionId, runtime);
      await loadSessions(sessionId);
      infoMessage = 'Debug session создана. Runtime пока не подключён.';
    } catch (error) {
      errorMessage = `Не удалось создать сессию: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function refreshSelectedSession() {
    if (!selectedSessionId || busy) return;
    busy = true;
    try {
      const refreshed = await listPawnDebugSessions();
      sessions = refreshed;
    } catch (error) {
      errorMessage = `Не удалось обновить сессию: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function toggleBreakpointAtLine(line: number) {
    const session = selectedSession;
    if (!session || busy || !documentPath) return;

    const normalizedLine = Math.max(1, Math.floor(line));
    const existing = session.breakpoints.find((item) =>
      item.location.file === documentPath && item.location.line === normalizedLine
    );

    busy = true;
    errorMessage = '';
    try {
      const updated = existing
        ? await removePawnDebugBreakpoint(session.id, existing.id)
        : await upsertPawnDebugBreakpoint(session.id, {
            id: createId('bp'),
            location: { file: documentPath, line: normalizedLine, column: 1 },
            enabled: true,
            condition: null,
            hitCondition: null,
            hitCount: 0,
            logMessage: null
          });

      sessions = sessions.map((item) => item.id === updated.id ? updated : item);
      infoMessage = existing
        ? `Breakpoint удалён: строка ${normalizedLine}`
        : `Breakpoint добавлен: строка ${normalizedLine}`;
    } catch (error) {
      errorMessage = `Не удалось изменить breakpoint: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function addBreakpoint() {
    await toggleBreakpointAtLine(currentLine);
  }

  // Синхронизируем точки выбранной сессии с маркерами в редакторе.
  $effect(() => {
    onBreakpointsChange(
      (selectedSession?.breakpoints ?? []).filter((item) => item.location.file === documentPath)
    );
  });

  // Запрос от gutter обрабатывается ровно один раз, затем родитель сбрасывает его.
  $effect(() => {
    const request = breakpointRequest;
    if (!request || request.id <= 0) return;

    onBreakpointRequestHandled(request.id);
    void toggleBreakpointAtLine(request.line);
  });

  async function deleteBreakpoint(breakpointId: string) {
    if (!selectedSession || busy) return;
    busy = true;
    try {
      const updated = await removePawnDebugBreakpoint(selectedSession.id, breakpointId);
      sessions = sessions.map((item) => item.id === updated.id ? updated : item);
    } catch (error) {
      errorMessage = `Не удалось удалить breakpoint: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function addWatch() {
    if (!selectedSession || busy || !watchExpression.trim()) return;
    busy = true;
    errorMessage = '';
    const watch: PawnDebugWatch = {
      id: createId('watch'),
      expression: watchExpression.trim(),
      value: null,
      typeName: null,
      error: null
    };
    try {
      const updated = await upsertPawnDebugWatch(selectedSession.id, watch);
      sessions = sessions.map((item) => item.id === updated.id ? updated : item);
      watchExpression = '';
    } catch (error) {
      errorMessage = `Не удалось добавить watch: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function deleteWatch(watchId: string) {
    if (!selectedSession || busy) return;
    busy = true;
    try {
      const updated = await removePawnDebugWatch(selectedSession.id, watchId);
      sessions = sessions.map((item) => item.id === updated.id ? updated : item);
    } catch (error) {
      errorMessage = `Не удалось удалить watch: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  async function deleteSession() {
    if (!selectedSession || busy) return;
    busy = true;
    errorMessage = '';
    try {
      await removePawnDebugSession(selectedSession.id);
      infoMessage = 'Debug session удалена.';
      await loadSessions();
    } catch (error) {
      errorMessage = `Не удалось удалить сессию: ${String(error)}`;
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void loadSessions();
  });
</script>

<section class="debugger-panel" aria-label="Pawn Debugger">
  <header class="debugger-header">
    <div class="debugger-heading">
      <strong>Pawn Debugger</strong>
      <span class="runtime-state">Session storage</span>
    </div>
    <div class="debugger-actions">
      <select bind:value={runtime} onchange={() => void loadCapabilities()} aria-label="Debug runtime">
        <option value="local_amx">Local AMX</option>
        <option value="samp_server">SA-MP Server</option>
      </select>
      <button class="debug-button primary" onclick={createSession} disabled={busy}>Создать сессию</button>
      <button class="debug-button" onclick={refreshSelectedSession} disabled={loading || busy}>Обновить</button>
    </div>
  </header>

  {#if errorMessage}
    <p class="debug-message error" role="alert">{errorMessage}</p>
  {/if}
  {#if infoMessage}
    <p class="debug-message info" role="status">{infoMessage}</p>
  {/if}

  {#if capabilities}
    <div class="runtime-warning">
      <strong>Runtime недоступен</strong>
      <span>{capabilities.description}</span>
    </div>
  {/if}

  <div class="debugger-body">
    <aside class="session-list">
      <div class="section-title">Сессии <span>{sessions.length}</span></div>
      {#if loading}
        <p class="debug-empty">Загрузка...</p>
      {:else if sessions.length === 0}
        <p class="debug-empty">Сессий пока нет.</p>
      {:else}
        {#each sessions as session (session.id)}
          <button
            class="session-item"
            class:active={session.id === selectedSessionId}
            onclick={() => void selectSession(session)}
          >
            <span class="session-name">{session.id}</span>
            <span class="session-meta">{session.runtime} · {session.status}</span>
          </button>
        {/each}
      {/if}
    </aside>

    <div class="debugger-content">
      {#if selectedSession}
        <div class="section-heading">
          <div>
            <strong>{selectedSession.id}</strong>
            <span class="session-status">{selectedSession.status}</span>
          </div>
          <button class="debug-button danger" onclick={deleteSession} disabled={busy}>Удалить</button>
        </div>

        <div class="debug-columns">
          <section class="debug-section">
            <div class="section-title">Breakpoints <span>{selectedSession.breakpoints.length}</span></div>
            <button class="debug-button" onclick={addBreakpoint} disabled={busy || !documentPath}>
              + Точка на строке {currentLine}
            </button>
            {#if selectedSession.breakpoints.length === 0}
              <p class="debug-empty">Нет точек останова.</p>
            {:else}
              {#each selectedSession.breakpoints as breakpoint (breakpoint.id)}
                <div class="debug-entry">
                  <div>
                    <strong>{breakpoint.location.line}: {breakpoint.location.file.split(/[\\/]/).at(-1)}</strong>
                    <small>{breakpoint.enabled ? 'Включена' : 'Отключена'} · hits: {breakpoint.hitCount}</small>
                  </div>
                  <button class="icon-button" onclick={() => deleteBreakpoint(breakpoint.id)} disabled={busy} aria-label="Удалить breakpoint">×</button>
                </div>
              {/each}
            {/if}
          </section>

          <section class="debug-section">
            <div class="section-title">Watches <span>{selectedSession.watches.length}</span></div>
            <form class="watch-form" onsubmit={(event) => { event.preventDefault(); void addWatch(); }}>
              <input bind:value={watchExpression} placeholder="Выражение Pawn" aria-label="Watch expression" />
              <button class="debug-button" type="submit" disabled={busy || !watchExpression.trim()}>Добавить</button>
            </form>
            {#if selectedSession.watches.length === 0}
              <p class="debug-empty">Нет watch expressions.</p>
            {:else}
              {#each selectedSession.watches as watch (watch.id)}
                <div class="debug-entry">
                  <div>
                    <strong>{watch.expression}</strong>
                    <small>{watch.error ?? watch.value ?? 'Ожидает подключения runtime'}</small>
                  </div>
                  <button class="icon-button" onclick={() => deleteWatch(watch.id)} disabled={busy} aria-label="Удалить watch">×</button>
                </div>
              {/each}
            {/if}
          </section>
        </div>

        <div class="debug-columns runtime-inspection">
          <section class="debug-section">
            <div class="section-title">Call Stack <span>{selectedSession.stack.length}</span></div>
            {#if selectedSession.stack.length === 0}
              <p class="debug-empty">Runtime ещё не передал стек вызовов.</p>
            {:else}
              <div class="inspection-list">
                {#each selectedSession.stack as frame (frame.id)}
                  <div class="inspection-entry">
                    <strong>{frame.name}</strong>
                    <small>
                      {frame.location
                        ? `${frame.location.file}:${frame.location.line}:${frame.location.column}`
                        : frame.module ?? 'Местоположение не предоставлено'}
                    </small>
                  </div>
                {/each}
              </div>
            {/if}
          </section>

          <section class="debug-section">
            <div class="section-title">Variables <span>{selectedSession.variables.length}</span></div>
            {#if selectedSession.variables.length === 0}
              <p class="debug-empty">Runtime ещё не передал локальные переменные.</p>
            {:else}
              <div class="inspection-list">
                {#each selectedSession.variables as variable (variable.variablesReference + ':' + variable.name)}
                  <div class="inspection-entry variable-entry">
                    <div>
                      <strong>{variable.name}</strong>
                      <small>{variable.typeName}</small>
                    </div>
                    <code>{variable.value}</code>
                  </div>
                {/each}
              </div>
            {/if}
          </section>
        </div>

        {#if selectedSession.lastError}
          <p class="debug-message error" role="alert">{selectedSession.lastError}</p>
        {/if}

        <section class="debug-section trace-section">
          <div class="section-title">Execution Trace <span>{selectedSession.events.length}</span></div>
          {#if sortedEvents.length === 0}
            <p class="debug-empty">Событий пока нет.</p>
          {:else}
            <div class="event-list">
              {#each sortedEvents.slice(0, 8) as item (item.sequence)}
                <div class="event-item">
                  <span>#{item.sequence}</span>
                  <strong>{item.kind}</strong>
                  <small>{item.message ?? '—'}</small>
                </div>
              {/each}
            </div>
          {/if}
        </section>

        <div class="runtime-controls" title="Станут доступны после подключения runtime adapter">
          <button disabled>Continue</button>
          <button disabled>Pause</button>
          <button disabled>Step Into</button>
          <button disabled>Step Over</button>
          <button disabled>Step Out</button>
          <span>Управление выполнением отключено: runtime не интегрирован.</span>
        </div>
      {:else}
        <div class="debug-empty large">Создайте сессию, чтобы управлять breakpoints и watches.</div>
      {/if}
    </div>
  </div>
</section>

<style>
  .debugger-panel {
    flex: 0 0 auto;
    max-height: 390px;
    min-height: 190px;
    overflow: auto;
    border-top: 1px solid var(--border);
    background: var(--bg-panel);
    color: var(--text);
    font-size: 11px;
  }
  .debugger-header, .debugger-actions, .debugger-heading, .section-heading, .section-title, .debug-entry, .runtime-controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .debugger-header { justify-content: space-between; flex-wrap: wrap; padding: 9px 12px; border-bottom: 1px solid var(--border-soft); }
  .debugger-heading { gap: 10px; }
  .runtime-state, .session-meta, .debug-empty, .debug-entry small, .event-item small { color: var(--text-muted); }
  .debugger-actions select, .watch-form input {
    min-width: 130px; padding: 6px 8px; border: 1px solid var(--border); border-radius: 5px;
    color: var(--text); background: var(--bg); font-size: 10px;
  }
  .debug-button { padding: 6px 9px; border: 1px solid var(--border); border-radius: 5px; color: var(--text-dim); background: var(--bg-elevated); font-size: 10px; }
  .debug-button.primary { color: var(--text); border-color: var(--accent); }
  .debug-button.danger { color: #ff7b82; }
  .debug-button:disabled, .icon-button:disabled { opacity: .4; cursor: not-allowed; }
  .debug-message { margin: 0; padding: 6px 12px; }
  .debug-message.error { color: #ff7b82; }
  .debug-message.info { color: var(--success); }
  .runtime-warning { display: flex; flex-direction: column; gap: 3px; margin: 8px 12px; padding: 8px 10px; border-left: 3px solid var(--warning); background: var(--bg); }
  .runtime-warning span { color: var(--text-muted); }
  .debugger-body { display: grid; grid-template-columns: minmax(150px, 220px) minmax(0, 1fr); min-height: 150px; }
  .session-list { padding: 9px; border-right: 1px solid var(--border-soft); }
  .section-title { justify-content: space-between; margin-bottom: 8px; color: var(--text-dim); font-weight: 600; }
  .section-title span { color: var(--text-muted); font-weight: 400; }
  .session-item { display: flex; flex-direction: column; gap: 4px; width: 100%; margin-top: 4px; padding: 7px; border: 1px solid transparent; border-radius: 5px; text-align: left; }
  .session-item.active { border-color: var(--accent); background: var(--bg); }
  .session-name { overflow: hidden; text-overflow: ellipsis; color: var(--text); }
  .session-meta { font-size: 9px; }
  .debugger-content { min-width: 0; padding: 9px 12px; }
  .section-heading { justify-content: space-between; margin-bottom: 9px; }
  .section-heading > div { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .session-status { padding: 3px 6px; border-radius: 4px; background: var(--bg); color: var(--text-muted); font-size: 9px; }
  .debug-columns { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
  .debug-section { min-width: 0; padding: 8px; border: 1px solid var(--border-soft); border-radius: 6px; }
  .debug-entry { justify-content: space-between; min-width: 0; padding: 6px 0; border-top: 1px solid var(--border-soft); }
  .debug-entry > div { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  .debug-entry strong, .debug-entry small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .icon-button { width: 22px; height: 22px; border-radius: 4px; color: var(--text-muted); }
  .watch-form { display: flex; gap: 5px; margin-bottom: 7px; }
  .watch-form input { flex: 1; min-width: 0; }
  .runtime-inspection { margin-top: 9px; }
  .inspection-list { display: flex; flex-direction: column; gap: 5px; max-height: 150px; overflow: auto; }
  .inspection-entry { display: flex; flex-direction: column; gap: 3px; min-width: 0; padding: 5px 0; border-top: 1px solid var(--border-soft); }
  .inspection-entry strong, .inspection-entry small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .inspection-entry small { color: var(--text-muted); }
  .variable-entry { flex-direction: row; align-items: center; justify-content: space-between; gap: 8px; }
  .variable-entry > div { display: flex; flex-direction: column; min-width: 0; }
  .variable-entry code { overflow: hidden; color: var(--text); text-overflow: ellipsis; white-space: nowrap; }
  .trace-section { margin-top: 9px; }
  .event-list { display: flex; flex-direction: column; gap: 5px; }
  .event-item { display: grid; grid-template-columns: 35px 120px minmax(0, 1fr); gap: 7px; color: var(--text-dim); }
  .event-item span, .event-item small { color: var(--text-muted); }
  .runtime-controls { flex-wrap: wrap; margin-top: 9px; }
  .runtime-controls button { padding: 5px 7px; border: 1px solid var(--border); border-radius: 4px; opacity: .4; }
  .runtime-controls span { color: var(--text-muted); font-size: 9px; }
  .debug-empty { padding: 9px 2px; }
  .debug-empty.large { padding: 28px 12px; text-align: center; }
  @media (max-width: 760px) {
    .debugger-body { grid-template-columns: 1fr; }
    .session-list { border-right: 0; border-bottom: 1px solid var(--border-soft); }
    .debug-columns { grid-template-columns: 1fr; }
  }
</style>
