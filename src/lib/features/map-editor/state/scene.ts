import { get, writable } from 'svelte/store';
import { rendererClient } from '$lib/features/vulkan';
import type { RendererSceneObjectSpec } from '$lib/features/vulkan';

export type Vec3 = [number, number, number];

export type SceneObject = {
  id: string;
  name: string;
  modelId: number;
  txdName: string | null;
  gtaRoot: string;
  position: Vec3;
  rotationDeg: Vec3;
  scale: number;
  parentId: string | null;
  visible: boolean;
  locked: boolean;
  worldGeometry?: boolean;
};

type NewSceneObject = Omit<SceneObject, 'id' | 'visible' | 'locked' | 'parentId'>;

/** Клонирует Vec3, сохраняя tuple-тип из трёх координат. */
function cloneVec3(value: Vec3): Vec3 {
  return [value[0], value[1], value[2]];
}


/** Строит affine TRS-матрицу в row-major виде; Inspector хранит world-space. */
function composeWorldMatrix(object: SceneObject): number[][] {
  const [x, y, z] = object.rotationDeg.map((value) => value * Math.PI / 180);
  const cx = Math.cos(x), sx = Math.sin(x);
  const cy = Math.cos(y), sy = Math.sin(y);
  const cz = Math.cos(z), sz = Math.sin(z);
  const scale = object.scale;

  return [
    [cz * cy * scale, (cz * sy * sx - sz * cx) * scale, (cz * sy * cx + sz * sx) * scale, object.position[0]],
    [sz * cy * scale, (sz * sy * sx + cz * cx) * scale, (sz * sy * cx - cz * sx) * scale, object.position[1]],
    [-sy * scale, cy * sx * scale, cy * cx * scale, object.position[2] + (object.worldGeometry ? 0 : 1)],
    [0, 0, 0, 1]
  ];
}

/** Умножает две 4x4 матрицы. */
function multiplyMatrix4(a: number[][], b: number[][]): number[][] {
  return Array.from({ length: 4 }, (_, row) =>
    Array.from({ length: 4 }, (_, column) =>
      a[row].reduce((sum, value, index) => sum + value * b[index][column], 0)
    )
  );
}

/** Обращает матрицу методом Гаусса с выбором ведущего элемента. */
function invertMatrix4(matrix: number[][]): number[][] {
  const rows = matrix.map((row, index) => [
    ...row,
    ...Array.from({ length: 4 }, (_, column) => Number(index === column))
  ]);

  for (let column = 0; column < 4; column++) {
    let pivot = column;
    for (let row = column + 1; row < 4; row++) {
      if (Math.abs(rows[row][column]) > Math.abs(rows[pivot][column])) pivot = row;
    }
    if (Math.abs(rows[pivot][column]) < 1e-10) {
      throw new Error('Нельзя назначить родителя: матрица родителя вырождена');
    }
    [rows[column], rows[pivot]] = [rows[pivot], rows[column]];

    const divisor = rows[column][column];
    rows[column] = rows[column].map((value) => value / divisor);
    for (let row = 0; row < 4; row++) {
      if (row === column) continue;
      const factor = rows[row][column];
      rows[row] = rows[row].map((value, index) => value - factor * rows[column][index]);
    }
  }

  return rows.map((row) => row.slice(4));
}

/** Разбирает uniform-scale TRS обратно в локальные координаты и Euler XYZ. */
function decomposeLocalMatrix(matrix: number[][], originOffset = 1): Pick<RendererSceneObjectSpec, 'position' | 'rotationDeg' | 'scale'> {
  const columns = [0, 1, 2].map((column) =>
    Math.hypot(matrix[0][column], matrix[1][column], matrix[2][column])
  );
  const scale = (columns[0] + columns[1] + columns[2]) / 3;
  if (!Number.isFinite(scale) || scale < 1e-8 ||
      columns.some((value) => Math.abs(value - scale) > Math.max(1e-4, scale * 1e-3))) {
    throw new Error('Иерархия требует uniform scale без shear');
  }

  const r00 = matrix[0][0] / scale;
  const r10 = matrix[1][0] / scale;
  const r20 = matrix[2][0] / scale;
  const r21 = matrix[2][1] / scale;
  const r22 = matrix[2][2] / scale;
  const r11 = matrix[1][1] / scale;
  const r12 = matrix[1][2] / scale;
  const r01 = matrix[0][1] / scale;

  const y = Math.asin(Math.max(-1, Math.min(1, -r20)));
  const cosineY = Math.cos(y);
  const x = Math.abs(cosineY) > 1e-6
    ? Math.atan2(r21, r22)
    : Math.atan2(-r12, r11);
  const z = Math.abs(cosineY) > 1e-6 ? Math.atan2(r10, r00) : Math.atan2(-r01, r11);

  return {
    position: [matrix[0][3], matrix[1][3], matrix[2][3] - originOffset],
    rotationDeg: [x, y, z].map((value) => value * 180 / Math.PI) as Vec3,
    scale
  };
}

