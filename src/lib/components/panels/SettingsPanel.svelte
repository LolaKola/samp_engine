<script lang="ts">
  import {
      appSettings,
      DEFAULT_BLUEPRINT_WIRE_SETTINGS,
      DEFAULT_BLUEPRINT_NODE_SETTINGS,
      DEFAULT_BLUEPRINT_CANVAS_SETTINGS,
      type BlueprintWireSettings,
      type BlueprintNodeSettings,
      type BlueprintCanvasSettings
  } from '$lib/stores/app';


  import { open } from '@tauri-apps/plugin-dialog';

  import LayoutGrid from '@lucide/svelte/icons/layout-grid';
  import FolderSearch from '@lucide/svelte/icons/folder-search';
  import Settings from '@lucide/svelte/icons/settings';
  import Gamepad2 from '@lucide/svelte/icons/gamepad-2';
  import GitBranch from '@lucide/svelte/icons/git-branch';
  import Blocks from '@lucide/svelte/icons/blocks';

  import PanelShell from '$lib/components/PanelShell.svelte';
  import ThemeSelector from '$lib/components/settings/ThemeSelector.svelte';

  // ==========================================================================
  // GTA SAN ANDREAS
  // ==========================================================================

  async function pickGta() {
    const dir = await open({
      directory: true,
      multiple: false,
      title: 'Папка GTA San Andreas'
    });

    if (!dir || typeof dir !== 'string') {
      return;
    }

    appSettings.update((settings) => ({
      ...settings,
      gta_sa_path: dir
    }));
  }

  // ==========================================================================
  // BLUEPRINT WIRES
  // ==========================================================================

  /**
   * Обновляет только заданные свойства соединений.
   *
   * Остальные настройки приложения остаются нетронутыми.
   */
  function updateBlueprintWires(
    patch: Partial<BlueprintWireSettings>
  ): void {
    appSettings.update((settings) => ({
      ...settings,

      blueprintWires: {
        ...settings.blueprintWires,
        ...patch
      }
    }));
  }

  /**
   * Восстанавливает параметры линий по умолчанию.
   */
  function resetBlueprintWires(): void {
    updateBlueprintWires({
      ...DEFAULT_BLUEPRINT_WIRE_SETTINGS
    });
  }

  // ==========================================================================
  // BLUEPRINT NODE APPEARANCE
  // ==========================================================================

  /**
   * Меняет оформление нод без изменения данных VisualProject.
   */
  function updateBlueprintNodes(
    patch: Partial<BlueprintNodeSettings>
  ): void {
    appSettings.update((settings) => ({
      ...settings,

      blueprintNodes: {
        ...settings.blueprintNodes,
        ...patch
      }
    }));
  }

  /**
   * Возвращает стандартное оформление Blueprint Nodes.
   */
  function resetBlueprintNodes(): void {
    updateBlueprintNodes({
      ...DEFAULT_BLUEPRINT_NODE_SETTINGS
    });
  }

  /**
   * Обновляет настройки перемещения нод.
   *
   * Остальные настройки приложения не затрагиваются.
   */
  function updateBlueprintCanvas(
    patch: Partial<BlueprintCanvasSettings>
  ): void {
    appSettings.update((settings) => ({
      ...settings,

      blueprintCanvas: {
        ...settings.blueprintCanvas,
        ...patch
      }
    }));
  }

  /**
   * Восстанавливает поведение Blueprint Canvas по умолчанию.
   *
   * По умолчанию привязка отключена.
   */
  function resetBlueprintCanvas(): void {
    updateBlueprintCanvas({
      ...DEFAULT_BLUEPRINT_CANVAS_SETTINGS
    });
  }
</script>

<PanelShell
  icon={Settings}
  title="Настройки"
  subtitle="Пути к игре и параметры приложения"
