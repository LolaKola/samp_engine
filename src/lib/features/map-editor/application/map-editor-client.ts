import { invoke } from '@tauri-apps/api/core';
import { rendererClient } from '$lib/features/vulkan';
import type { NativeViewportBounds } from '$lib/features/vulkan';
import type { AssetLists, TxdRaster } from '../domain/contracts';
import type { GtaWorldSnapshot } from '$lib/features/vulkan/domain/contracts';

/**
 * Единый application-клиент Map Editor.
 * UI не вызывает Tauri IPC напрямую: команды Renderer делегируются
 * существующему Vulkan-клиенту, а игровые каталоги — этому адаптеру.
 */
export const mapEditorClient = {
  /** Загружает списки моделей GTA SA для Asset Browser. */
  getAssetLists(gtaRoot: string): Promise<AssetLists> {
    return invoke<AssetLists>('gta_asset_lists', { gtaRoot, imgPath: null });
  },

  /** Загружает IDE/IPL и размещения из стандартных IMG архивов GTA SA. */
  loadWorld(gtaRoot: string): Promise<GtaWorldSnapshot> {
    return invoke<GtaWorldSnapshot>('load_gta_world', { gtaRoot });
  },

  /** Получает список растров указанной TXD-текстуры. */
  listTextureRasters(gtaRoot: string, txd: string): Promise<TxdRaster[]> {
    return invoke<TxdRaster[]>('vk_list_txd_rasters', { gtaRoot, txd });
  },

  /** Запускает нативный viewport редактора. */
  initViewport(bounds: NativeViewportBounds): Promise<string> {
    return rendererClient.initEditorViewport(bounds);
  },

  /** Синхронизирует размеры нативного viewport с DOM-контейнером. */
  resizeViewport(bounds: NativeViewportBounds): Promise<void> {
    return rendererClient.resizeEditorViewport(bounds);
  },

  /** Останавливает viewport и освобождает его нативные ресурсы. */
  stopViewport(): Promise<void> {
    return rendererClient.stopEditorViewport();
  },

  /** Меняет видимость нативного HWND при открытии модальных окон. */
  setViewportVisible(visible: boolean): Promise<void> {
    return rendererClient.setEditorVisible(visible);
  },

  /** Синхронизирует выделенные ID с Vulkan Renderer. */
  setSelection(ids: string[], activeId: string | null): Promise<void> {
    return rendererClient.setEditorSelection(ids, activeId);
  },

  /** Синхронизирует блокировки объектов с hit testing Transform Gizmo. */
  setLockedObjects(ids: string[]): Promise<void> {
    return rendererClient.setEditorLockedObjects(ids);
  },

  /** Переключает режимы Move, Rotate и Scale в Transform Gizmo. */
  setGizmoMode(mode: 'hidden' | 'move' | 'rotate' | 'scale'): Promise<void> {
    return rendererClient.setEditorGizmoMode(mode);
  },

  /** Обновляет шаги Shift-привязки Move, Rotate и Scale. */
  setGizmoSnapSettings(settings: {
    enabled: boolean;
    moveStep: number;
    rotateStepDegrees: number;
    scaleStep: number;
  }): Promise<void> {
    return rendererClient.setEditorGizmoSnapSettings(settings);
  },

  /**
   * Добавляет пакет объектов GTA World в Vulkan Scene без повторной замены всей сцены.
   * Первый пакет очищает предыдущий мир, следующие дополняют уже загруженную геометрию.
   */
  appendEditorScene(objects: import('$lib/features/vulkan/domain/contracts').RendererSceneObjectSpec[], clearExisting = false): Promise<void> {
    return rendererClient.appendEditorScene(objects, clearExisting);
  },

  /** Возвращает реальные метрики CPU/GPU публикации объектов мира. */
  getRendererRuntimeSnapshot() {
    return rendererClient.getRuntimeSnapshot();
  },

  /** Фокусирует камеру на границах загруженной карты. */
  focusCamera(target: [number, number, number], distance: number): Promise<void> {
    return invoke<void>('vk_focus_camera', { target, distance });
  },

  /** Сбрасывает камеру сцены. */
  resetCamera(): Promise<void> {
    return rendererClient.resetCamera();
  },

  /** Загружает TXD в ресурсы основной сцены. */
  loadTexture(gtaRoot: string, txd: string): Promise<void> {
    return rendererClient.loadEditorTexture(gtaRoot, txd);
  },

  /** Применяет выбранный растр к основной сцене. */
  applyTexture(gtaRoot: string, txd: string, rasterName: string): Promise<void> {
    return rendererClient.applyEditorTexture(gtaRoot, txd, rasterName);
  }
};
