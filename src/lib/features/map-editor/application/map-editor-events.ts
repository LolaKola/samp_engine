import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { get } from 'svelte/store';
import {
  sceneObjects,
  selectedSceneObjectIds,
  selectedSceneObjectId,
  selectSceneObject,
  setSceneObjectSelection,
  toggleSceneObjectSelection,
  translateSceneObjectsWorld,
  rotateSceneObjectsWorld,
  scaleSceneObjectsWorld
} from '../state/scene';

type PickedPayload = {
  objectId: string | null;
  additive: boolean;
};

type TranslatedPayload = {
  objectId: string;
  delta: [number, number, number];
};

type RotatedPayload = {
  objectId: string;
  axis: [number, number, number];
  angleRadians: number;
};

type ScaledPayload = {
  objectId: string;
  factor: number;
};

/**
 * Подписка на native pick/gizmo events из Vulkan render thread.
 *
 * Вызывать один раз при монтировании Map Editor; unlisten при unmount.
 * Мутирует только domain store — GPU остаётся на render thread.
 */
export async function bindMapEditorNativeEvents(): Promise<UnlistenFn> {
  const unlisteners: UnlistenFn[] = [];

  unlisteners.push(
    await listen<PickedPayload>('map-editor-object-picked', (event) => {
      const { objectId, additive } = event.payload;

      if (!objectId) {
        if (!additive) selectSceneObject(null);
        return;
      }

      if (additive) {
        toggleSceneObjectSelection(objectId);
        return;
      }

      selectSceneObject(objectId);
    })
  );

  unlisteners.push(
    await listen<TranslatedPayload>('map-editor-gizmo-translated', (event) => {
      const { objectId, delta } = event.payload;
      if (!delta.every(Number.isFinite)) return;

      const ids = get(selectedSceneObjectIds);
      const activeId = get(selectedSceneObjectId) ?? objectId;
      if (!ids.includes(objectId) && objectId !== activeId) return;

      const active = get(sceneObjects).find((object) => object.id === activeId);
      if (!active || active.locked) return;

      const targets = ids.length > 0 ? ids : [objectId];
      translateSceneObjectsWorld(targets, activeId, [
        active.position[0] + delta[0],
        active.position[1] + delta[1],
        active.position[2] + delta[2]
      ]);
    })
  );

  unlisteners.push(
    await listen<RotatedPayload>('map-editor-gizmo-rotated', (event) => {
      const { objectId, axis, angleRadians } = event.payload;
      if (!axis.every(Number.isFinite) || !Number.isFinite(angleRadians)) return;

      const ids = get(selectedSceneObjectIds);
      const activeId = get(selectedSceneObjectId) ?? objectId;
      if (!ids.includes(objectId) && objectId !== activeId) return;

      const targets = ids.length > 0 ? ids : [objectId];
      rotateSceneObjectsWorld(targets, activeId, axis, angleRadians);
    })
  );

  unlisteners.push(
    await listen<ScaledPayload>('map-editor-gizmo-scaled', (event) => {
      const { objectId, factor } = event.payload;
      if (!Number.isFinite(factor) || factor <= 0) return;

      const ids = get(selectedSceneObjectIds);
      const activeId = get(selectedSceneObjectId) ?? objectId;
      if (!ids.includes(objectId) && objectId !== activeId) return;

      const targets = ids.length > 0 ? ids : [objectId];
      scaleSceneObjectsWorld(targets, activeId, factor);
    })
  );

  return async () => {
    for (const off of unlisteners) {
      await off();
    }
  };
}