/** Переводит world-space состояние редактора в local-space DTO для Renderer. */
export function createRendererSceneSpecs(objects: SceneObject[]): RendererSceneObjectSpec[] {
  const byId = new Map(objects.map((object) => [object.id, object]));

  return objects.map((object) => {
    let transform = {
      position: cloneVec3(object.position),
      rotationDeg: cloneVec3(object.rotationDeg),
      scale: object.scale
    };

    if (object.parentId) {
      const parent = byId.get(object.parentId);
      if (!parent) throw new Error(`Родитель объекта «${object.name}» отсутствует в сцене`);
      const localMatrix = multiplyMatrix4(
        invertMatrix4(composeWorldMatrix(parent)),
        composeWorldMatrix(object)
      );
      transform = decomposeLocalMatrix(localMatrix, object.worldGeometry ? 0 : 1);
    }

    return {
      id: object.id,
      gtaRoot: object.gtaRoot,
      // IDE label «model (ID)» — это отображаемое имя, DFF лежит под именем модели.
      model: object.name.replace(/\s*\(\d+\)\s*$/, '').trim(),
      txdName: object.txdName,
      position: transform.position,
      rotationDeg: transform.rotationDeg,
      scale: transform.scale,
      parentId: object.parentId,
      visible: object.visible,
      worldGeometry: object.worldGeometry ?? false
    };
  });
}

/** Временный transform snapshot из Vulkan во время перетаскивания Gizmo. */
export type SceneObjectTransformPreview = {
  objectId: string;
  position: Vec3;
  rotationDeg: Vec3;
  scale: number;
};

/** Не входит в историю и не запускает повторную синхронизацию сцены. */
export const gizmoPreview = writable<SceneObjectTransformPreview | null>(null);

const MAX_HISTORY = 100;

export const sceneObjects = writable<SceneObject[]>([]);
// Полное выделение принадлежит domain state, а active ID задаёт Inspector и pivot Gizmo.
export const selectedSceneObjectIds = writable<string[]>([]);
export const selectedSceneObjectId = writable<string | null>(null);

export const canUndoScene = writable(false);
export const canRedoScene = writable(false);
export const sceneSyncError = writable('');

let undoStack: SceneObject[][] = [];
let redoStack: SceneObject[][] = [];

let previousScene = get(sceneObjects);
let applyingHistory = false;
let nextObjectId = 0;

let rendererReady = false;
let suppressNextRendererSync = false;
let syncVersion = 0;
let syncQueue: Promise<void> = Promise.resolve();

function publishHistory() {
  canUndoScene.set(undoStack.length > 0);
  canRedoScene.set(redoStack.length > 0);
}

function pushHistory(stack: SceneObject[][], snapshot: SceneObject[]) {
  stack.push(snapshot);

  if (stack.length > MAX_HISTORY) {
    stack.shift();
  }
}

function scheduleSceneSync(snapshot: SceneObject[]) {
  const version = ++syncVersion;

  let objects: RendererSceneObjectSpec[];
  try {
    objects = createRendererSceneSpecs(snapshot);
  } catch (error) {
    sceneSyncError.set(String(error));
    return;
  }

  syncQueue = syncQueue
    .catch(() => undefined)
    .then(async () => {
      if (!rendererReady || version !== syncVersion) return;

      try {
        await rendererClient.replaceEditorScene(objects);

        if (version === syncVersion) {
          sceneSyncError.set('');
        }
      } catch (error) {
        if (version === syncVersion) {
          sceneSyncError.set(String(error));
        }
      }
    });
}

