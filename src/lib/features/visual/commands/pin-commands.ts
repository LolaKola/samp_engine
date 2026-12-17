import { defaultValueFor, makeDataPin } from '../domain/types';
import { pruneGraphConnections } from './graph-integrity';
import { updateActiveGraph } from './graph-context';

/**
 * Извлекает уникальные имена аргументов Format String.
 * {0} становится Arg0, {PlayerName} — PlayerName.
 * Удвоенные фигурные скобки считаются обычным текстом.
 */
function getFormatStringArgumentNames(format: string): string[] {
  const names = new Map<string, string>();
  // Пустые {} получают последовательные имена Arg0, Arg1 и т.д.
  // Явные {0} и именованные {PlayerName} остаются совместимыми.
  const pattern = /\{([A-Za-z_][A-Za-z0-9_]*|[0-9]*)(?::[^{}]+)?\}/g;
  let match: RegExpExecArray | null;
  let nextPositionalIndex = 0;

  while ((match = pattern.exec(format)) !== null) {
    if (
      (match.index > 0 && format[match.index - 1] === '{') ||
      format[pattern.lastIndex] === '}'
    ) {
      continue;
    }

    const rawKey = match[1].trim();
    const isNumeric = /^[0-9]+$/.test(rawKey);
    const isPositional = rawKey.length === 0 || isNumeric;
    const positionalIndex = rawKey.length === 0
      ? nextPositionalIndex++
      : Number(rawKey);
    if (isNumeric) {
      nextPositionalIndex = Math.max(nextPositionalIndex, positionalIndex + 1);
    }
    const name = isPositional
      ? `Arg${rawKey.length === 0 ? positionalIndex : rawKey}`
      : rawKey;

    if (name.toLowerCase() === 'format' || name.toLowerCase() === 'result') {
      continue;
    }

    names.set(name.toLowerCase(), name);
    if (names.size >= 16) break;
  }

  return [...names.values()];
}

export function setPinValue(nodeId: string, pinId: string, value: string) {
  updateActiveGraph((nodes, connections) => {
    const nextNodes = nodes.map((node) => {
      if (node.id !== nodeId) return node;

      const pinValues = {
        ...(node.pinValues ?? {}),
        [pinId]: value
      };

      const isFormatPattern =
        node.kind === 'format_string' &&
        node.pins.some((pin) => pin.id === pinId && pin.name === 'Format');

      if (!isFormatPattern) {
        return { ...node, pinValues };
      }

      const existingByName = new Map(
        node.pins
          .filter((pin) => pin.dynamic === true && pin.direction === 'input')
          .map((pin) => [pin.name.toLowerCase(), pin])
      );

      const argumentPins = getFormatStringArgumentNames(value).map((name) => {
        const previous = existingByName.get(name.toLowerCase());

        return previous
          ? {
              ...previous,
              name,
              type: 'wildcard' as const,
              direction: 'input' as const,
              dynamic: true
            }
          : {
              ...makeDataPin('input', 'wildcard', name),
              dynamic: true
            };
      });

      const stablePins = node.pins.filter((pin) => pin.dynamic !== true);
      const formatIndex = stablePins.findIndex((pin) => pin.name === 'Format');
      const insertionIndex = Math.max(0, formatIndex + 1);
      const pins = [
        ...stablePins.slice(0, insertionIndex),
        ...argumentPins,
        ...stablePins.slice(insertionIndex)
      ];

      const validPinIds = new Set(pins.map((pin) => pin.id));
      const nextPinValues: Record<string, string> = Object.fromEntries(
        Object.entries(pinValues).filter(([id]) => validPinIds.has(id))
      );

      for (const pin of argumentPins) {
        if (!(pin.id in nextPinValues)) {
          nextPinValues[pin.id] = defaultValueFor(pin.type);
        }
      }

      return { ...node, pins, pinValues: nextPinValues };
    });

    // Удалённые placeholders должны удалять и связанные с ними провода.
    return pruneGraphConnections({ nodes: nextNodes, connections });
  });
}

/** Collect all pin defaults from all graphs for codegen */
