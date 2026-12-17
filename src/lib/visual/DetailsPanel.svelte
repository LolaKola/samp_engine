<script lang="ts">
  import {
    project,
    selectedVarId,
    selectedFnId,
    selectedNodeIds,
    detailsFocus,
    updateVariable,
    updateFunctionMeta,
    currentView
  } from './store';
  import { PIN_LABELS, PIN_COLORS, type PinType, type Pin, makeDataPin } from './types';
  import {
    addBlueprintStruct,
    addBlueprintStructField,
    removeBlueprintStructField,
    updateBlueprintStruct,
    updateBlueprintStructField,
    createBlueprintStructGetNode,
    createBlueprintStructSetNode,
    createBlueprintStructMakeNode,
    createBlueprintStructBreakNode
  } from '$lib/features/visual/commands/structures';
  import Plus from '@lucide/svelte/icons/plus';
  import Trash2 from '@lucide/svelte/icons/trash-2';

  const DATA_TYPES: PinType[] = ['boolean', 'integer', 'float', 'string', 'vector', 'vector2d', 'rotator', 'transform'];

  type CompositeDefaultGroup = {
    title: string;
    start: number;
    axes: string[];
  };

  function compositeDefaultValues(type: PinType): string[] {
    if (type === 'vector') return ['0.0', '0.0', '0.0'];
    if (type === 'vector2d') return ['0.0', '0.0'];
    if (type === 'rotator') return ['0.0', '0.0', '0.0'];
    if (type === 'transform') {
      return ['0.0', '0.0', '0.0', '0.0', '0.0', '0.0', '1.0', '1.0', '1.0'];
    }
    return [];
  }

  function compositeDefaultGroups(type: PinType): CompositeDefaultGroup[] {
    if (type === 'vector') return [{ title: '', start: 0, axes: ['X', 'Y', 'Z'] }];
    if (type === 'vector2d') return [{ title: '', start: 0, axes: ['X', 'Y'] }];
    if (type === 'rotator') return [{ title: '', start: 0, axes: ['Xr', 'Yr', 'Zr'] }];
    if (type === 'transform') {
      return [
        { title: 'Location', start: 0, axes: ['X', 'Y', 'Z'] },
        { title: 'Rotation', start: 3, axes: ['Xr', 'Yr', 'Zr'] },
        { title: 'Scale', start: 6, axes: ['X', 'Y', 'Z'] }
      ];
    }
    return [];
  }

  function compositeComponentValue(type: PinType, serialized: string | undefined, index: number): string {
    const defaults = compositeDefaultValues(type);
    const parsed = (serialized ?? '').split(',').map((part) => part.trim());
    const value = parsed[index];
    return value !== undefined && value.length > 0 ? value : (defaults[index] ?? '0.0');
  }

  function updateCompositeComponent(index: number, rawValue: string): void {
    if (!selectedVar) return;
    const defaults = compositeDefaultValues(selectedVar.type);
    if (index < 0 || index >= defaults.length) return;
    const values = defaults.map((_, componentIndex) =>
      compositeComponentValue(selectedVar.type, selectedVar.defaultValue, componentIndex)
    );
    // Пустой промежуточный ввод сохраняется как 0, чтобы Pawn literal не становился неполным.
    values[index] = rawValue.trim().length > 0 ? rawValue : (defaults[index] ?? '0.0');
    updateVariable(selectedVar.id, { defaultValue: values.join(', ') });
  }

  function setVariableContainerKind(kind: 'single' | 'array' | 'map' | 'structure'): void {
    if (!selectedVar) return;

    // При переключении контейнера удаляем несовместимую metadata,
    // чтобы JSON не содержал одновременно Scalar и Array ABI.
    if (kind === 'array') {
      updateVariable(selectedVar.id, {
        containerKind: 'array',
        structureId: undefined,
        mapKeyType: undefined,
        mapCapacity: undefined,
        arrayCapacity: Number.isInteger(selectedVar.arrayCapacity) && (selectedVar.arrayCapacity ?? 0) > 0
          ? selectedVar.arrayCapacity
          : 16,
        defaultValue: undefined
      });
      return;
    }

    // Map пока хранится только как конфигурация проекта: codegen остаётся закрытым,
    // пока не будет добавлен полный статический Key/Value ABI и набор операций.
    if (kind === 'map') {
      const scalarTypes: PinType[] = ['boolean', 'integer', 'float', 'string'];
      updateVariable(selectedVar.id, {
        containerKind: 'map',
        type: scalarTypes.includes(selectedVar.type) ? selectedVar.type : 'integer',
        structureId: undefined,
        arrayCapacity: undefined,
        arrayDefaultValues: undefined,
        defaultValue: undefined,
        mapKeyType: selectedVar.mapKeyType ?? 'integer',
        mapCapacity: Number.isInteger(selectedVar.mapCapacity) && (selectedVar.mapCapacity ?? 0) >= 1 && (selectedVar.mapCapacity ?? 0) <= 4096
          ? selectedVar.mapCapacity
          : 64
      });
      return;
    }

    if (kind === 'structure') {
      const existing = $project.structs?.find((structure) => structure.id === selectedVar.structureId) ?? $project.structs?.[0];
      const structureId = existing?.id ?? addBlueprintStruct(`${selectedVar.name}Data`);
      updateVariable(selectedVar.id, {
        containerKind: 'structure',
        structureId,
        arrayCapacity: undefined,
        arrayDefaultValues: undefined,
        mapKeyType: undefined,
        mapCapacity: undefined,
        defaultValue: undefined
      });
      return;
    }

    updateVariable(selectedVar.id, {
      containerKind: kind,
      structureId: undefined,
      mapKeyType: undefined,
      mapCapacity: undefined,
      arrayCapacity: undefined,
      arrayDefaultValues: undefined
    });
  }

  function setArrayDefaultValue(index: number, value: string): void {
    if (!selectedVar) return;
    const values = [...(selectedVar.arrayDefaultValues ?? [])];
    if (index < 0 || index >= values.length) return;
    values[index] = value;
    updateVariable(selectedVar.id, { arrayDefaultValues: values });
  }

  function addArrayDefaultValue(): void {
    if (!selectedVar) return;
    const values = [...(selectedVar.arrayDefaultValues ?? [])];
    const capacity = selectedVar.arrayCapacity ?? 0;
    if (values.length >= capacity || values.length >= 4096) return;
    values.push('');
    updateVariable(selectedVar.id, { arrayDefaultValues: values });
  }

  function removeArrayDefaultValue(index: number): void {
    if (!selectedVar) return;
    const values = [...(selectedVar.arrayDefaultValues ?? [])];
    if (index < 0 || index >= values.length) return;
    values.splice(index, 1);
    updateVariable(selectedVar.id, { arrayDefaultValues: values });
  }

  const selectedVar = $derived(
    (() => {
      const id = $selectedVarId;
      if (!id) return null;
      const g = $project.globals.find((v) => v.id === id);
      if (g) return g;
      for (const f of $project.functions) {
        const l = f.localVariables.find((v) => v.id === id);
        if (l) return l;
      }
      return null;
    })()
  );

  const selectedStruct = $derived(
    selectedVar?.structureId
      ? ($project.structs ?? []).find((structure) => structure.id === selectedVar.structureId) ?? null
      : null
  );

  // Legacy-проекты определяют контейнер по arrayCapacity до явной миграции.
  // Объявляем derived после selectedVar, чтобы TypeScript видел корректный порядок.
  const selectedContainerKind = $derived(
    selectedVar?.containerKind ?? (selectedVar?.arrayCapacity ? 'array' : 'single')
  );

  // Prefer explicit selectedFnId; also when viewing a function graph
  const selectedFn = $derived(
    (() => {
      if ($selectedFnId) {
        return $project.functions.find((f) => f.id === $selectedFnId) ?? null;
      }
      if ($detailsFocus === 'fn' && $currentView !== 'event') {
        return $project.functions.find((f) => f.id === $currentView) ?? null;
      }
      return null;
    })()
  );

  // Priority: detailsFocus drives what we show
  const mode = $derived(
    (() => {
      if ($detailsFocus === 'var' && selectedVar) return 'var' as const;
      if ($detailsFocus === 'fn' && selectedFn) return 'fn' as const;
      if ($detailsFocus === 'node' && $selectedNodeIds.size > 0) return 'node' as const;
      // fallbacks
      if (selectedVar && $selectedVarId) return 'var' as const;
      if (selectedFn) return 'fn' as const;
      if ($selectedNodeIds.size > 0) return 'node' as const;
      return null;
    })()
  );

  function addInput() {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      inputs: [
        ...selectedFn.inputs,
        makeDataPin('input', 'integer', `Arg${selectedFn.inputs.length}`)
      ]
    });
  }
  function addOutput() {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      outputs: [
        ...selectedFn.outputs,
        makeDataPin('output', 'integer', `Ret${selectedFn.outputs.length}`)
      ]
    });
  }

  function removePin(
    dir: 'inputs' | 'outputs',
    pinId: string
  ): void {
    if (!selectedFn) {
      return;
    }

    // Pure Function должна иметь хотя бы один Return Value.
    if (
      dir === 'outputs' &&
      selectedFn.pure &&
      selectedFn.outputs.length <= 1
    ) {
      window.alert(
        'Pure Function должна иметь хотя бы один выходной параметр. ' +
        'Сначала отключи Pure или добавь другой выход.'
      );

      return;
    }

    updateFunctionMeta(selectedFn.id, {
      [dir]: selectedFn[dir].filter(
        (pin) => pin.id !== pinId
      )
    });
  }

  function patchPin(dir: 'inputs' | 'outputs', pinId: string, patch: Partial<Pin>) {
    if (!selectedFn) return;
    updateFunctionMeta(selectedFn.id, {
      [dir]: selectedFn[dir].map((p) => (p.id === pinId ? { ...p, ...patch } : p))
    });
  }

  /**
   * Переключает Pure / Impure у пользовательской функции.
   *
   * При переходе в Pure:
   * - проверяем наличие Return Value;
   * - предупреждаем об удалении существующих Exec-соединений;
   * - обновляем все Function Call Nodes через Store.
   */
  function setFunctionPure(event: Event): void {
    if (!selectedFn) {
      return;
    }

    const control = event.currentTarget as HTMLInputElement;
    const nextPure = control.checked;

    if (
      nextPure &&
      selectedFn.outputs.length === 0
    ) {
      control.checked = false;

      window.alert(
        'Для Pure Function сначала добавь хотя бы один Output.'
      );

      return;
    }

    if (nextPure) {
      const graphs = [
        $project.eventGraph,
        ...$project.functions
      ];

      const hasConnectedExecutionPins = graphs.some((graph) =>
        graph.nodes.some((node) => {
          if (
            node.kind !== 'call' ||
            node.functionId !== selectedFn.id
          ) {
            return false;
          }

          return node.pins.some((pin) => {
            if (pin.type !== 'exec') {
              return false;
            }

            return graph.connections.some(
              (connection) =>
                (
                  connection.fromNode === node.id &&
                  connection.fromPin === pin.id
                ) ||
                (
                  connection.toNode === node.id &&
                  connection.toPin === pin.id
                )
            );
          });
        })
      );

      if (
        hasConnectedExecutionPins &&
        !window.confirm(
          'Переключение в Pure удалит Exec In / Then у всех вызовов этой функции. ' +
          'Соединения исполнительного потока, использующие эти пины, будут удалены. ' +
          'Продолжить?'
        )
      ) {
        control.checked = false;
        return;
      }
    }

    updateFunctionMeta(selectedFn.id, {
      pure: nextPure
    });
  }