/** Проверяет только поля, которые влияют на GPU-сцену. */
function hasRendererChanges(previous: SceneObject[], next: SceneObject[]): boolean {
  if (previous.length !== next.length) return true;

  return next.some((object, index) => {
    const old = previous[index];

    return (
      old.id !== object.id ||
      old.gtaRoot !== object.gtaRoot ||
      old.name !== object.name ||
      // TXD определяет набор diffuse-материалов и требует пересоздания GPU SceneObject.
      old.txdName !== object.txdName ||
      old.parentId !== object.parentId ||
      old.position.some((value, axis) => value !== object.position[axis]) ||
      old.rotationDeg.some((value, axis) => value !== object.rotationDeg[axis]) ||
      old.scale !== object.scale ||
      old.visible !== object.visible ||
      (old.worldGeometry ?? false) !== (object.worldGeometry ?? false)
    );
  });
}

sceneObjects.subscribe((next) => {
  if (next === previousScene) return;

  const rendererChanged = hasRendererChanges(previousScene, next);

  if (!applyingHistory) {
    pushHistory(undoStack, previousScene);
    redoStack = [];
  }

  previousScene = next;

  publishHistory();

  // Массовая загрузка мира синхронизируется отдельными append-пакетами.
  // Не запускаем поверх неё полный ReplaceScene через обычный store subscriber.
  if (suppressNextRendererSync) {
    suppressNextRendererSync = false;
  } else if (rendererReady && rendererChanged) {
    scheduleSceneSync(next);
  }
});

/** Обновляет editor state без ReplaceScene; GPU получает данные отдельными append-пакетами. */
export function setSceneObjectsLocally(objects: SceneObject[]) {
  // Загрузка GTA World создаёт новую базовую сцену, а не пользовательскую операцию Undo.
  undoStack = [];
  redoStack = [];
  suppressNextRendererSync = true;
  applyingHistory = true;
  sceneObjects.set(objects);
  applyingHistory = false;
  publishHistory();
}

/** Ожидает отправки snapshot и пробрасывает ошибки IPC синхронизации сцены. */
export async function flushSceneSync(): Promise<void> {
  await syncQueue;

  // scheduleSceneSync сохраняет ошибку в store, поэтому проверяем её после завершения очереди.
  // Иначе загрузчик мира мог сообщить об успехе, хотя ReplaceScene не дошёл до Renderer.
  const syncError = get(sceneSyncError);
  if (syncError) {
    throw new Error(`Не удалось передать сцену в Vulkan Renderer: ${syncError}`);
  }
}

export function setSceneRendererReady(ready: boolean) {
  if (rendererReady === ready) return;

  rendererReady = ready;

  if (ready) {
    scheduleSceneSync(get(sceneObjects));
  } else {
    syncVersion++;
  }
}

export function addSceneObject(data: NewSceneObject): string {
  const id = `scene-${Date.now().toString(36)}-${(++nextObjectId).toString(36)}`;

  const object: SceneObject = {
    ...data,
    id,
    position: cloneVec3(data.position),
    rotationDeg: cloneVec3(data.rotationDeg),
    parentId: null,
    visible: true,
    locked: false
  };

  sceneObjects.update((objects) => [...objects, object]);
  setSceneObjectSelection([id], id);

  return id;
}


/** Назначает общего родителя выделенным объектам без изменения их World Transform. */
export function setSceneObjectsParent(childIds: string[], parentId: string | null): boolean {
  const current = get(sceneObjects);
  const parent = parentId ? current.find((object) => object.id === parentId) : null;
  if (parentId && (!parent || parent.locked)) return false;

  const byId = new Map(current.map((object) => [object.id, object]));
  // Заблокированные и уже отсутствующие элементы пропускаются, остальные меняются атомарно.
  const targets = new Set(childIds.filter((id) => {
    const child = byId.get(id);
    return id !== parentId && Boolean(child) && !child?.locked;
  }));
  if (targets.size === 0) return false;

  for (const childId of targets) {
    const child = byId.get(childId);
    if (!child) return false;

    // Родителем нельзя сделать самого себя или собственного потомка.
    let ancestor = parent;
    while (ancestor) {
      if (ancestor.id === childId) return false;
      ancestor = ancestor.parentId ? byId.get(ancestor.parentId) ?? null : null;
    }
  }

  let changed = false;
  sceneObjects.update((objects) => objects.map((object) => {
    if (!targets.has(object.id) || object.parentId === parentId) return object;
    changed = true;
    return { ...object, parentId };
  }));
  return changed;
}

