# NodeGraph Architecture

## Responsibilities

NodeGraph is the Canvas composition root. It owns event lifecycle and orchestration,
while reusable coordinate math, wire routing, DOM pin lookup, diagnostics indexing and
Node visual semantics live in the Visual Graph layer.

## Module map

| Module | Responsibility |
| --- | --- |
| `graph/geometry.ts` | Screen / viewport / world coordinate transforms and cursor-anchored zoom |
| `graph/wire-routing.ts` | Bezier, Manhattan and Subway SVG route generation |
| `graph/dom-pins.ts` | Finds a rendered pin by stable Node ID and Pin ID |
| `graph/diagnostic-index.ts` | Groups Rust Compiler diagnostics by source Node |
| `graph/node-presentation.ts` | Node category, accent color and visual traits |
| `visual/NodeGraph.svelte` | Canvas events, pointer lifecycle, layout orchestration and SVG rendering |
| `visual/GraphNode.svelte` | Node DOM rendering and pin interaction |

## Coordinate contract

- Persisted Node coordinates are world-space.
- Camera contains pan X/Y and zoom.
- Pointer events arrive in browser screen-space.
- DOMRect values must be translated into world-space before they are used by SVG.
- Cursor-anchored zoom preserves the world point under the pointer.

The graph geometry functions are pure and do not read window/document or Svelte stores.

## Wire routing contract

Wire routing receives two world-space points, routing settings and camera zoom.
It returns an SVG path string. It does not read DOM elements or global settings.
The Canvas remains responsible for measuring real DOM pins and refreshing routes after
layout, camera, pin or node appearance changes.

## Diagnostic contract

Compiler diagnostics retain the Rust SourceMap graph/node identity. The Graph layer
filters the active graph and builds a Node ID index for the renderer. It does not rewrite
diagnostics and does not infer Node identity from array positions.

## Node presentation contract

Category labels, accent colors and convenience traits are presentation-only. They never
modify the persisted VisualProject or Rust Visual IR. Pawn generation remains exclusive
to the Rust Visual Compiler pipeline.

## Component boundaries

The Canvas UI is composed from focused Svelte components:

- `GraphToolbar.svelte` owns Canvas formatting and graph-assistant controls.
- `GraphWireLayer.svelte` renders persisted connections and the temporary link preview.
- `GraphNode.svelte` renders each Node and its Pin controls.
- `NodeGraph.svelte` remains the composition root for pointer lifecycle, Canvas camera,
  graph mutations, context menus and layout orchestration.

The Wire Layer receives resolved geometry and presentation settings through props. It does
not read stores or mutate VisualProject state.

## Pawn Editor Feature

Pawn Editor now consumes a dedicated feature boundary:
`domain/contracts.ts`, `domain/text-position.ts`,
`state/documents.ts` and `application/language-client.ts`.
Rust remains responsible for Pawn parsing, semantic analysis, include resolution,
workspace indexing, completion, hover, definition and references.