</script>

<div class="details">
  {#if mode === 'var' && selectedVar}
    <div class="block">
      <div class="label">
        <span class="swatch" style="background: {PIN_COLORS[selectedVar.type]}"></span>
        Переменная
      </div>
      <label class="field">
        <span>Имя</span>
        <input
          value={selectedVar.name}
          oninput={(e) =>
            updateVariable(selectedVar.id, { name: (e.target as HTMLInputElement).value })}
        />
      </label>
      {#if selectedContainerKind !== 'structure'}
        <label class="field">
          <span>Тип</span>
          <select
            value={selectedVar.type}
            onchange={(e) =>
              updateVariable(selectedVar.id, {
                type: (e.target as HTMLSelectElement).value as PinType
              })}
          >
            {#each (selectedContainerKind === 'map' ? (['boolean', 'integer', 'float', 'string'] as PinType[]) : DATA_TYPES) as t}
              <option value={t}>{PIN_LABELS[t]}</option>
            {/each}
          </select>
        </label>
      {/if}
      <label class="field">
        <span>Container Type</span>
        <select
          value={selectedContainerKind}
          onchange={(event) => setVariableContainerKind((event.currentTarget as HTMLSelectElement).value as 'single' | 'array' | 'map' | 'structure')}
        >
          <option value="single">Single</option>
          <option value="array">Array</option>
          <option value="map">Map</option>
          <option value="structure">Structure</option>
        </select>
      </label>
      {#if selectedContainerKind === 'single'}
        {#if ['vector', 'vector2d', 'rotator', 'transform'].includes(selectedVar.type)}
          <div class="composite-defaults">
            <div class="composite-defaults-title">По умолчанию</div>
            {#each compositeDefaultGroups(selectedVar.type) as group}
              <div class="composite-default-group">
                {#if group.title}
                  <div class="composite-group-title">{group.title}</div>
                {/if}
                <div class="composite-component-grid" style={`--component-count: ${group.axes.length}`}>
                  {#each group.axes as axis, axisIndex}
                    {@const componentIndex = group.start + axisIndex}
                    <label class="composite-component">
                      <span>{axis}</span>
                      <input
                        type="number"
                        step="any"
                        value={compositeComponentValue(selectedVar.type, selectedVar.defaultValue, componentIndex)}
                        aria-label={`${group.title ? group.title + ' ' : ''}${axis} по умолчанию`}
                        oninput={(event) => updateCompositeComponent(componentIndex, (event.currentTarget as HTMLInputElement).value)}
                      />
                    </label>
                  {/each}
                </div>
              </div>
            {/each}
            {#if selectedVar.type === 'rotator'}
              <div class="hint">Rotator хранит три угла в градусах.</div>
            {:else if selectedVar.type === 'transform'}
              <div class="hint">Transform: Location + Rotation + Scale. Начальный Scale равен 1 по каждой оси.</div>
            {/if}
          </div>
        {:else}
          <label class="field">
            <span>По умолчанию</span>
            <input
              value={selectedVar.defaultValue ?? ''}
              oninput={(e) =>
                updateVariable(selectedVar.id, {
                  defaultValue: (e.target as HTMLInputElement).value
                })}
            />
          </label>
        {/if}
      {/if}
      {#if selectedContainerKind === 'map'}
        <label class="field">
          <span>Тип ключа Map</span>
          <select
            value={selectedVar.mapKeyType ?? 'integer'}
            onchange={(event) => updateVariable(selectedVar.id, { mapKeyType: (event.currentTarget as HTMLSelectElement).value as 'boolean' | 'integer' | 'float' | 'string' })}
          >
            <option value="boolean">Boolean</option>
            <option value="integer">Integer</option>
            <option value="float">Float</option>
            <option value="string">String</option>
          </select>
        </label>
        <label class="field">
          <span>Capacity (1–4096, ограниченное число пар)</span>
          <input
            type="number"
            min="1"
            max="4096"
            step="1"
            value={selectedVar.mapCapacity ?? 64}
            oninput={(event) => {
              const capacity = Number((event.currentTarget as HTMLInputElement).value);
              if (Number.isInteger(capacity) && capacity >= 1 && capacity <= 4096) {
                updateVariable(selectedVar.id, { mapCapacity: capacity });
              }
            }}
          />
        </label>
        <div class="hint">Map Value Type: {PIN_LABELS[selectedVar.type]}. Сейчас доступны Boolean, Integer, Float и String. Настройки сохраняются в проекте; Pawn Codegen остаётся заблокированным до реализации полного Map ABI.</div>
      {:else if selectedContainerKind === 'structure'}
        {#if selectedStruct}
          <label class="field">
            <span>Blueprint Struct</span>
            <select value={selectedStruct.id} onchange={(event) => updateVariable(selectedVar.id, { structureId: (event.currentTarget as HTMLSelectElement).value })}>
              {#each $project.structs ?? [] as structure (structure.id)}
                <option value={structure.id}>{structure.name}</option>
              {/each}
            </select>
          </label>
          <label class="field">
            <span>Имя структуры</span>
            <input value={selectedStruct.name} oninput={(event) => updateBlueprintStruct(selectedStruct.id, { name: (event.currentTarget as HTMLInputElement).value })} />
          </label>
          <label class="field">
            <span>Хранение</span>
            <select value={selectedVar.arrayCapacity ? 'array' : 'single'} onchange={(event) => updateVariable(selectedVar.id, { arrayCapacity: (event.currentTarget as HTMLSelectElement).value === 'array' ? (selectedVar.arrayCapacity ?? 16) : undefined, arrayDefaultValues: undefined })}>
              <option value="single">Один экземпляр</option>
              <option value="array">Массив структур</option>
            </select>
          </label>
          {#if selectedVar.arrayCapacity}
            <label class="field">
              <span>Capacity массива структур (1–4096)</span>
              <input type="number" min="1" max="4096" step="1" value={selectedVar.arrayCapacity} oninput={(event) => { const capacity = Number((event.currentTarget as HTMLInputElement).value); if (Number.isInteger(capacity) && capacity >= 1 && capacity <= 4096) updateVariable(selectedVar.id, { arrayCapacity: capacity }); }} />
            </label>
          {/if}
          <div class="struct-fields">
            <div class="array-defaults-heading"><span>Поля структуры</span><span>{selectedStruct.fields.length}</span></div>
            {#each selectedStruct.fields as field (field.id)}
              <div class="struct-field-row">
                <input class="sm" value={field.name} aria-label={`Имя поля ${field.name}`} oninput={(event) => updateBlueprintStructField(selectedStruct.id, field.id, { name: (event.currentTarget as HTMLInputElement).value })} />
                <select value={field.type} aria-label={`Тип поля ${field.name}`} onchange={(event) => updateBlueprintStructField(selectedStruct.id, field.id, { type: (event.currentTarget as HTMLSelectElement).value as Exclude<PinType, 'exec' | 'wildcard'> })}>
                  {#each DATA_TYPES as type}<option value={type}>{PIN_LABELS[type]}</option>{/each}
                </select>
                <input class="sm struct-default" value={field.defaultValue ?? ''} aria-label={`Значение по умолчанию ${field.name}`} placeholder={field.type === 'string' ? 'Пустая строка' : field.type === 'boolean' ? 'false' : field.type === 'vector' || field.type === 'rotator' ? '0, 0, 0' : field.type === 'vector2d' ? '0, 0' : field.type === 'transform' ? '9 компонентов' : '0'} oninput={(event) => updateBlueprintStructField(selectedStruct.id, field.id, { defaultValue: (event.currentTarget as HTMLInputElement).value })} />
                <button class="array-remove" type="button" disabled={selectedStruct.fields.length <= 1} aria-label={`Удалить поле ${field.name}`} onclick={() => removeBlueprintStructField(selectedStruct.id, field.id)}><Trash2 size={12} /></button>
              </div>
            {/each}
            <button class="array-add" type="button" onclick={() => addBlueprintStructField(selectedStruct.id)}><Plus size={12} /> Добавить поле</button>
          </div>
          <div class="struct-operations">
            <div class="array-defaults-heading"><span>Операции Blueprint</span><span>Pawn ABI</span></div>
            {#each selectedStruct.fields as field (field.id)}
              <div class="struct-operation-row">
                <span>{field.name}</span>
                <button type="button" class="array-add" onclick={() => createBlueprintStructGetNode(selectedVar.id, selectedStruct.id, field.id)}>Get</button>
                <button type="button" class="array-add" onclick={() => createBlueprintStructSetNode(selectedVar.id, selectedStruct.id, field.id)}>Set</button>
              </div>
            {/each}
            <div class="struct-operation-row">
              <button type="button" class="array-add" onclick={() => createBlueprintStructMakeNode(selectedVar.id, selectedStruct.id)}><Plus size={12} /> Make Struct</button>
              <button type="button" class="array-add" onclick={() => createBlueprintStructBreakNode(selectedVar.id, selectedStruct.id)}><Plus size={12} /> Break Struct</button>
            </div>
          </div>
          <div class="hint">Make Struct сохраняет ручные значения и обновляет только автозаполненные поля. Для массива структур Get/Set/Make/Break используют Integer Index; backend проверяет индекс по Capacity перед обращением к памяти.</div>
        {:else}
          <div class="hint">Для Structure Variable не выбрана структура.</div>
          <button class="array-add" type="button" onclick={() => updateVariable(selectedVar.id, { structureId: addBlueprintStruct(`${selectedVar.name}Data`) })}><Plus size={12} /> Создать структуру</button>
        {/if}
      {/if}
      {#if selectedContainerKind === 'array'}
        <label class="field">
          <span>Capacity (1–4096, статический Pawn ABI)</span>
          <input
            type="number"
            min="1"
            max="4096"
            step="1"
            value={selectedVar.arrayCapacity}
            oninput={(event) => {
              const raw = (event.currentTarget as HTMLInputElement).value;
              const capacity = Number(raw);
              if (Number.isInteger(capacity) && capacity >= 1 && capacity <= 4096) {
                updateVariable(selectedVar.id, { arrayCapacity: capacity });
              }
            }}
          />
        </label>
        <div class="array-defaults">
          <div class="array-defaults-heading">
            <span>Начальные элементы</span>
            <span>{selectedVar.arrayDefaultValues?.length ?? 0} / {selectedVar.arrayCapacity ?? 0}</span>
          </div>
          {#each selectedVar.arrayDefaultValues ?? [] as value, index (`${selectedVar.id}:${index}`)}
            <div class="array-default-row">
              <span class="array-index">[{index}]</span>
              <input
                value={value}
                aria-label={`Array default element ${index}`}
                placeholder={selectedVar.type === 'string' ? 'Текст' : selectedVar.type === 'boolean' ? 'true / false' : selectedVar.type === 'vector' ? 'X, Y, Z' : selectedVar.type === 'vector2d' ? 'X, Y' : selectedVar.type === 'rotator' ? 'Pitch, Yaw, Roll' : selectedVar.type === 'transform' ? '9 компонентов' : 'Значение'}
                oninput={(event) => setArrayDefaultValue(index, (event.currentTarget as HTMLInputElement).value)}
              />
              <button class="array-remove" type="button" aria-label={`Удалить элемент ${index}`} onclick={() => removeArrayDefaultValue(index)}><Trash2 size={12} /></button>
            </div>
          {/each}
          <button class="array-add" type="button" disabled={(selectedVar.arrayDefaultValues?.length ?? 0) >= (selectedVar.arrayCapacity ?? 0)} onclick={addArrayDefaultValue}>
            <Plus size={12} /> Добавить элемент
          </button>
          <div class="hint">Массив размещается в статическом Pawn-хранилище фиксированного размера. 4096 — защитный предел текущего ABI; для большего размера потребуется отдельная стратегия динамического хранения.</div>
        </div>
        <div class="hint">
          Подключай массив к функциональным Array Operations через Data Pin Array;
          сами операции находятся в категории Samp Engine → Array.
        </div>
      {/if}
      <div class="meta">Scope: {selectedVar.scope}</div>
    </div>
  {:else if mode === 'fn' && selectedFn}
    <div class="block">
      <div class="label">Функция</div>
      <label class="field">
        <span>Имя</span>
        <input
          value={selectedFn.name}
          oninput={(e) =>
            updateFunctionMeta(selectedFn.id, {
              name: (e.target as HTMLInputElement).value
            })}
        />
      </label>

      <!-- PURE FUNCTION -->
      <label class="pure-setting">
        <input
          type="checkbox"
          checked={selectedFn.pure}
          onchange={setFunctionPure}
        />

        <span class="pure-setting-content">
          <strong>
            Pure Function
          </strong>

          <small>
            Функция без Exec-пинов. Вычисляется через Data Pins,
            когда другой узел использует её результат.
          </small>
        </span>

        <span
          class="pure-state"
          class:enabled={selectedFn.pure}
        >
          {selectedFn.pure ? 'PURE' : 'IMPURE'}
        </span>
      </label>

      {#if !selectedFn.pure && selectedFn.outputs.length === 0}
        <div class="pure-warning">
          <div>
            <strong>Нужен выходной параметр</strong>
            <span>
              Pure Function должна возвращать значение. Добавь Output,
              чтобы включить режим Pure.
            </span>
          </div>
          <button
            type="button"
            class="pure-add-output"
            onclick={addOutput}
          >
            <Plus size={12} />
            Добавить Output
          </button>
        </div>
      {/if}

      <div class="subhead">
        <span>Входы</span>
        <button class="mini" onclick={addInput}><Plus size={12} /> Add</button>
      </div>
      {#each selectedFn.inputs as pin (pin.id)}
        <div class="pin-row">
          <span class="swatch" style="background: {PIN_COLORS[pin.type]}"></span>
          <input
            class="sm"
            value={pin.name}
            oninput={(e) =>
              patchPin('inputs', pin.id, { name: (e.target as HTMLInputElement).value })}
          />
          <select
            value={pin.type}
            onchange={(e) =>
              patchPin('inputs', pin.id, {
                type: (e.target as HTMLSelectElement).value as PinType
              })}
          >
            {#each DATA_TYPES as t}
              <option value={t}>{t}</option>
            {/each}
          </select>
          <button class="icon" onclick={() => removePin('inputs', pin.id)}>
            <Trash2 size={12} />
          </button>
        </div>
      {/each}

      <div class="subhead">
        <span>Выходы</span>
        <button class="mini" onclick={addOutput}><Plus size={12} /> Add</button>
      </div>
      {#each selectedFn.outputs as pin (pin.id)}
        <div class="pin-row">
          <span class="swatch" style="background: {PIN_COLORS[pin.type]}"></span>
          <input
            class="sm"
            value={pin.name}
            oninput={(e) =>
              patchPin('outputs', pin.id, { name: (e.target as HTMLInputElement).value })}
          />
          <select
            value={pin.type}
            onchange={(e) =>
              patchPin('outputs', pin.id, {
                type: (e.target as HTMLSelectElement).value as PinType
              })}
          >
            {#each DATA_TYPES as t}
              <option value={t}>{t}</option>
            {/each}
          </select>
          <button class="icon" onclick={() => removePin('outputs', pin.id)}>
            <Trash2 size={12} />
          </button>
        </div>
      {/each}
    </div>
  {:else if mode === 'node'}
    <div class="block">
      <div class="label">Узлы</div>
      <div class="meta">Выбрано: {$selectedNodeIds.size}</div>
      <div class="meta">Shift+клик — добавить к выбору</div>
      <div class="meta">Delete — удалить · Alt+пин — отсоединить</div>
    </div>
  {:else}
    <div class="empty">Выбери переменную, функцию или узел</div>
  {/if}
</div>

<style>
  .details {
      display: flex;
      flex-direction: column;

      flex: 1 1 auto;

      width: 100%;
      min-width: 0;
      min-height: 0;
      height: 100%;

      background: var(--bg-panel);

      overflow: auto;

      padding: 12px 12px 16px;
  }
  .label {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    margin-bottom: 10px;
    color: var(--text);
  }
  .swatch {
    width: 8px;
    height: 8px;
    border-radius: 2px;
    flex-shrink: 0;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 8px;
    font-size: 11.5px;
    color: var(--text-dim);
  }
  .field input,
  .field select { padding: 6px 8px; width: 100%; }
  .subhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 12px 0 6px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-dim);
  }

  /* ========================================================================
     PURE FUNCTION SETTING
     ======================================================================== */

  .pure-setting {
    display: flex;
    align-items: center;

    gap: 10px;

    padding: 10px;

    margin: 10px 0 12px;

    background: var(--bg-secondary);

    border: 1px solid var(--border-soft);
    border-radius: 8px;

    cursor: pointer;
  }

  .pure-setting:hover {
    border-color: var(--accent);
  }

  .pure-setting > input {
    width: 15px;
    height: 15px;

    flex-shrink: 0;

    accent-color: var(--accent);
  }

  .pure-setting-content {
    display: flex;
    flex-direction: column;

    min-width: 0;

    gap: 4px;
  }

  .pure-setting-content strong {
    color: var(--text-primary);

    font-size: 11px;
    font-weight: 700;
  }

  .pure-setting-content small {
    color: var(--text-muted);

    font-size: 9px;
    line-height: 1.45;
  }

  .pure-state {
    flex-shrink: 0;

    margin-left: auto;
    padding: 3px 6px;

    color: var(--text-muted);

    background: var(--bg-elevated);

    border: 1px solid var(--border-soft);
    border-radius: 5px;

    font-size: 8px;
    font-weight: 800;
    letter-spacing: 0.45px;
  }

  .pure-state.enabled {
    color: #8eddb7;

    background: rgba(57, 178, 121, 0.1);

    border-color: rgba(57, 178, 121, 0.25);
  }

  .pure-warning {
    display: flex;
    flex-direction: column;
    gap: 9px;
    padding: 10px;
    margin-bottom: 10px;
    color: var(--warning);
    background: var(--warning-soft);
    border: 1px solid rgba(232, 173, 80, 0.24);
    border-radius: 8px;
    font-size: 10px;
    line-height: 1.45;
  }

  .pure-warning > div {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .pure-warning strong {
    color: var(--text-primary);
    font-size: 10px;
    font-weight: 750;
  }

  .pure-warning span {
    color: var(--text-muted);
  }

  .pure-add-output {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    align-self: flex-start;
    min-height: 27px;
    padding: 0 9px;
    color: var(--text-primary);
    background: var(--bg-elevated);
    border: 1px solid var(--border-soft);
    border-radius: 6px;
    font-size: 10px;
    font-weight: 700;
    cursor: pointer;
  }

  .pure-add-output:hover {
    border-color: var(--accent);
  }

  .mini {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 8px;
    border-radius: 5px;
    font-size: 11px;
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    color: var(--text-dim);
  }
  .mini:hover { color: var(--text); }
  .pin-row {
    display: flex;
    gap: 5px;
    margin-bottom: 5px;
    align-items: center;
  }
  .pin-row input.sm { flex: 1; min-width: 0; padding: 5px 6px; font-size: 12px; }
  .pin-row select { width: 88px; padding: 5px; font-size: 11px; }
  .icon {
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    color: var(--text-muted);
    border-radius: 4px;
    flex-shrink: 0;
  }
  .icon:hover { color: var(--danger); background: var(--bg-hover); }
  .struct-fields { display: flex; flex-direction: column; gap: 7px; padding: 8px; margin: 7px 0 10px; border: 1px solid var(--border-soft); border-radius: 7px; background: var(--bg-secondary); }
  .struct-operations { display: flex; flex-direction: column; gap: 6px; padding: 8px; margin: 7px 0 10px; border: 1px solid var(--border-soft); border-radius: 7px; background: var(--bg-secondary); }
  .struct-operation-row { display: flex; align-items: center; gap: 6px; justify-content: space-between; }
  .struct-operation-row > span { flex: 1; min-width: 0; color: var(--text-dim); font-size: 10px; overflow: hidden; text-overflow: ellipsis; }
  .struct-field-row { display: flex; align-items: center; gap: 5px; }
  .struct-field-row input { flex: 1; min-width: 0; padding: 5px 6px; font-size: 11px; }
  .struct-field-row select { width: 112px; min-width: 0; padding: 5px; font-size: 10px; }
  .struct-field-row button:disabled { opacity: 0.4; cursor: not-allowed; }
  .array-defaults {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px;
    margin: 7px 0 10px;
    border: 1px solid var(--border-soft);
    border-radius: 7px;
    background: var(--bg-secondary);
  }
  .array-defaults-heading, .array-default-row { display: flex; align-items: center; gap: 6px; }
  .array-defaults-heading { justify-content: space-between; color: var(--text-dim); font-size: 10px; font-weight: 700; }
  .array-defaults-heading span:last-child { color: var(--text-muted); font-variant-numeric: tabular-nums; }
  .array-index { width: 25px; flex-shrink: 0; color: var(--text-muted); font-size: 10px; font-family: monospace; }
  .array-default-row input { min-width: 0; flex: 1; padding: 5px 7px; font-size: 11px; }
  .array-remove, .array-add { display: inline-flex; align-items: center; justify-content: center; gap: 5px; border: 1px solid var(--border-soft); border-radius: 5px; background: var(--bg-elevated); color: var(--text-dim); cursor: pointer; }
  .array-remove { width: 25px; height: 25px; flex-shrink: 0; }
  .array-remove:hover { color: var(--danger); }
  .array-add { align-self: flex-start; min-height: 26px; padding: 0 8px; font-size: 10px; }
  .array-add:disabled { opacity: 0.45; cursor: not-allowed; }
  .composite-defaults {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 9px;
    margin: 7px 0 10px;
    border: 1px solid var(--border-soft);
    border-radius: 7px;
    background: var(--bg-secondary);
  }
  .composite-defaults-title {
    color: var(--text-dim);
    font-size: 10px;
    font-weight: 750;
  }
  .composite-default-group {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .composite-group-title {
    color: var(--accent);
    font-size: 10px;
    font-weight: 750;
    letter-spacing: 0.2px;
  }
  .composite-component-grid {
    display: grid;
    grid-template-columns: repeat(var(--component-count, 3), minmax(0, 1fr));
    gap: 6px;
  }
  .composite-component {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    padding: 4px 5px;
    border: 1px solid var(--border-soft);
    border-radius: 5px;
    background: var(--bg-elevated);
  }
  .composite-component > span {
    flex: 0 0 auto;
    color: var(--text-muted);
    font-size: 10px;
    font-weight: 750;
  }
  .composite-component input {
    width: 100%;
    min-width: 0;
    padding: 3px 2px;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text-primary);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .meta { font-size: 11.5px; color: var(--text-muted); margin-top: 4px; }
  .hint { font-size: 11px; color: var(--accent); margin-bottom: 6px; }
  .empty { font-size: 12px; color: var(--text-muted); padding: 8px 0; }
</style>