/** Отсоединяет объект от родителя, сохраняя его мировую трансформацию. */
export function detachSceneObjects(ids: string[]): boolean {
  return setSceneObjectsParent(ids, null);
}

export function setSceneObjectSelection(ids: string[], activeId: string | null = ids[ids.length - 1] ?? null) {
  const existingIds = new Set(get(sceneObjects).map((object) => object.id));
  const uniqueIds = [...new Set(ids)].filter((id) => existingIds.has(id));
  const nextActiveId = activeId && uniqueIds.includes(activeId)
    ? activeId
    : uniqueIds[uniqueIds.length - 1] ?? null;

  selectedSceneObjectIds.set(uniqueIds);
  selectedSceneObjectId.set(nextActiveId);
}

/** Заменяет выделение одним объектом либо полностью очищает его. */
export function selectSceneObject(id: string | null) {
  setSceneObjectSelection(id ? [id] : [], id);
}

/** Переключает объект в множественном выделении; активным становится последний добавленный. */
export function toggleSceneObjectSelection(id: string) {
  const current = get(selectedSceneObjectIds);
  const next = current.includes(id)
    ? current.filter((selectedId) => selectedId !== id)
    : [...current, id];
  setSceneObjectSelection(next, next.includes(id) ? id : next[next.length - 1] ?? null);
}

export function updateSceneObject(
  id: string,
  patch: Partial<Pick<SceneObject, 'position' | 'rotationDeg' | 'scale'>>
) {
  sceneObjects.update((objects) =>
    objects.map((object) => {
      if (object.id !== id || object.locked) return object;

      return {
        ...object,
        ...patch,
        position: patch.position ? cloneVec3(patch.position) : object.position,
        rotationDeg: patch.rotationDeg ? cloneVec3(patch.rotationDeg) : object.rotationDeg
      };
    })
  );
}

/** Обновляет трансформацию группы одной записью истории, пропуская заблокированные объекты. */
export function updateSceneObjects(
  ids: string[],
  patch: Partial<Pick<SceneObject, 'position' | 'rotationDeg' | 'scale'>>
) {
  const targets = new Set(ids);
  if (targets.size === 0 || Object.keys(patch).length === 0) return;

  sceneObjects.update((objects) => {
    let changed = false;

    const nextObjects = objects.map((object) => {
      if (!targets.has(object.id) || object.locked) return object;

      const positionChanged = Boolean(
        patch.position?.some((value, axis) => value !== object.position[axis])
      );
      const rotationChanged = Boolean(
        patch.rotationDeg?.some((value, axis) => value !== object.rotationDeg[axis])
      );
      const scaleChanged = patch.scale !== undefined && patch.scale !== object.scale;

      if (!positionChanged && !rotationChanged && !scaleChanged) return object;

      changed = true;

      return {
        ...object,
        ...patch,
        position: patch.position ? cloneVec3(patch.position) : object.position,
        rotationDeg: patch.rotationDeg ? cloneVec3(patch.rotationDeg) : object.rotationDeg
      };
    });

    // Не создаём пустую запись Undo/Redo, если значения не изменились.
    return changed ? nextObjects : objects;
  });
}

