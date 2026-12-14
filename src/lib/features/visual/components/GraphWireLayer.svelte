<script lang="ts">
  import type {
    Connection,
    GraphNode,
    Pin,
    PinType
  } from '$lib/features/visual/domain/contracts';
  import type { WirePoint } from '$lib/features/visual/graph';

  type LinkPreview = {
    a: WirePoint;
    b: WirePoint;
    color: string;
  } | null;

  let {
    connections,
    nodes,
    wirePaths,
    pinColors,
    thickness,
    opacity,
    zoom,
    linkPreview,
    buildPath
  }: {
    connections: Connection[];
    nodes: GraphNode[];
    wirePaths: Record<string, string>;
    pinColors: Record<PinType, string>;
    thickness: number;
    opacity: number;
    zoom: number;
    linkPreview: LinkPreview;
    buildPath: (start: WirePoint, end: WirePoint) => string;
  } = $props();

  function getPin(nodeId: string, pinId: string): Pin | undefined {
    return nodes.find((node) => node.id === nodeId)
      ?.pins.find((pin) => pin.id === pinId);
  }
</script>

    <svg class="wires">
      {#each graph.connections as connection (connection.id)}
        {@const from = graph.nodes.find(
          (node) => node.id === connection.fromNode
        )}

        {@const to = graph.nodes.find(
          (node) => node.id === connection.toNode
        )}

        {@const fromPin = from && getPin(
          connection.fromNode,
          connection.fromPin
        )}

        {@const toPin = to && getPin(
          connection.toNode,
          connection.toPin
        )}

        {@const path = wirePaths[connection.id]}

        {#if from && to && fromPin && toPin && path}
          <path
            data-connection-id={connection.id}
            d={path}
            stroke={PIN_COLORS[fromPin.type]}
            stroke-width={
              (
                $appSettings.blueprintWires.thickness +
                (fromPin.type === 'exec' ? 0.5 : 0)
              ) / Math.max(cam.zoom, 0.25)
            }
            stroke-linecap="round"
            stroke-linejoin="round"
            fill="none"
            opacity={$appSettings.blueprintWires.opacity}
          />
        {/if}
      {/each}

      {#if linkPreview}
        <path
          d={buildWirePath(
            linkPreview.a,
            linkPreview.b
          )}
          stroke={linkPreview.color}
          stroke-width={
            $appSettings.blueprintWires.thickness /
            Math.max(cam.zoom, 0.25)
          }
          stroke-linecap="round"
          stroke-linejoin="round"
          fill="none"
          stroke-dasharray="6 4"
          opacity="0.85"
        />
      {/if}


<style>
  .wires {
    position: absolute;

    left: 0;
    top: 0;

    width: 1px;
    height: 1px;

    overflow: visible;

    /*
     * SVG должен принимать pointer events,
     * чтобы контекстное меню могло определить Wire.
     */
    pointer-events: auto;

    z-index: 1;
  }

  /*
   * Реагируем только на видимую линию соединения.
   * Пустое пространство SVG не блокирует Canvas.
   */
  .wires path[data-connection-id] {
    pointer-events: stroke;
    cursor: context-menu;
  }

  .wires path[data-connection-id]:hover {
    filter:
      drop-shadow(
        0 0 3px rgba(255, 255, 255, 0.45)
      );
  }
</style>
