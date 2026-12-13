import test from 'node:test';
import assert from 'node:assert/strict';

import {
  normalizeProjectPath,
  isWindowsAbsoluteProjectPath,
  projectPathKey,
  sameProjectPath,
  relativeProjectPath
} from '../src/lib/utils/project-paths.js';

test('normalizes Windows extended drive paths', () => {
  const extended = String.raw`\\?\C:\Users\Developer\Enex`;

  assert.equal(
    normalizeProjectPath(extended),
    'C:/Users/Developer/Enex'
  );
});

test('normalizes Windows extended UNC paths', () => {
  const extended =
    String.raw`\\?\UNC\server\share\Projects\Enex`;

  assert.equal(
    normalizeProjectPath(extended),
    '//server/share/Projects/Enex'
  );
});

test('detects extended Windows paths as Windows paths', () => {
  assert.equal(
    isWindowsAbsoluteProjectPath(
      String.raw`\\?\C:\Projects\Enex`
    ),
    true
  );

  assert.equal(
    isWindowsAbsoluteProjectPath(
      String.raw`\\?\UNC\server\share\Enex`
    ),
    true
  );
});

test('compares extended and regular Windows paths equally', () => {
  const extended =
    String.raw`\\?\C:\Users\Developer\Enex`;

  const regular =
    String.raw`c:\users\developer\enex`;

  assert.equal(
    sameProjectPath(extended, regular),
    true
  );

  assert.equal(
    projectPathKey(extended),
    projectPathKey(regular)
  );
});

test('resolves Pawn file from extended Project Root', () => {
  const root =
    String.raw`\\?\C:\Users\Developer\Enex`;

  const selected =
    String.raw`C:\Users\Developer\Enex\gamemodes\main.pwn`;

  assert.equal(
    relativeProjectPath(root, selected),
    'gamemodes/main.pwn'
  );
});

test('resolves Pawn file when both paths use extended prefix', () => {
  const root =
    String.raw`\\?\C:\Users\Developer\Enex`;

  const selected =
    String.raw`\\?\C:\Users\Developer\Enex\gamemodes\main.pwn`;

  assert.equal(
    relativeProjectPath(root, selected),
    'gamemodes/main.pwn'
  );
});

test('resolves mixed-case Windows paths', () => {
  const root = 'C:/Users/Developer/Enex';

  const selected =
    'c:/users/developer/enex/GAMEMODES/MAIN.PWN';

  assert.equal(
    relativeProjectPath(root, selected),
    'GAMEMODES/MAIN.PWN'
  );
});

test('resolves UNC file paths', () => {
  const root =
    String.raw`\\?\UNC\server\share\Projects\Enex`;

  const selected =
    String.raw`\\server\share\Projects\Enex\gamemodes\main.pwn`;

  assert.equal(
    relativeProjectPath(root, selected),
    'gamemodes/main.pwn'
  );
});

test('preserves Windows drive root', () => {
  assert.equal(
    normalizeProjectPath('C:/'),
    'C:/'
  );
});

test('rejects sibling directory with similar prefix', () => {
  assert.throws(
    () => relativeProjectPath(
      'C:/Projects/Enex',
      'C:/Projects/EnexBackup/main.pwn'
    ),
    /за пределами активного проекта/
  );
});

test('rejects files outside Project Root', () => {
  assert.throws(
    () => relativeProjectPath(
      'C:/Projects/Enex',
      'C:/OtherProject/main.pwn'
    ),
    /за пределами активного проекта/
  );
});

test('rejects parent directory traversal', () => {
  assert.throws(
    () => relativeProjectPath(
      'C:/Projects/Enex',
      'C:/Projects/Enex/../Outside/main.pwn'
    ),
    /недопустимые компоненты/
  );
});

test('rejects Project Root itself as a file', () => {
  assert.throws(
    () => relativeProjectPath(
      'C:/Projects/Enex',
      'C:/Projects/Enex'
    ),
    /за пределами активного проекта/
  );
});

test('keeps Unix paths case-sensitive', () => {
  assert.equal(
    sameProjectPath('/home/user/Enex/main.pwn', '/home/user/Enex/main.pwn'),
    true
  );

  assert.equal(
    sameProjectPath('/home/user/Enex/main.pwn', '/home/user/enex/main.pwn'),
    false
  );
});