/** Перемещает выделенную группу в World Space, сохраняя локальные смещения иерархии. */
export function translateSceneObjectsWorld(ids: string[], activeId: string, nextPosition: Vec3) {
  const targets = new Set(ids);
  if (targets.size === 0 || !nextPosition.every(Number.isFinite)) return;

  sceneObjects.update((objects) => {
    const byId = new Map(objects.map((object) => [object.id, object]));
    const active = byId.get(activeId);
    if (!active || active.locked || !targets.has(activeId)) return objects;

    // Вычисляем смещение относительно активного объекта, а не задаём группе одинаковую позицию.
    const delta: Vec3 = [
      nextPosition[0] - active.position[0],
      nextPosition[1] - active.position[1],
      nextPosition[2] - active.position[2]
    ];
    if (delta.every((value) => Math.abs(value) < 1e-10)) return objects;

    // Перемещаем только корни выделенных ветвей: потомки получат то же World Space смещение один раз.
    const roots = objects.filter((object) => {
      if (!targets.has(object.id) || object.locked) return false;
      let parentId = object.parentId;
      while (parentId) {
        // Заблокированный выделенный родитель не двигается и не должен подавлять дочерний корень.
        if (targets.has(parentId) && !byId.get(parentId)?.locked) return false;
        parentId = byId.get(parentId)?.parentId ?? null;
      }
      return true;
    });
    if (roots.length === 0) return objects;

    const affectedIds = new Set<string>();
    const visit = (parentId: string) => {
      for (const child of objects) {
        if (child.parentId !== parentId || affectedIds.has(child.id)) continue;
        affectedIds.add(child.id);
        visit(child.id);
      }
    };
    for (const root of roots) {
      affectedIds.add(root.id);
      visit(root.id);
    }

    let changed = false;
    const nextObjects = objects.map((object) => {
      if (!affectedIds.has(object.id) || object.locked) return object;
      changed = true;
      return {
        ...object,
        position: [
          object.position[0] + delta[0],
          object.position[1] + delta[1],
          object.position[2] + delta[2]
        ] as Vec3
      };
    });

    return changed ? nextObjects : objects;
  });
}

/** Поворачивает выбранные корневые ветви вокруг мирового pivot одной записью Undo. */
export function rotateSceneObjectsWorld(
  ids: string[],
  activeId: string,
  axis: Vec3,
  angleRadians: number
) {
  const targets = new Set(ids);
  const axisLength = Math.hypot(axis[0], axis[1], axis[2]);
  if (
    targets.size === 0 ||
    !axis.every(Number.isFinite) ||
    !Number.isFinite(angleRadians) ||
    axisLength < 1e-8 ||
    Math.abs(angleRadians) < 1e-10
  ) return;

  sceneObjects.update((objects) => {
    const byId = new Map(objects.map((object) => [object.id, object]));
    const active = byId.get(activeId);
    if (!active || active.locked || !targets.has(activeId)) return objects;

    const normalizedAxis = axis.map((value) => value / axisLength) as Vec3;
    const [ax, ay, az] = normalizedAxis;
    const cosine = Math.cos(angleRadians);
    const sine = Math.sin(angleRadians);
    const oneMinusCosine = 1 - cosine;

    // Матрица вращения Rodrigues в row-major формате.
    const rotation = [
      [cosine + ax * ax * oneMinusCosine, ax * ay * oneMinusCosine - az * sine, ax * az * oneMinusCosine + ay * sine, 0],
      [ay * ax * oneMinusCosine + az * sine, cosine + ay * ay * oneMinusCosine, ay * az * oneMinusCosine - ax * sine, 0],
      [az * ax * oneMinusCosine - ay * sine, az * ay * oneMinusCosine + ax * sine, cosine + az * az * oneMinusCosine, 0],
      [0, 0, 0, 1]
    ];

    // Renderer использует origin модели со смещением +1 по Z; учитываем его при world pivot.
    const pivot: Vec3 = [active.position[0], active.position[1], active.position[2] + (active.worldGeometry ? 0 : 1)];
    const translationToPivot = [
      [1, 0, 0, pivot[0]],
      [0, 1, 0, pivot[1]],
      [0, 0, 1, pivot[2]],
      [0, 0, 0, 1]
    ];
    const translationFromPivot = [
      [1, 0, 0, -pivot[0]],
      [0, 1, 0, -pivot[1]],
      [0, 0, 1, -pivot[2]],
      [0, 0, 0, 1]
    ];
    const aroundPivot = multiplyMatrix4(
      multiplyMatrix4(translationToPivot, rotation),
      translationFromPivot
    );

    // Вращаем только корни выбранных ветвей; потомки получают ту же мировую матрицу один раз.
    const roots = objects.filter((object) => {
      if (!targets.has(object.id) || object.locked) return false;
      let parentId = object.parentId;
      while (parentId) {
        // Заблокированный выделенный родитель не двигается и не должен подавлять дочерний корень.
        if (targets.has(parentId) && !byId.get(parentId)?.locked) return false;
        parentId = byId.get(parentId)?.parentId ?? null;
      }
      return true;
    });
    if (roots.length === 0) return objects;

    const affectedIds = new Set<string>();
    const visit = (parentId: string) => {
      for (const child of objects) {
        if (child.parentId !== parentId || affectedIds.has(child.id)) continue;
        affectedIds.add(child.id);
        visit(child.id);
      }
    };
    for (const root of roots) {
      affectedIds.add(root.id);
      visit(root.id);
    }

    let changed = false;
    const nextObjects = objects.map((object) => {
      if (!affectedIds.has(object.id) || object.locked) return object;
      const rotatedWorld = multiplyMatrix4(aroundPivot, composeWorldMatrix(object));
      const transform = decomposeLocalMatrix(rotatedWorld, object.worldGeometry ? 0 : 1);
      const next = {
        ...object,
        position: transform.position,
        rotationDeg: transform.rotationDeg,
        scale: transform.scale
      };
      if (
        next.position.some((value, index) => Math.abs(value - object.position[index]) > 1e-8) ||
        next.rotationDeg.some((value, index) => Math.abs(value - object.rotationDeg[index]) > 1e-8) ||
        Math.abs(next.scale - object.scale) > 1e-8
      ) changed = true;
      return next;
    });

    return changed ? nextObjects : objects;
  });
}

