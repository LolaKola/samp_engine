<script lang="ts">
  import { get } from 'svelte/store';

  import type {
    GraphNode,
    Pin,
    PinType
  } from './types';

  import type {
    VisualNodeDiagnostic
  } from './diagnostics';

  import {
    PIN_COLORS,
    defaultValueFor
  } from './types';

  import {
    setPinValue,
    project,
    currentView,
    getActiveGraph
  } from './store';

  import { getNodePresentation } from '$lib/features/visual/graph';

  import { appSettings } from '$lib/stores/app';

  let {
    node,
    selected = false,
    breakpoint = false,
    diagnostics = [],
    onSelect,
    onDragStart,
    onPinDown,
    onOpenFunction,
    onOpenNested,
    onPinContextMenu,
    onAddInput
  }: {
    node: GraphNode;
    selected?: boolean;
    breakpoint?: boolean;
    diagnostics?: VisualNodeDiagnostic[];

    onSelect: (e: MouseEvent) => void;
    onDragStart: (e: MouseEvent) => void;
    onPinDown: (e: MouseEvent, pin: Pin) => void;
    onOpenFunction?: (fnId: string) => void;
    onOpenNested?: (nodeId: string) => void;

    onPinContextMenu?: (
      e: MouseEvent,
      pin: Pin
    ) => void;

    onAddInput?: (
      nodeId: string
    ) => void;
  } = $props();

  // ==========================================================================
  // BLUEPRINT NODE SETTINGS
  // ==========================================================================

  const nodeSettings = $derived(
    $appSettings.blueprintNodes
  );

  // ==========================================================================
  // NODE GRAPH STATE
  // ==========================================================================

  /**
   * Определяет входные пины, которые уже имеют соединения.
   *
   * Для подключённых входов скрываем ручной редактор значения,
   * поскольку источник данных теперь задаётся соединением.
   */
  const connectedPinIds = $derived.by(() => {
    void $project;
    void $currentView;

    const graph = getActiveGraph(
      get(project),
      get(currentView)
    );

    const set = new Set<string>();

    for (const connection of graph.connections) {
      if (connection.toNode === node.id) {
        set.add(connection.toPin);
      }
    }

    return set;
  });

  // Wildcard Array pins получают реальный тип элемента после подключения Array Get.
  // До подключения wildcard остаётся белым и не предлагает неверный literal editor.
  const arrayElementType = $derived.by((): PinType => {
    void $project;
    void $currentView;

    if (!node.kind.startsWith('array_')) {
      return 'wildcard';
    }

    const graph = getActiveGraph(
      get(project),
      get(currentView)
    );
    const arrayInput = node.pins.find((pin) =>
      pin.direction === 'input' &&
      pin.name.toLowerCase() === 'array'
    );

    if (!arrayInput) {
      return 'wildcard';
    }

    const connection = graph.connections.find((item) =>
      item.toNode === node.id &&
      item.toPin === arrayInput.id
    );
    const sourceNode = connection
      ? graph.nodes.find((item) => item.id === connection.fromNode)
      : undefined;
    const sourcePin = sourceNode && connection
      ? sourceNode.pins.find((pin) => pin.id === connection.fromPin)
      : undefined;

    if (
      sourceNode?.kind !== 'var_get' ||
      !sourcePin ||
      sourcePin.type === 'exec' ||
      sourcePin.type === 'wildcard'
    ) {
      return 'wildcard';
    }

    return sourcePin.type;
  });

  // Format String сохраняет wildcard до подключения, а после Wire показывает
  // реальный тип источника и использует соответствующий цвет пина.
  const formatArgumentTypes = $derived.by(() => {
    void $project;
    void $currentView;

    const resolved = new Map<string, PinType>();
    if (node.kind !== 'format_string') return resolved;

    const graph = getActiveGraph(get(project), get(currentView));
    for (const connection of graph.connections) {
      if (connection.toNode !== node.id) continue;
      const targetPin = node.pins.find((pin) => pin.id === connection.toPin);
      if (!targetPin || targetPin.dynamic !== true) continue;

      const sourceNode = graph.nodes.find((item) => item.id === connection.fromNode);
      const sourcePin = sourceNode?.pins.find((pin) => pin.id === connection.fromPin);
      if (!sourceNode || !sourcePin || sourcePin.type === 'exec') continue;

      let effectiveType = sourcePin.type;

      // For Each Element объявлен Wildcard, но его тип равен типу Array Variable.
      if (
        effectiveType === 'wildcard' &&
        (sourceNode.kind === 'array_for_each' ||
          sourceNode.kind === 'array_for_each_with_break')
      ) {
        const arrayInput = sourceNode.pins.find((pin) =>
          pin.direction === 'input' && pin.name.toLowerCase() === 'array'
        );
        const arrayConnection = arrayInput
          ? graph.connections.find((item) =>
              item.toNode === sourceNode.id && item.toPin === arrayInput.id
            )
          : undefined;
        const arrayNode = arrayConnection
          ? graph.nodes.find((item) => item.id === arrayConnection.fromNode)
          : undefined;
        const arrayOutput = arrayNode && arrayConnection
          ? arrayNode.pins.find((pin) => pin.id === arrayConnection.fromPin)
          : undefined;

        if (
          arrayNode?.kind === 'var_get' &&
          arrayOutput &&
          arrayOutput.type !== 'exec' &&
          arrayOutput.type !== 'wildcard'
        ) {
          effectiveType = arrayOutput.type;
        }
      }

      if (effectiveType !== 'wildcard') {
        resolved.set(targetPin.id, effectiveType);
      }
    }
    return resolved;
  });

  function displayPinType(pin: Pin): PinType {
    if (
      node.kind.startsWith('array_') &&
      (pin.containerKind === 'array' || pin.type === 'wildcard')
    ) {
      return arrayElementType;
    }

    if (node.kind === 'format_string' && pin.dynamic === true) {
      return formatArgumentTypes.get(pin.id) ?? 'wildcard';
    }

    return pin.type;
  }

  function pinColor(pin: Pin): string {
    const type = displayPinType(pin);
    return type === 'wildcard' ? '#ffffff' : PIN_COLORS[type];
  }

  const inputs = $derived(
    node.pins.filter(
      (pin) => pin.direction === 'input'
    )
  );

  const outputs = $derived(
    node.pins.filter(
      (pin) => pin.direction === 'output'
    )
  );

  // UI-семантика узла вычисляется независимым Graph presentation модулем.
  const presentation = $derived(
    getNodePresentation(node.kind)
  );

  const isGet = $derived(presentation.isGet);
  const isSet = $derived(presentation.isSet);
  const isPure = $derived(presentation.isPure);
  const isStructNode = $derived(presentation.isStructNode);
  const canAddMathInput = $derived(presentation.canAddMathInput);
  const isEvent = $derived(presentation.isEvent);
  const isFunctionNode = $derived(presentation.isFunctionNode);

  const accentColor = $derived(presentation.accentColor);
  const category = $derived(presentation.category);

  // ==========================================================================
  // DIAGNOSTICS
  // ==========================================================================

  const diagnosticSummary = $derived(
    diagnostics
      .map((diagnostic) => {
        return `[${diagnostic.code}] ${diagnostic.message}`;
      })
      .join('\n')
  );

  // ==========================================================================
  // PIN VALUES
  // ==========================================================================

  function isArrayPin(pin: Pin): boolean {
    if (pin.containerKind === 'array') return true;

    // Legacy Array Operations до появления containerKind.
    if (
      node.kind.startsWith('array_') &&
      pin.direction === 'input' &&
      pin.name.toLowerCase() === 'array'
    ) {
      return true;
    }

    // Старые Variable Get / Set определяем по метаданным Variable.
    if (node.kind === 'var_get' || node.kind === 'var_set') {
      const currentProject = get(project);
      const variable = [
        ...currentProject.globals,
        ...currentProject.functions.flatMap((fn) => fn.localVariables)
      ].find((item) => item.id === node.varId);

      return Boolean(
        variable?.containerKind === 'array' ||
        (variable?.containerKind === undefined &&
          Number.isInteger(variable?.arrayCapacity) &&
          (variable?.arrayCapacity ?? 0) > 0)
      );
    }

    return false;
  }

  function pinVal(pin: Pin): string {
    return (
      node.pinValues?.[pin.id] ??
      defaultValueFor(displayPinType(pin))
    );
  }

  function onVal(
    pin: Pin,
    value: string
  ): void {
    setPinValue(
      node.id,
      pin.id,
      value
    );
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="node"
  class:modern={nodeSettings.style === 'modern'}
  class:classic={nodeSettings.style === 'classic'}
  class:minimal={nodeSettings.style === 'minimal'}
  class:compact={nodeSettings.density === 'compact'}
  class:comfortable={nodeSettings.density === 'comfortable'}
  class:selected
  class:pure={isPure}
  class:struct-node={isStructNode}
  class:get={isGet}
  class:set={isSet}
  class:is-event={isEvent}
  class:is-function={isFunctionNode}
  class:has-diagnostic={diagnostics.length > 0}
  class:has-breakpoint={breakpoint}
  class:no-category={!nodeSettings.showCategory}
  class:no-subtitles={!nodeSettings.showSubtitles}
  class:no-pin-labels={!nodeSettings.showPinLabels}
  class:no-shadow={!nodeSettings.showShadows}
  title={diagnosticSummary || undefined}
  data-node-id={node.id}
  style={`
    left: ${node.x}px;
    top: ${node.y}px;
    --head: ${accentColor};
    --node-radius: ${nodeSettings.cornerRadius}px;
    --node-min-width: ${nodeSettings.minWidth}px;
    --node-pin-size: ${nodeSettings.pinSize}px;
  `}
  onmousedown={(e) => {
    if (
      (e.target as HTMLElement).closest(
        '.pin, input, select'
      )
    ) {
      return;
    }

    onSelect(e);
    onDragStart(e);
  }}
  ondblclick={(e) => {
    if (
      (node.kind === 'collapsed_nodes' || node.kind === 'macro') &&
      node.nestedGraph &&
      onOpenNested
    ) {
      e.stopPropagation();
      onOpenNested(node.id);
    } else if (
      node.kind === 'call' &&
      node.functionId &&
      onOpenFunction
    ) {
      e.stopPropagation();
      onOpenFunction(node.functionId);
    }
  }}
>
  <!-- ==================================================================== -->
  {#if breakpoint}
    <span class="breakpoint-marker" aria-label="Точка останова" title="Breakpoint">●</span>
  {/if}

  <!-- DIAGNOSTIC MARKER                                                    -->
  <!-- ==================================================================== -->

  {#if diagnostics.length > 0}
    <span
      class="diagnostic-marker"
      aria-label={`Количество диагностик: ${diagnostics.length}`}
      title={diagnosticSummary}
    >
      {diagnostics.length > 1
        ? diagnostics.length
        : '!'}
    </span>
  {/if}

  <!-- ==================================================================== -->
  <!-- VARIABLE GET NODE                                                    -->
  <!-- ==================================================================== -->

  {#if isGet}
    <div class="get-body">
      <div class="get-accent"></div>

      <div class="get-label">
        {#if nodeSettings.showCategory}
          <span class="category">VARIABLE GET</span>
        {/if}

        <span class="get-title">Get</span>

        <span class="get-sub">
          {node.subtitle}
        </span>
      </div>

      {#each outputs as pin (pin.id)}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="get-pin-row"
          onmousedown={(e) => {
            e.stopPropagation();
            onPinDown(e, pin);
          }}
        >
          {#if nodeSettings.showPinLabels}
            <span class="pname">
              {pin.name}
            </span>
          {/if}

          <span
            class="pin"
            class:exec={pin.type === 'exec'}
            class:array={isArrayPin(pin)}
            data-pin={pin.id}
            style={`--pc: ${pinColor(pin)}`}
          ></span>
        </div>
      {/each}
    </div>

  <!-- ==================================================================== -->
  <!-- REGULAR NODE                                                         -->
  <!-- ==================================================================== -->

  {:else}
    <div class="head">
      <div class="head-accent"></div>

      <div class="head-content">
        <div class="head-top">
          {#if nodeSettings.showCategory}
            <span class="category">
              {category}
            </span>
          {/if}

          {#if node.subtitle && nodeSettings.showSubtitles}
            <span class="sub">
              {node.subtitle}
            </span>
          {/if}
        </div>

        <div class="head-main">
          <span class="title">
            {node.title}
          </span>

          {#if node.kind === 'call'}
            <span class="open-function-hint" title="Открыть функцию двойным кликом">↗</span>
          {:else if node.kind === 'collapsed_nodes' || node.kind === 'macro'}
            <span class="open-function-hint" title="Открыть вложенный граф двойным кликом">▣</span>
          {/if}
        </div>
      </div>
    </div>

    <div class="body">
      <!-- ============================================================== -->
      <!-- INPUT PINS                                                     -->
      <!-- ============================================================== -->

      <div class="col in">
        {#each inputs as pin (pin.id)}
          {@const effectiveType = displayPinType(pin)}
          <div
            class="row"
            class:has-value={effectiveType !== 'exec' && effectiveType !== 'wildcard' && !isArrayPin(pin) && !connectedPinIds.has(pin.id)}
          >
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <span
              class="pin"
              class:exec={effectiveType === 'exec'}
              class:array={isArrayPin(pin)}
              class:connected={connectedPinIds.has(pin.id)}
              data-pin={pin.id}
              style={`--pc: ${pinColor(pin)}`}
              onmousedown={(e) => {
                e.stopPropagation();
                onPinDown(e, pin);
              }}
              oncontextmenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                onPinContextMenu?.(e, pin);
              }}
            ></span>

            {#if nodeSettings.showPinLabels}
              <span class="pname">
                {pin.name}
              </span>
            {/if}

            {#if effectiveType !== 'exec' && effectiveType !== 'wildcard' && !isArrayPin(pin) && !connectedPinIds.has(pin.id)}
              {#if effectiveType === 'boolean'}
                <input
                  type="checkbox"
                  class="pin-edit bool"
                  checked={
                    pinVal(pin) === 'true' ||
                    pinVal(pin) === '1'
                  }
                  onchange={(e) =>
                    onVal(
                      pin,
                      (e.currentTarget as HTMLInputElement).checked
                        ? 'true'
                        : 'false'
                    )}
                  onmousedown={(e) => e.stopPropagation()}
                />

              {:else if effectiveType === 'integer'}
                <input
                  type="number"
                  step="1"
                  class="pin-edit"
                  value={pinVal(pin)}
                  oninput={(e) =>
                    onVal(
                      pin,
                      (e.currentTarget as HTMLInputElement).value
                    )}
                  onmousedown={(e) => e.stopPropagation()}
                />

              {:else if effectiveType === 'float'}
                <input
                  type="number"
                  step="any"
                  class="pin-edit"
                  value={pinVal(pin)}
                  oninput={(e) =>
                    onVal(
                      pin,
                      (e.currentTarget as HTMLInputElement).value
                    )}
                  onmousedown={(e) => e.stopPropagation()}
                />

              {:else}
                <input
                  type="text"
                  class="pin-edit wide"
                  value={pinVal(pin)}
                  placeholder={
                    effectiveType === 'vector'
                      ? 'x, y, z'
                      : effectiveType === 'vector2d'
                        ? 'x, y'
                        : effectiveType === 'rotator'
                          ? 'pitch, yaw, roll'
                          : effectiveType === 'transform'
                            ? 'location xyz, rotation pyr, scale xyz'
                            : ''
                  }
                  oninput={(e) =>
                    onVal(
                      pin,
                      (e.currentTarget as HTMLInputElement).value
                    )}
                  onmousedown={(e) => e.stopPropagation()}
                />
              {/if}
            {/if}
          </div>
        {/each}
      </div>

        {#if canAddMathInput}
          <button
            type="button"
            class="add-input-pin"
            title="Добавить входной параметр"
            onmousedown={(e) => e.stopPropagation()}
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => onAddInput?.(node.id)}
          >
            <span>+</span>
          </button>
        {/if}

      <!-- ============================================================== -->
      <!-- OUTPUT PINS                                                    -->
      <!-- ============================================================== -->

      <div class="col out">
        {#each outputs as pin (pin.id)}
          {@const effectiveType = displayPinType(pin)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="row out"
            onmousedown={(e) => {
              e.stopPropagation();
              onPinDown(e, pin);
            }}
          >
            {#if nodeSettings.showPinLabels}
              <span class="pname">
                {pin.name}
              </span>
            {/if}

            <span
              class="pin"
              class:exec={effectiveType === 'exec'}
              class:array={isArrayPin(pin)}
              data-pin={pin.id}
              style={`--pc: ${pinColor(pin)}`}
              oncontextmenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                onPinContextMenu?.(e, pin);
              }}
            ></span>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Диагностики выводятся внизу карточки, а не только в tooltip. -->
  {#if diagnostics.length > 0}
    <div class="node-diagnostics" role="status" aria-label="Ошибки этой ноды">
      {#each diagnostics.slice(0, 3) as diagnostic, index (`${diagnostic.code}-${index}`)}
        <div
          class="node-diagnostic"
          class:error={diagnostic.severity === 'error'}
          class:warning={diagnostic.severity === 'warning'}
          title={diagnostic.code}
        >
          <span class="node-diagnostic-severity">
            {diagnostic.severity === 'error' ? 'ERROR' : diagnostic.severity === 'warning' ? 'WARNING' : diagnostic.severity.toUpperCase()}
          </span>
          <span class="node-diagnostic-message">{diagnostic.message}</span>
        </div>
      {/each}
      {#if diagnostics.length > 3}
        <div class="node-diagnostic-more">Ещё {diagnostics.length - 3} сообщений — см. Compiler Panel</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  /* ========================================================================
     NODE BASE
     ======================================================================== */

  .node {
    position: absolute;

    min-width: var(--node-min-width, 190px);

    background: #171c25;

    border: 1px solid #303a49;
    border-radius: var(--node-radius, 10px);

    color: #e8edf5;

    user-select: none;
    z-index: 2;

    overflow: visible;

    transition:
      border-color 0.12s ease,
      background 0.12s ease,
      box-shadow 0.12s ease;
  }

  .node.no-shadow {
    box-shadow: none;
  }

  .node:not(.no-shadow) {
    box-shadow:
      0 7px 22px rgba(0, 0, 0, 0.38),
      0 1px 2px rgba(0, 0, 0, 0.45);
  }

  .node:hover {
    border-color: #465469;
  }

  /* ========================================================================
     NODE SELECTION
     ======================================================================== */

  .node.selected {
    border-color: #ff8b45;

    box-shadow:
      0 0 0 1px rgba(255, 139, 69, 0.8),
      0 0 0 3px rgba(255, 139, 69, 0.13),
      0 9px 28px rgba(0, 0, 0, 0.45);
  }

  .node.no-shadow.selected {
    box-shadow:
      0 0 0 1px rgba(255, 139, 69, 0.85),
      0 0 0 3px rgba(255, 139, 69, 0.13);
  }

  /* ========================================================================
     MODERN STYLE
     ======================================================================== */

  .node.modern {
    background:
      linear-gradient(
        180deg,
        #1b222d 0%,
        #151a22 100%
      );

    border-color: #303b4b;
  }

  .node.modern .head {
    position: relative;

    padding: 11px 13px 10px;

    background:
      linear-gradient(
        180deg,
        #242d3a 0%,
        #202834 100%
      );

    border-radius:
      calc(var(--node-radius, 10px) - 1px)
      calc(var(--node-radius, 10px) - 1px)
      0 0;

    border-bottom: 1px solid rgba(255, 255, 255, 0.055);
  }

  .node.modern .head-accent {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;

    height: 3px;

    border-radius:
      var(--node-radius, 10px)
      var(--node-radius, 10px)
      0 0;

    background: var(--head);
    opacity: 0.95;
  }

  .node.modern .category {
    color: var(--head);
  }

  .node.modern .body {
    padding-top: 9px;
    padding-bottom: 10px;
  }

  /* ========================================================================
     CLASSIC STYLE
     ======================================================================== */

  .node.classic {
    background: #1a1e26;
    border-color: #3a4351;
  }

  .node.classic .head {
    position: relative;

    padding: 9px 12px 8px;

    background: var(--head);

    border-radius:
      calc(var(--node-radius, 10px) - 1px)
      calc(var(--node-radius, 10px) - 1px)
      0 0;
  }

  .node.classic .head-accent {
    display: none;
  }

  .node.classic .category {
    color: rgba(255, 255, 255, 0.72);
  }

  .node.classic .body {
    padding-top: 8px;
    padding-bottom: 9px;
  }

  /* ========================================================================
     MINIMAL STYLE
     ======================================================================== */

  .node.minimal {
    /*
     * Все Blueprint Nodes должны оставаться absolute:
     * координаты left/top задаются моделью Visual Graph.
     *
     * position: relative здесь ломает расположение узлов
     * и может отправлять их за видимую область Canvas.
     */
    position: absolute;

    background: #151a22;

    border-color: #354052;
  }

  .node.minimal::before {
    content: '';

    position: absolute;

    top: 5px;
    bottom: 5px;
    left: 0;

    width: 3px;

    border-radius: 0 3px 3px 0;

    background: var(--head);
    z-index: 3;
  }

  .node.minimal .head {
    padding: 9px 12px 8px 15px;

    background: transparent;

    border-bottom: 1px solid #2b3441;

    border-radius:
      calc(var(--node-radius, 10px) - 1px)
      calc(var(--node-radius, 10px) - 1px)
      0 0;
  }

  .node.minimal .head-accent {
    display: none;
  }

  .node.minimal .category {
    color: var(--head);
  }

  .node.minimal .body {
    padding-top: 7px;
    padding-bottom: 8px;
  }

  /* ========================================================================
     BLUEPRINT STRUCT NODES — MAKE / BREAK
     ======================================================================== */

  .node.struct-node {
    border-color: #315d85;
    background: #152231;
  }

  .node.struct-node .head {
    background:
      linear-gradient(
        180deg,
        #285985 0%,
        #1e4367 100%
      );

    border-bottom: 1px solid rgba(125, 185, 240, 0.22);
  }

  .node.struct-node .head-accent {
    background: #65b5ff;
    opacity: 1;
  }

  .node.struct-node .category {
    color: #b6dcff;
  }

  .node.struct-node .title {
    color: #f0f8ff;
  }

  .node.struct-node .body {
    padding-top: 6px;
    padding-bottom: 7px;
  }

  .node.struct-node .pname {
    color: #c4d9ef;
  }

  /* ========================================================================
     ADD INPUT PIN BUTTON
     ======================================================================== */

  .add-input-pin {
    display: flex;
    align-items: center;
    justify-content: center;

    width: calc(100% - 16px);
    min-height: 21px;

    margin: 3px 8px 2px;
    padding: 0;

    border: 1px dashed #45576e;
    border-radius: 5px;

    background: rgba(91, 126, 165, 0.08);

    color: #9eb4cd;

    cursor: pointer;

    transition:
      background 0.12s ease,
      border-color 0.12s ease,
      color 0.12s ease;
  }

  .add-input-pin span {
    font-size: 15px;
    font-weight: 750;
    line-height: 1;
  }

  .add-input-pin:hover {
    background: rgba(91, 156, 255, 0.18);
    border-color: #669bd0;
    color: #d7edff;
  }

  .node.compact .add-input-pin {
    min-height: 17px;
    margin-top: 1px;
  }

  /* ========================================================================
     NODE HEADER
     ======================================================================== */

  .head {
    display: flex;
    flex-direction: column;
    gap: 5px;

    min-height: 34px;
  }

  .head-content {
    display: flex;
    flex-direction: column;
    gap: 4px;

    min-width: 0;
  }

  .head-top {
    display: flex;
    align-items: center;
    justify-content: space-between;

    gap: 10px;

    min-width: 0;
  }

  .category {
    display: inline-flex;
    align-items: center;

    color: #85a9d8;

    font-size: 8px;
    line-height: 1.2;
    font-weight: 800;

    letter-spacing: 0.95px;
    text-transform: uppercase;

    white-space: nowrap;
  }

  .sub {
    max-width: 120px;

    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;

    color: rgba(220, 229, 242, 0.55);

    font-size: 9px;
    font-weight: 550;
  }

  .head-main {
    display: flex;
    align-items: center;
    justify-content: space-between;

    min-width: 0;
    gap: 8px;
  }

  .title {
    color: #f0f3f8;

    font-size: 12.5px;
    line-height: 1.3;
    font-weight: 720;

    overflow-wrap: anywhere;
  }

  .open-function-hint {
    flex-shrink: 0;

    display: grid;
    place-items: center;

    width: 17px;
    height: 17px;

    border-radius: 5px;

    background: rgba(255, 255, 255, 0.07);
    color: rgba(255, 255, 255, 0.6);

    font-size: 12px;
    font-weight: 700;
  }

  /* ========================================================================
     NODE BODY AND PIN COLUMNS
     ======================================================================== */

  .body {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;

    gap: 12px;

    min-height: 12px;

    padding-left: 0;
    padding-right: 0;
  }

  .col {
    display: flex;
    flex-direction: column;
    gap: 5px;

    min-width: 0;
  }

  .col.in {
    align-items: flex-start;
  }

  .col.out {
    align-items: flex-end;
    margin-left: auto;
  }

  .row {
    display: flex;
    align-items: center;

    gap: 7px;

    min-height: 25px;

    padding: 2px 10px;
  }

  .row.has-value {
    min-height: 29px;
  }

  .row.out {
    justify-content: flex-end;
  }

  .pname {
    color: #b6c0cf;

    font-size: 10.5px;
    line-height: 1.25;
    font-weight: 520;

    white-space: nowrap;
  }

  .node.modern .pname {
    color: #c1ccdc;
  }

  .node.minimal .pname {
    color: #aab6c8;
  }

  .no-category .category {
    display: none;
  }

  .no-subtitles .sub {
    display: none;
  }

  .no-pin-labels .pname {
    display: none;
  }

  /* ========================================================================
     PINS
     ======================================================================== */

  .pin {
    display: inline-block;

    width: var(--node-pin-size, 12px);
    height: var(--node-pin-size, 12px);

    box-sizing: border-box;

    border-radius: 50%;

    background: var(--pc);

    border: 2px solid #141923;

    box-shadow:
      0 0 0 1px var(--pc),
      0 0 7px color-mix(in srgb, var(--pc) 18%, transparent);

    cursor: crosshair;
    flex-shrink: 0;

    transition:
      transform 0.12s ease,
      box-shadow 0.12s ease;
  }

  .node.classic .pin {
    border-color: #1a1e26;
  }

  .node.minimal .pin {
    border-color: #151a22;
  }

  .pin:hover {
    transform: scale(1.2);

    box-shadow:
      0 0 0 2px var(--pc),
      0 0 10px color-mix(in srgb, var(--pc) 45%, transparent);
  }

  .pin.connected {
    box-shadow:
      0 0 0 1px var(--pc),
      0 0 8px color-mix(in srgb, var(--pc) 32%, transparent);
  }

  .pin:not(.exec) {
    border-radius: 50%;
    box-shadow:
      0 0 0 1px var(--pc),
      inset 0 0 0 1px rgba(255, 255, 255, 0.12),
      0 0 7px color-mix(in srgb, var(--pc) 18%, transparent);
  }

  /* Квадратная форма зарезервирована только для специального Array pin. */
  .pin.array {
    border-radius: 2px;
    box-shadow:
      0 0 0 1px var(--pc),
      inset 0 0 0 1px rgba(255, 255, 255, 0.12),
      0 0 8px color-mix(in srgb, var(--pc) 28%, transparent);
  }

  .pin.exec {
    width: calc(var(--node-pin-size, 12px) + 1px);
    height: calc(var(--node-pin-size, 12px) + 1px);

    border-radius: 2px;

    clip-path:
      polygon(
        0 0,
        70% 0,
        100% 50%,
        70% 100%,
        0 100%
      );

    border: none;

    box-shadow: none;
  }

  /* ========================================================================
     PIN VALUE EDITORS
     ======================================================================== */

  .pin-edit {
    width: 58px;
    min-width: 0;

    padding: 3px 6px;

    font-family: inherit;
    font-size: 10.5px;
    line-height: 1.25;

    background: #10151d;

    border: 1px solid #354153;
    border-radius: 5px;

    color: #e4ebf6;

    outline: none;

    transition:
      border-color 0.12s ease,
      background 0.12s ease;
  }

  .pin-edit:hover {
    border-color: #52647e;
  }

  .pin-edit:focus {
    border-color: #ff9a5d;
    background: #151c27;
  }

  .pin-edit.wide {
    width: 92px;
  }

  .pin-edit.bool {
    width: auto;

    accent-color: #ff8b45;
  }

  /* ========================================================================
     COMPACT DENSITY
     ======================================================================== */

  .node.compact .head {
    min-height: 28px;
    padding-top: 7px;
    padding-bottom: 6px;
  }

  .node.compact .head-content {
    gap: 2px;
  }

  .node.compact .head-top {
    gap: 6px;
  }

  .node.compact .category {
    font-size: 7px;
  }

  .node.compact .title {
    font-size: 11.5px;
  }

  .node.compact .body {
    gap: 7px;
    padding-top: 5px;
    padding-bottom: 6px;
  }

  .node.compact .col {
    gap: 2px;
  }

  .node.compact .row {
    min-height: 20px;
    padding: 1px 8px;
    gap: 5px;
  }

  .node.compact .row.has-value {
    min-height: 24px;
  }

  .node.compact .pname {
    font-size: 9.5px;
  }

  .node.compact .pin-edit {
    padding: 2px 4px;
    font-size: 9.5px;
  }

  /* ========================================================================
     PURE NODES
     ======================================================================== */

  .node.pure {
    border-radius: var(--node-radius, 10px);
  }

  .node.pure .head {
    min-height: 29px;
  }

  /* ========================================================================
     VARIABLE GET NODE
     ======================================================================== */

  .node.get {
    min-width: 0;

    overflow: hidden;

    background:
      linear-gradient(
        135deg,
        #29213a 0%,
        #1e1a2c 100%
      );

    border-color: #56416f;
  }

  .node.get.selected {
    border-color: #ff8b45;
  }

  .get-body {
    position: relative;

    display: flex;
    align-items: center;

    gap: 10px;

    min-height: 42px;

    padding: 8px 11px 8px 13px;
  }

  .get-accent {
    position: absolute;

    top: 0;
    bottom: 0;
    left: 0;

    width: 3px;

    background: #aa7be2;
  }

  .get-label {
    display: flex;
    flex-direction: column;

    gap: 3px;
    min-width: 0;
  }

  .get-title {
    color: #c59bf0;

    font-size: 9px;
    line-height: 1;

    font-weight: 800;
    letter-spacing: 0.8px;
    text-transform: uppercase;
  }

  .get-sub {
    color: #f1e9fa;

    font-size: 11.5px;
    line-height: 1.2;

    font-weight: 680;

    overflow-wrap: anywhere;
  }

  .get-pin-row {
    display: flex;
    align-items: center;

    gap: 7px;

    margin-left: auto;
  }

  .node.get .category {
    color: #c59bf0;
  }

  .node.get .pname {
    color: #d3c3e6;
    font-size: 9.5px;
  }

  .node.get .pin {
    border-color: #211b30;
  }

  /* ========================================================================
     DIAGNOSTICS
     ======================================================================== */

  .node.has-diagnostic {
    border-color: #e5484d;

    box-shadow:
      0 0 0 1px rgba(229, 72, 77, 0.72),
      0 0 18px rgba(229, 72, 77, 0.2),
      0 7px 22px rgba(0, 0, 0, 0.38);
  }

  .node.has-diagnostic.selected {
    border-color: #ff8b45;

    box-shadow:
      0 0 0 1px #ff8b45,
      0 0 0 3px rgba(229, 72, 77, 0.4),
      0 9px 28px rgba(0, 0, 0, 0.45);
  }

  .node-diagnostics {
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 7px 9px;
    border-top: 1px solid rgba(229, 72, 77, 0.35);
    background: rgba(25, 16, 20, 0.96);
    max-width: 360px;
  }

  .node-diagnostic {
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    display: flex;
    align-items: flex-start;
    gap: 6px;
    min-width: 0;
    color: #ffd9d9;
    font-size: 10px;
    line-height: 1.35;
  }

  .node-diagnostic.warning {
    color: #ffe4a3;
  }

  .node-diagnostic-severity {
    flex: 0 0 auto;
    font-size: 8px;
    font-weight: 850;
    letter-spacing: 0.35px;
  }

  .node-diagnostic-message {
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
    min-width: 0;
    overflow-wrap: anywhere;
    white-space: normal;
  }

  .node-diagnostic-more {
    color: #c4a9ad;
    font-size: 9px;
  }

  .breakpoint-marker {
    position: absolute;
    top: -9px;
    left: -9px;
    z-index: 7;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    color: #fff;
    background: #d83a42;
    border: 2px solid #171b24;
    border-radius: 50%;
    box-shadow: 0 0 0 1px rgba(255, 90, 90, 0.55), 0 2px 8px rgba(0, 0, 0, 0.45);
    font-size: 10px;
    line-height: 1;
    pointer-events: none;
  }

  .node.has-breakpoint {
    box-shadow: 0 0 0 1px rgba(216, 58, 66, 0.42), 0 7px 22px rgba(0, 0, 0, 0.38);
  }

  .diagnostic-marker {
    position: absolute;

    top: -8px;
    right: -8px;

    z-index: 6;

    min-width: 20px;
    height: 20px;

    padding: 0 5px;

    display: grid;
    place-items: center;

    border-radius: 999px;
    border: 2px solid #171c25;

    background: #e5484d;
    color: #fff;

    font-size: 10px;
    font-weight: 850;
    line-height: 1;

    box-shadow:
      0 2px 8px rgba(0, 0, 0, 0.45);

    pointer-events: auto;
    cursor: help;
  }
</style>