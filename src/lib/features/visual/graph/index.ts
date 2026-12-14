/**
 * Public API of the Visual Graph layer.
 * Canvas math and presentation helpers stay outside Svelte components.
 */
export {
  screenToWorld,
  worldToScreen,
  zoomCameraAtPoint,
  panCameraBy
} from './geometry';
export type {
  WirePoint,
  CameraTransform,
  ViewportOrigin,
  ScreenPoint
} from './geometry';
export { roundedPolyline, buildWirePath } from './wire-routing';
export type { WireRoutingStyle, WireRoutingSettings } from './wire-routing';
export { findPinElement } from './dom-pins';
export { indexDiagnosticsByNode } from './diagnostic-index';
export type { GraphNodeDiagnosticLike } from './diagnostic-index';
export {
  getNodeCategory,
  getNodeAccentColor,
  getNodePresentation
} from './node-presentation';
export type { NodePresentation } from './node-presentation';