/** Масштабирует выбранные корневые ветви равномерно вокруг мирового pivot одной записью Undo. */
export function scaleSceneObjectsWorld(
  ids: string[],
  activeId: string,
  factor: number
) {
  const targets = new Set(ids);
  if (targets.size === 0 || !Number.isFinite(factor) || factor <= 0 || Math.abs(factor - 1) < 1e-8) return;

  sceneObjects.update((objects) => {
    const byId = new Map(objects.map((object) => [object.id, object]));
    const active = byId.get(activeId);
    if (!active || active.locked || !targets.has(activeId)) return objects;

    const roots = objects.filter((object) => {
      if (!targets.has(object.id) || object.locked) return false;
      let parentId = object.parentId;
      while (parentId) {
        // Заблокированный выделенный родитель не двигается и не должен подавлять дочерний корень.
        if (targets.has(parentId) && !byId.get(parentId)?.locked) return false;
        parentId = byId.get(parentId)?.parentId ?? null;
      }
      return true;
    });
    if (roots.length === 0) return objects;

    // Собираем потомков каждого выбранного корня; locked-узлы пропускаются,
    // но обход через них продолжается, как и в Renderer preview.
    const affectedIds = new Set<string>();
    const visit = (parentId: string) => {
      for (const child of objects) {
        if (child.parentId !== parentId || affectedIds.has(child.id)) continue;
        affectedIds.add(child.id);
        visit(child.id);
      }
    };
    for (const root of roots) {
      affectedIds.add(root.id);
      visit(root.id);
    }

    // Pivot совпадает с world origin модели в Vulkan (позиция + смещение Z=1).
    const pivot: Vec3 = [active.position[0], active.position[1], active.position[2] + (active.worldGeometry ? 0 : 1)];
    const toPivot = [
      [1, 0, 0, pivot[0]],
      [0, 1, 0, pivot[1]],
      [0, 0, 1, pivot[2]],
      [0, 0, 0, 1]
    ];
    const fromPivot = [
      [1, 0, 0, -pivot[0]],
      [0, 1, 0, -pivot[1]],
      [0, 0, 1, -pivot[2]],
      [0, 0, 0, 1]
    ];
    const scaleMatrix = [
      [factor, 0, 0, 0],
      [0, factor, 0, 0],
      [0, 0, factor, 0],
      [0, 0, 0, 1]
    ];
    const aroundPivot = multiplyMatrix4(
      multiplyMatrix4(toPivot, scaleMatrix),
      fromPivot
    );

    // Проверяем всю группу заранее: нельзя допустить частичное применение масштаба.
    const affectedObjects = objects.filter((object) =>
      affectedIds.has(object.id) && !object.locked
    );
    if (affectedObjects.some((object) => {
      const nextScale = object.scale * factor;
      return !Number.isFinite(nextScale) || nextScale < 0.001 || nextScale > 1000;
    })) return objects;

    let changed = false;
    const nextObjects = objects.map((object) => {
      if (!affectedIds.has(object.id) || object.locked) return object;

      const transform = decomposeLocalMatrix(
        multiplyMatrix4(aroundPivot, composeWorldMatrix(object)),
        object.worldGeometry ? 0 : 1
      );
      const next = {
        ...object,
        position: transform.position,
        rotationDeg: transform.rotationDeg,
        scale: transform.scale
      };
      if (
        next.position.some((value, index) => Math.abs(value - object.position[index]) > 1e-8) ||
        Math.abs(next.scale - object.scale) > 1e-8
      ) changed = true;
      return next;
    });

    return changed ? nextObjects : objects;
  });
}

