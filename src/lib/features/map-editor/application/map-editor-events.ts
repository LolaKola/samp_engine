import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { get } from 'svelte/store';
import {
  sceneObjects,
  selectedSceneObjectIds,
  selectSceneObject,
  toggleSceneObjectSelection,
  translateSceneObjectsWorld,
  rotateSceneObjectsWorld,
  scaleSceneObjectsWorld,
  gizmoPreview,
  type SceneObjectTransformPreview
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
    await listen<SceneObjectTransformPreview | null>('map-editor-gizmo-preview', (event) => {
      const preview = event.payload;
      if (!preview) {
        gizmoPreview.set(null);
        return;
      }

      if (
        !preview.objectId ||
        !preview.position.every(Number.isFinite) ||
        !preview.rotationDeg.every(Number.isFinite) ||
        !Number.isFinite(preview.scale) ||
        preview.scale <= 0
      ) return;

      gizmoPreview.set(preview);
    })
  );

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
      if (!ids.includes(objectId)) return;

      const active = get(sceneObjects).find((object) => object.id === objectId);
      if (!active || active.locked) return;

      translateSceneObjectsWorld(ids, objectId, [
        active.position[0] + delta[0],
        active.position[1] + delta[1],
        active.position[2] + delta[2]
      ]);
      gizmoPreview.set(null);
    })
  );

  unlisteners.push(
    await listen<RotatedPayload>('map-editor-gizmo-rotated', (event) => {
      const { objectId, axis, angleRadians } = event.payload;
      if (!axis.every(Number.isFinite) || !Number.isFinite(angleRadians)) return;

      const ids = get(selectedSceneObjectIds);
      if (!ids.includes(objectId)) return;

      const active = get(sceneObjects).find((object) => object.id === objectId);
      if (!active || active.locked) return;

      rotateSceneObjectsWorld(ids, objectId, axis, angleRadians);
      gizmoPreview.set(null);
    })
  );

  unlisteners.push(
    await listen<ScaledPayload>('map-editor-gizmo-scaled', (event) => {
      const { objectId, factor } = event.payload;
      if (!Number.isFinite(factor) || factor <= 0) return;

      const ids = get(selectedSceneObjectIds);
      if (!ids.includes(objectId)) return;

      const active = get(sceneObjects).find((object) => object.id === objectId);
      if (!active || active.locked) return;

      scaleSceneObjectsWorld(ids, objectId, factor);
      gizmoPreview.set(null);
    })
  );

  return async () => {
    for (const off of unlisteners) {
      await off();
    }
  };
}
