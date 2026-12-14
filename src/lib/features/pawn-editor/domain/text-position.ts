import type { SourcePosition } from './contracts';

/**
 * Преобразует UTF-16 offset textarea в zero-based line/character.
 * DOM selection и JavaScript String используют UTF-16 code units.
 */
export function getPawnPosition(
    source: string,
    offset: number
  ): SourcePosition {
    const safeOffset = Math.max(
      0,
      Math.min(offset, source.length)
    );

    const before = source.slice(0, safeOffset);

    const line = before.split('\n').length - 1;
    const lastNewline = before.lastIndexOf('\n');

    return {
      line,
      character: safeOffset - lastNewline - 1
    };
  }

  export function getPawnOffset(
    source: string,
    position: SourcePosition
  ): number {
    const lines = source.split('\n');

    const targetLine = Math.max(
      0,
      Math.min(position.line, lines.length - 1)
    );

    let offset = 0;

    for (let index = 0; index < targetLine; index += 1) {
      offset += lines[index].length + 1;
    }

    return offset + Math.min(
      position.character,
      lines[targetLine]?.length ?? 0
    );
  }

  export function getPawnPrefix(
    source: string,
    offset: number
  ): string {
    const safeOffset = Math.max(
      0,
      Math.min(offset, source.length)
    );

    const lineStart = source.lastIndexOf('\n', safeOffset - 1) + 1;
    const beforeCursor = source.slice(lineStart, safeOffset);

    return beforeCursor.match(/[A-Za-z_][A-Za-z0-9_]*$/)?.[0] ?? '';
  }
