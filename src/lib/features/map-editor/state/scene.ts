import { get, writable } from 'svelte/store';
import { rendererClient } from '$lib/features/vulkan';

export type Vec3 = [number, number, number];

export type SceneObject = {
  id: string;
  name: string;
  modelId: number;
  gtaRoot: string;
  position: Vec3;
  rotationDeg: Vec3;
  scale: number;
  parentId: string | null;
  visible: boolean;
  locked: boolean;
};

type NewSceneObject = Omit<SceneObject, 'id' | 'visible' | 'locked' | 'parentId'>;

/** Клонирует Vec3, сохраняя tuple-тип из трёх координат. */
function cloneVec3(value: Vec3): Vec3 {
  return [value[0], value[1], value[2]];
}

const MAX_HISTORY = 100;

export const sceneObjects = writable<SceneObject[]>([]);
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

  const objects = snapshot.map((object) => ({
    id: object.id,
    gtaRoot: object.gtaRoot,
    model: object.name,
    position: [...object.position],
    rotationDeg: [...object.rotationDeg],
    scale: object.scale,
    parentId: object.parentId,
    visible: object.visible
  }));

  syncQueue = syncQueue
    .catch(() => undefined)
    .then(async () => {
      if (!rendererReady || version !== syncVersion) return;

      try {
        await rendererClient.replaceEditorScene(objects.map((object) => ({
          id: object.id,
          gtaRoot: object.gtaRoot,
          model: object.model,
          position: object.position as [number, number, number],
          rotationDeg: object.rotationDeg as [number, number, number],
          scale: object.scale,
          parentId: object.parentId,
          visible: object.visible
        })));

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
      old.parentId !== object.parentId ||
      old.position.some((value, axis) => value !== object.position[axis]) ||
      old.rotationDeg.some((value, axis) => value !== object.rotationDeg[axis]) ||
      old.scale !== object.scale ||
      old.visible !== object.visible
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

  // Lock — редакторское ограничение: его переключение не должно
  // пересоздавать GPU-ресурсы и перезагружать DFF-модели.
  if (rendererReady && rendererChanged) {
    scheduleSceneSync(next);
  }
});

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
  selectedSceneObjectId.set(id);

  return id;
}

export function selectSceneObject(id: string | null) {
  selectedSceneObjectId.set(id);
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
    objects.filter((object) => !removableIds.has(object.id))
  );

  const selectedId = get(selectedSceneObjectId);
  if (selectedId && removableIds.has(selectedId)) {
    // Если активный объект удалён, сохраняем выделение оставшихся заблокированных объектов.
    const remainingSelected = get(sceneObjects).find((object) => targets.has(object.id));
    selectedSceneObjectId.set(remainingSelected?.id ?? null);
  }
}

export function removeSceneObject(id: string) {
  const target = get(sceneObjects).find((object) => object.id === id);
  if (!target || target.locked) return;

  sceneObjects.update((objects) =>
    objects.filter((object) => object.id !== id)
  );

  if (get(selectedSceneObjectId) === id) {
    selectedSceneObjectId.set(null);
  }
}

function normalizeSelection(objects: SceneObject[]) {
  const selected = get(selectedSceneObjectId);

  if (selected && !objects.some((object) => object.id === selected)) {
    selectedSceneObjectId.set(null);
  }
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