/** Переключает видимость объекта; состояние синхронизируется с Vulkan Renderer. */
export function toggleSceneObjectVisibility(id: string) {
  sceneObjects.update((objects) =>
    objects.map((object) =>
      object.id === id ? { ...object, visible: !object.visible } : object
    )
  );
}

/** Блокировка запрещает трансформацию и удаление, но сохраняет возможность выбора. */
export function toggleSceneObjectLock(id: string) {
  sceneObjects.update((objects) =>
    objects.map((object) =>
      object.id === id ? { ...object, locked: !object.locked } : object
    )
  );
}

/** Применяет видимость к группе объектов одной операцией истории. */
export function setSceneObjectsVisibility(ids: string[], visible: boolean) {
  const targets = new Set(ids);
  if (targets.size === 0) return;

  sceneObjects.update((objects) =>
    objects.map((object) =>
      targets.has(object.id) ? { ...object, visible } : object
    )
  );
}

/** Применяет блокировку к группе объектов одной операцией истории. */
export function setSceneObjectsLock(ids: string[], locked: boolean) {
  const targets = new Set(ids);
  if (targets.size === 0) return;

  sceneObjects.update((objects) =>
    objects.map((object) =>
      targets.has(object.id) ? { ...object, locked } : object
    )
  );
}

/** Удаляет только незаблокированные объекты группы одной операцией истории. */
export function removeSceneObjects(ids: string[]) {
  const targets = new Set(ids);
  if (targets.size === 0) return;

  const removableIds = new Set(
    get(sceneObjects)
      .filter((object) => targets.has(object.id) && !object.locked)
      .map((object) => object.id)
  );
  if (removableIds.size === 0) return;

  sceneObjects.update((objects) =>
    objects
      .filter((object) => !removableIds.has(object.id))
      // Дети удалённого родителя становятся корневыми без изменения World Transform.
      .map((object) => removableIds.has(object.parentId ?? '') ? { ...object, parentId: null } : object)
  );

  const remainingIds = get(selectedSceneObjectIds).filter((id) => !removableIds.has(id));
  const activeId = get(selectedSceneObjectId);
  setSceneObjectSelection(remainingIds, activeId && remainingIds.includes(activeId) ? activeId : remainingIds[remainingIds.length - 1] ?? null);
}

export function removeSceneObject(id: string) {
  const target = get(sceneObjects).find((object) => object.id === id);
  if (!target || target.locked) return;

  sceneObjects.update((objects) =>
    objects
      .filter((object) => object.id !== id)
      .map((object) => object.parentId === id ? { ...object, parentId: null } : object)
  );

  const remainingIds = get(selectedSceneObjectIds).filter((selectedId) => selectedId !== id);
  const activeId = get(selectedSceneObjectId);
  if (remainingIds.length !== get(selectedSceneObjectIds).length) {
    setSceneObjectSelection(remainingIds, activeId === id ? remainingIds[remainingIds.length - 1] ?? null : activeId);
  }
}

function normalizeSelection(objects: SceneObject[]) {
  const existingIds = new Set(objects.map((object) => object.id));
  const selectedIds = get(selectedSceneObjectIds).filter((id) => existingIds.has(id));
  const activeId = get(selectedSceneObjectId);
  setSceneObjectSelection(selectedIds, activeId && existingIds.has(activeId) ? activeId : selectedIds[selectedIds.length - 1] ?? null);
}

export function undoScene(): boolean {
  const snapshot = undoStack.pop();

  if (!snapshot) return false;

  pushHistory(redoStack, get(sceneObjects));

  applyingHistory = true;
  sceneObjects.set(snapshot);
  applyingHistory = false;

  normalizeSelection(snapshot);
  publishHistory();

  return true;
}

export function redoScene(): boolean {
  const snapshot = redoStack.pop();

  if (!snapshot) return false;

  pushHistory(undoStack, get(sceneObjects));

  applyingHistory = true;
  sceneObjects.set(snapshot);
  applyingHistory = false;

  normalizeSelection(snapshot);
  publishHistory();

  return true;
}