>
  <div class="cards">
  
    <!-- ================================================================== -->
    <!-- APPLICATION THEMES                                                  -->
    <!-- ================================================================== -->

    <ThemeSelector />

    <!-- ================================================================== -->
    <!-- GTA SAN ANDREAS                                                     -->
    <!-- ================================================================== -->

    <section class="card">
      <div class="card-head">
        <div class="cicon gta">
          <Gamepad2 size={16} />
        </div>

        <div>
          <h3>GTA San Andreas</h3>

          <p>
            Путь к игре для Map Editor: .img / .txd / .dff / .col,
            превью объектов, NPC и машин.
          </p>
        </div>
      </div>

      <div class="row">
        <input
          value={$appSettings.gta_sa_path}
          placeholder="C:\Program Files\Rockstar Games\GTA San Andreas"
          spellcheck="false"
          oninput={(e) =>
            appSettings.update((settings) => ({
              ...settings,
              gta_sa_path: e.currentTarget.value
            }))}
        />

        <button class="btn" onclick={pickGta}>
          <FolderSearch size={15} />
          Обзор
        </button>
      </div>

      {#if $appSettings.gta_sa_path}
        <div class="path-ok">
          <span class="dot"></span>
          Путь указан — ассеты доступны
        </div>
      {/if}
    </section>

    <!-- ================================================================== -->
    <!-- BLUEPRINT WIRES                                                     -->
    <!-- ================================================================== -->

    <section class="card">
      <div class="card-head">
        <div class="cicon wires">
          <GitBranch size={16} />
        </div>

        <div>
          <h3>Blueprint — соединения</h3>

          <p>
            Настройка маршрутизации проводов между входными и выходными
            пинами визуальных узлов.
          </p>
        </div>
      </div>

      <div class="wire-grid">

        <!-- WIRE STYLE -->
        <label class="wire-field">
          <span>Стиль соединений</span>

          <select
            value={$appSettings.blueprintWires.style}
            onchange={(e) =>
              updateBlueprintWires({
                style: e.currentTarget.value as BlueprintWireSettings['style']
              })}
          >
            <option value="bezier">
              Bezier — плавные линии
            </option>

            <option value="manhattan">
              Manhattan — углы 90°
            </option>

            <option value="subway">
              Subway — диагонали 45°
            </option>
          </select>

          <small>
            Выбери способ построения соединений.
          </small>
        </label>

        <!-- THICKNESS -->
        <label class="wire-field">
          <span class="range-heading">
            Толщина линии
            <strong>
              {$appSettings.blueprintWires.thickness.toFixed(2)} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="1"
            max="5"
            step="0.25"
            value={$appSettings.blueprintWires.thickness}
            oninput={(e) =>
              updateBlueprintWires({
                thickness: Number(e.currentTarget.value)
              })}
          />

          <small>
            Толщина отображаемых соединений.
          </small>
        </label>

        <!-- CORNER RADIUS -->
        <label class="wire-field">
          <span class="range-heading">
            Радиус углов
            <strong>
              {$appSettings.blueprintWires.cornerRadius} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="0"
            max="24"
            step="1"
            value={$appSettings.blueprintWires.cornerRadius}
            oninput={(e) =>
              updateBlueprintWires({
                cornerRadius: Number(e.currentTarget.value)
              })}
          />

          <small>
            Скругление поворотов Manhattan и Subway.
          </small>
        </label>

        <!-- LEAD LENGTH -->
        <label class="wire-field">
          <span class="range-heading">
            Вынос от пина
            <strong>
              {$appSettings.blueprintWires.leadLength} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="8"
            max="80"
            step="2"
            value={$appSettings.blueprintWires.leadLength}
            oninput={(e) =>
              updateBlueprintWires({
                leadLength: Number(e.currentTarget.value)
              })}
          />

          <small>
            Расстояние прямого участка перед поворотом.
          </small>
        </label>

        <!-- OPACITY -->
        <label class="wire-field">
          <span class="range-heading">
            Непрозрачность
            <strong>
              {Math.round($appSettings.blueprintWires.opacity * 100)}%
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="0.25"
            max="1"
            step="0.05"
            value={$appSettings.blueprintWires.opacity}
            oninput={(e) =>
              updateBlueprintWires({
                opacity: Number(e.currentTarget.value)
              })}
          />

          <small>
            Прозрачность всех соединений графа.
          </small>
        </label>

      </div>

      <div class="wire-footer">
        <div class="wire-status">
          <span class="wire-status-dot"></span>
          Настройки применяются автоматически
        </div>

        <button
          type="button"
          class="btn reset"
          onclick={resetBlueprintWires}
        >
          Сбросить настройки
        </button>
      </div>
    </section>

    <!-- ================================================================== -->
    <!-- BLUEPRINT CANVAS MOVEMENT                                         -->
    <!-- ================================================================== -->

    <section class="card">
      <div class="card-head">
        <div class="cicon nodes">
          <LayoutGrid size={16} />
        </div>

        <div>
          <h3>Blueprint — перемещение нод</h3>

          <p>
            Управление позиционированием узлов на рабочей области.
            Настройки применяются ко всем Blueprint-графам.
          </p>
        </div>
      </div>

      <div class="node-grid">

        <!-- GRID SIZE -->
        <label class="node-field">
          <span>Размер сетки</span>

          <select
            value={$appSettings.blueprintCanvas.gridSize}
            onchange={(e) =>
              updateBlueprintCanvas({
                gridSize: Number(e.currentTarget.value)
              })}
          >
            <option value="12">12 px — очень мелкая</option>
            <option value="16">16 px — мелкая</option>
            <option value="24">24 px — стандартная</option>
            <option value="32">32 px — средняя</option>
            <option value="48">48 px — крупная</option>
            <option value="64">64 px — очень крупная</option>
          </select>

          <small>
            Интервал, на который будут перемещаться ноды
            при включённой привязке.
          </small>
        </label>

      </div>

      <div class="node-toggle-grid">

        <!-- SNAP TO GRID -->
        <label class="node-toggle">
          <input
            type="checkbox"
            checked={$appSettings.blueprintCanvas.snapToGrid}
            onchange={(e) =>
              updateBlueprintCanvas({
                snapToGrid: e.currentTarget.checked
              })}
          />

          <span>
            <strong>Привязка к сетке</strong>

            <small>
              Автоматически выравнивать ноды при перемещении.
              При выключении доступно свободное позиционирование.
            </small>
          </span>
        </label>

      </div>

      <div class="node-footer">
        <div class="node-status">
          <span class="node-status-dot"></span>

          {#if $appSettings.blueprintCanvas.snapToGrid}
            Привязка включена · шаг {$appSettings.blueprintCanvas.gridSize} px
          {:else}
            Свободное перемещение включено
          {/if}
        </div>

        <button
          type="button"
          class="btn reset"
          onclick={resetBlueprintCanvas}
        >
          Сбросить настройки
        </button>
      </div>
    </section>

    <!-- ================================================================== -->
    <!-- BLUEPRINT NODES                                                     -->
    <!-- ================================================================== -->

    <section class="card">
      <div class="card-head">
        <div class="cicon nodes">
          <Blocks size={16} />
        </div>

        <div>
          <h3>Blueprint — оформление нод</h3>

          <p>
            Внешний вид узлов, плотность расположения, заголовки,
            размеры пинов и визуальные эффекты.
          </p>
        </div>
      </div>

      <div class="node-grid">

        <!-- NODE STYLE -->
        <label class="node-field">
          <span>Стиль нод</span>

          <select
            value={$appSettings.blueprintNodes.style}
            onchange={(e) =>
              updateBlueprintNodes({
                style: e.currentTarget.value as BlueprintNodeSettings['style']
              })}
          >
            <option value="modern">
              Modern — современный
            </option>

            <option value="classic">
              Classic — классический Blueprint
            </option>

            <option value="minimal">
              Minimal — минималистичный
            </option>
          </select>

          <small>
            Выбери оформление заголовков и корпуса нод.
          </small>
        </label>

        <!-- NODE DENSITY -->
        <label class="node-field">
          <span>Плотность нод</span>

          <select
            value={$appSettings.blueprintNodes.density}
            onchange={(e) =>
              updateBlueprintNodes({
                density: e.currentTarget.value as BlueprintNodeSettings['density']
              })}
          >
            <option value="comfortable">
              Comfortable — свободная
            </option>

            <option value="compact">
              Compact — компактная
            </option>
          </select>

          <small>
            Уменьшает расстояния между пинами и высоту строк.
          </small>
        </label>

        <!-- CORNER RADIUS -->
        <label class="node-field">
          <span class="range-heading">
            Скругление углов
            <strong>
              {$appSettings.blueprintNodes.cornerRadius} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="2"
            max="20"
            step="1"
            value={$appSettings.blueprintNodes.cornerRadius}
            oninput={(e) =>
              updateBlueprintNodes({
                cornerRadius: Number(e.currentTarget.value)
              })}
          />

          <small>
            Радиус углов корпуса каждой ноды.
          </small>
        </label>

        <!-- MINIMUM WIDTH -->
        <label class="node-field">
          <span class="range-heading">
            Минимальная ширина
            <strong>
              {$appSettings.blueprintNodes.minWidth} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="150"
            max="300"
            step="5"
            value={$appSettings.blueprintNodes.minWidth}
            oninput={(e) =>
              updateBlueprintNodes({
                minWidth: Number(e.currentTarget.value)
              })}
          />

          <small>
            Минимальная ширина обычных нод.
          </small>
        </label>

        <!-- PIN SIZE -->
        <label class="node-field">
          <span class="range-heading">
            Размер пинов
            <strong>
              {$appSettings.blueprintNodes.pinSize} px
            </strong>
          </span>

          <input
            class="range"
            type="range"
            min="8"
            max="18"
            step="1"
            value={$appSettings.blueprintNodes.pinSize}
            oninput={(e) =>
              updateBlueprintNodes({
                pinSize: Number(e.currentTarget.value)
              })}
          />

          <small>
            Диаметр точек подключения и размер Exec Pins.
          </small>
        </label>

      </div>

      <div class="node-toggle-grid">

        <label class="node-toggle">
          <input
            type="checkbox"
            checked={$appSettings.blueprintNodes.showCategory}
            onchange={(e) =>
              updateBlueprintNodes({
                showCategory: e.currentTarget.checked
              })}
          />

          <span>
            <strong>Категории</strong>
            <small>EVENT, FLOW, MATH, FUNCTION, VARIABLE</small>
          </span>
        </label>

        <label class="node-toggle">
          <input
            type="checkbox"
            checked={$appSettings.blueprintNodes.showSubtitles}
            onchange={(e) =>
              updateBlueprintNodes({
                showSubtitles: e.currentTarget.checked
              })}
          />

          <span>
            <strong>Подзаголовки</strong>
            <small>Дополнительная информация о нодах</small>
          </span>
        </label>

        <label class="node-toggle">
          <input
            type="checkbox"
            checked={$appSettings.blueprintNodes.showPinLabels}
            onchange={(e) =>
              updateBlueprintNodes({
                showPinLabels: e.currentTarget.checked
              })}
          />

          <span>
            <strong>Названия пинов</strong>
            <small>Названия входов и выходов</small>
          </span>
        </label>

        <label class="node-toggle">
          <input
            type="checkbox"
            checked={$appSettings.blueprintNodes.showShadows}
            onchange={(e) =>
              updateBlueprintNodes({
                showShadows: e.currentTarget.checked
              })}
          />

          <span>
            <strong>Тени нод</strong>
            <small>Глубина и отделение от Canvas</small>
          </span>
        </label>

      </div>

      <div class="node-footer">
        <div class="node-status">
          <span class="node-status-dot"></span>
          Оформление применяется автоматически
        </div>

        <button
          type="button"
          class="btn reset"
          onclick={resetBlueprintNodes}
        >
          Сбросить оформление
        </button>
      </div>
    </section>

  </div>
</PanelShell>

<style>
  .cards {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 860px;
  }

  .card {
    padding: 16px 18px;
    background: var(--bg-panel);
    border: 1px solid var(--border-soft);
    border-radius: var(--radius-lg);
    transition: border-color 0.15s ease;
  }

  .card:hover {
    border-color: var(--border);
  }

  .card-head {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    margin-bottom: 16px;
  }

  .cicon {
    width: 34px;
    height: 34px;
    display: grid;
    place-items: center;
    flex-shrink: 0;
    border-radius: 8px;
    border: 1px solid var(--border-soft);
  }

  .cicon.gta {
    background: rgba(255, 122, 47, 0.1);
    color: var(--accent);
  }

  .cicon.wires {
    background: rgba(68, 168, 232, 0.1);
    color: #44a8e8;
  }

  .card-head h3 {
    font-size: 13.5px;
    font-weight: 600;
  }

  .card-head p {
    font-size: 12px;
    color: var(--text-muted);
    margin-top: 3px;
    line-height: 1.5;
  }

  .row {
    display: flex;
    gap: 8px;
  }

  .row input {
    flex: 1;
    min-width: 0;
    padding: 9px 12px;
    font-size: 12.5px;
  }

  .btn {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 9px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--text);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    white-space: nowrap;
  }

  .btn:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .path-ok {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 10px;
    font-size: 11.5px;
    color: #8dffb0;
  }

  .path-ok .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--success);
  }

  /* ========================================================================
     BLUEPRINT WIRE CONTROLS
     ======================================================================== */

  .wire-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 18px 22px;
  }

  .wire-field {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    font-size: 11px;
    color: var(--text-dim);
  }

  .wire-field > span:first-child {
    font-size: 11px;
    font-weight: 600;
    color: var(--text);
  }

  .wire-field select {
    width: 100%;
    padding: 9px 11px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text);
    font-size: 12px;
  }

  .range-heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .range-heading strong {
    color: var(--accent);
    font-size: 11px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
  }

  .wire-field .range {
    width: 100%;
    padding: 0;
    accent-color: var(--accent);
    cursor: pointer;
  }

  .wire-field small {
    color: var(--text-muted);
    font-size: 10.5px;
  }

  .wire-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-top: 20px;
    padding-top: 14px;
    border-top: 1px solid var(--border-soft);
  }

  .wire-status {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-muted);
    font-size: 11px;
  }

  .wire-status-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--success);
  }

  .btn.reset {
    padding: 7px 11px;
  }

  /* ========================================================================
     BLUEPRINT NODE CONTROLS
     ======================================================================== */

  .cicon.nodes {
    background: rgba(153, 113, 220, 0.12);
    color: #b28ce8;
  }

  .node-grid {
    display: grid;

    grid-template-columns:
      repeat(2, minmax(0, 1fr));

    gap: 18px 22px;
  }

  .node-field {
    display: flex;
    flex-direction: column;

    gap: 8px;

    min-width: 0;

    color: var(--text-dim);
    font-size: 11px;
  }

  .node-field > span:first-child {
    color: var(--text);
    font-size: 11px;
    font-weight: 600;
  }

  .node-field select {
    width: 100%;

    padding: 9px 11px;

    border: 1px solid var(--border);
    border-radius: var(--radius);

    background: var(--bg-elevated);
    color: var(--text);

    font-size: 12px;
  }

  .node-field small {
    color: var(--text-muted);
    font-size: 10.5px;
  }

  .node-field .range {
    width: 100%;

    padding: 0;

    accent-color: var(--accent);
    cursor: pointer;
  }

  .node-toggle-grid {
    display: grid;

    grid-template-columns:
      repeat(2, minmax(0, 1fr));

    gap: 10px;

    margin-top: 20px;
  }

  .node-toggle {
    display: flex;
    align-items: flex-start;

    gap: 9px;

    min-width: 0;

    padding: 10px 11px;

    border: 1px solid var(--border-soft);
    border-radius: var(--radius);

    background: var(--bg);

    cursor: pointer;
  }

  .node-toggle:hover {
    border-color: var(--border);
    background: var(--bg-elevated);
  }

  .node-toggle input {
    width: 14px;
    height: 14px;

    margin: 2px 0 0;

    flex-shrink: 0;

    accent-color: var(--accent);
    cursor: pointer;
  }

  .node-toggle > span {
    display: flex;
    flex-direction: column;

    gap: 4px;
    min-width: 0;
  }

  .node-toggle strong {
    color: var(--text);
    font-size: 11px;
    font-weight: 650;
  }

  .node-toggle small {
    color: var(--text-muted);
    font-size: 9.5px;
    line-height: 1.35;
  }

  .node-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;

    gap: 12px;

    margin-top: 20px;
    padding-top: 14px;

    border-top: 1px solid var(--border-soft);
  }

  .node-status {
    display: flex;
    align-items: center;

    gap: 8px;

    color: var(--text-muted);
    font-size: 11px;
  }

  .node-status-dot {
    width: 7px;
    height: 7px;

    border-radius: 50%;

    background: var(--success);
  }

  @media (max-width: 700px) {
    .node-grid,
    .node-toggle-grid {
      grid-template-columns: 1fr;
    }

    .node-footer {
      align-items: flex-start;
      flex-direction: column;
    }
  }

  @media (max-width: 700px) {
    .wire-grid {
      grid-template-columns: 1fr;
    }

    .wire-footer {
      align-items: flex-start;
      flex-direction: column;
    }
  }
</style>