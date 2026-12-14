/**
 * Система координат Blueprint Canvas.
 *
 * Все координаты Graph Model хранятся в world-space.
 * Camera переводит world-space в viewport-space, а pointer events приходят в screen-space.
 */
export interface WirePoint { x: number; y: number; }
export interface CameraTransform { x: number; y: number; zoom: number; }
export interface ViewportOrigin { left: number; top: number; }
export interface ScreenPoint { x: number; y: number; }

export function screenToWorld(
  screenX:number, screenY:number,
  viewport:ViewportOrigin,
  camera:CameraTransform
):WirePoint {
  return {
    x:(screenX-viewport.left-camera.x)/camera.zoom,
    y:(screenY-viewport.top-camera.y)/camera.zoom
  };
}

export function worldToScreen(
  world:WirePoint,
  camera:CameraTransform
):ScreenPoint {
  return {
    x:world.x*camera.zoom+camera.x,
    y:world.y*camera.zoom+camera.y
  };
}

/**
 * Масштабирует Canvas относительно позиции курсора.
 * Точка под курсором остаётся на прежнем месте экрана.
 */
export function zoomCameraAtPoint(
  camera:CameraTransform,
  pointer:ScreenPoint,
  factor:number,
  minZoom=0.25,
  maxZoom=2.5
):CameraTransform {
  const nextZoom=Math.min(maxZoom,Math.max(minZoom,camera.zoom*factor));
  const worldX=(pointer.x-camera.x)/camera.zoom;
  const worldY=(pointer.y-camera.y)/camera.zoom;

  return {
    zoom:nextZoom,
    x:pointer.x-worldX*nextZoom,
    y:pointer.y-worldY*nextZoom
  };
}

export function panCameraBy(
  camera:CameraTransform,
  delta:ScreenPoint
):CameraTransform {
  return {
    ...camera,
    x:camera.x+delta.x,
    y:camera.y+delta.y
  };
}
