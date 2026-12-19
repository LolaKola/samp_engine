import { invoke } from '@tauri-apps/api/core';

import type {
  AssetPreviewLoadRequest,
  NativeViewportBounds,
  RendererRuntimeSnapshot,
  RendererSceneObjectSpec
} from '../domain/contracts';

/**
 * Единственная frontend IPC-точка для нативного Vulkan Renderer.
 *
 * Клиент передаёт только CPU-owned данные. GPU resources, Vulkan handles
 * и команды render loop остаются во владении Rust render thread.
 */
export const rendererClient = {
  initEditorViewport(bounds: NativeViewportBounds): Promise<string> {
    return invoke<string>('init_vulkan', bounds);
  },

  initAssetPreviewViewport(bounds: NativeViewportBounds): Promise<string> {
    return invoke<string>('init_asset_preview', bounds);
  },

  resizeEditorViewport(bounds: NativeViewportBounds): Promise<void> {
    return invoke<void>('resize_vulkan', bounds);
  },

  resizeAssetPreviewViewport(bounds: NativeViewportBounds): Promise<void> {
    return invoke<void>('resize_asset_preview', bounds);
  },

  stopEditorViewport(): Promise<void> {
    return invoke<void>('stop_vulkan');
  },

  stopAssetPreviewViewport(): Promise<void> {
    return invoke<void>('stop_asset_preview');
  },

  resetCamera(): Promise<void> {
    return invoke<void>('vk_reset_camera');
  },

  setEditorVisible(visible: boolean): Promise<void> {
    return invoke<void>('vk_set_visible', { visible });
  },

  replaceEditorScene(objects: RendererSceneObjectSpec[]): Promise<void> {
    return invoke<void>('vk_replace_scene', { objects });
  },

  /** Добавляет world batch в Vulkan Scene; первый пакет очищает предыдущую карту. */
  appendEditorScene(objects: RendererSceneObjectSpec[], clearExisting = false): Promise<void> {
    return invoke<void>('vk_append_scene', { objects, clearExisting });
  },

  /** Передаёт ID выделенных объектов для Vulkan-подсветки. */
  setEditorSelection(ids: string[], activeId: string | null): Promise<void> {
    return invoke<void>('vk_set_selection', { ids, activeId });
  },

  /** Переключает отображение Move/Rotate/Scale Gizmo в Vulkan Renderer. */
  setEditorGizmoMode(mode: 'hidden' | 'move' | 'rotate' | 'scale'): Promise<void> {
    return invoke<void>('vk_set_gizmo_mode', { mode });
  },

  /** Передаёт настройки привязки трансформаций при удержании Shift. */
  setEditorGizmoSnapSettings(settings: {
    enabled: boolean;
    moveStep: number;
    rotateStepDegrees: number;
    scaleStep: number;
  }): Promise<void> {
    return invoke<void>('vk_set_gizmo_snap_settings', settings);
  },

  /** Передаёт заблокированные ID без пересоздания GPU-сцены. */
  setEditorLockedObjects(ids: string[]): Promise<void> {
    return invoke<void>('vk_set_locked_objects', { ids });
  },

  loadEditorTexture(gtaRoot: string, txd: string): Promise<void> {
    return invoke<void>('vk_load_texture', { gtaRoot, txd });
  },

  applyEditorTexture(
    gtaRoot: string,
    txd: string,
    rasterName: string
  ): Promise<void> {
    return invoke<void>('vk_apply_texture', { gtaRoot, txd, rasterName });
  },

  spawnEditorObject(
    gtaRoot: string,
    model: string,
    x: number,
    y: number,
    z: number
  ): Promise<void> {
    return invoke<void>('vk_spawn_object', { gtaRoot, model, x, y, z });
  },

  previewAsset(request: AssetPreviewLoadRequest): Promise<void> {
    return invoke<void>('vk_preview_object', {
      gtaRoot: request.gtaRoot,
      model: request.model,
      txdName: request.txdName
    });
  },

  clearAssetPreview(): Promise<void> {
    return invoke<void>('vk_clear_asset_preview');
  },

  async getRuntimeSnapshot(): Promise<RendererRuntimeSnapshot | null> {
    return invoke<RendererRuntimeSnapshot | null>('get_vulkan_renderer_status');
  }
};
