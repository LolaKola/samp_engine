<script lang="ts">
  import {
    appSettings,
    DEFAULT_BLUEPRINT_WIRE_SETTINGS,
    type BlueprintWireSettings
  } from '$lib/stores/app';

  import { open } from '@tauri-apps/plugin-dialog';

  import FolderSearch from '@lucide/svelte/icons/folder-search';
  import Settings from '@lucide/svelte/icons/settings';
  import Gamepad2 from '@lucide/svelte/icons/gamepad-2';
  import GitBranch from '@lucide/svelte/icons/git-branch';

  import PanelShell from '$lib/components/PanelShell.svelte';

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
</script>

<PanelShell
  icon={Settings}
  title="Настройки"
  subtitle="Пути к игре и параметры приложения"
>
  <div class="cards">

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