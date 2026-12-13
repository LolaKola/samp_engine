import test from 'node:test';
import assert from 'node:assert/strict';

import {
  LAST_ACTIVE_PROJECT_KEY,
  readLastActiveProject,
  writeLastActiveProject,
  removeLastActiveProject
} from '../src/lib/utils/project-session.js';

/**
 * Создаёт изолированное хранилище для тестов.
 *
 * @param {Record<string, string>} initial
 */
function createStorage(initial = {}) {
  const values = new Map(Object.entries(initial));

  return {
    getItem(key) {
      return values.get(key) ?? null;
    },

    setItem(key, value) {
      values.set(key, value);
    },

    removeItem(key) {
      values.delete(key);
    },

    values
  };
}

test('reads the last active project path', () => {
  const root = 'C:/Projects/Enex';

  const storage = createStorage({
    [LAST_ACTIVE_PROJECT_KEY]: root
  });

  assert.equal(
    readLastActiveProject(storage),
    root
  );
});

test('returns null when the last project does not exist', () => {
  const storage = createStorage();

  assert.equal(
    readLastActiveProject(storage),
    null
  );
});

test('returns null for an empty stored project path', () => {
  const storage = createStorage({
    [LAST_ACTIVE_PROJECT_KEY]: '   '
  });

  assert.equal(
    readLastActiveProject(storage),
    null
  );
});

test('trims whitespace around the stored project path', () => {
  const storage = createStorage({
    [LAST_ACTIVE_PROJECT_KEY]: '  C:/Projects/Enex  '
  });

  assert.equal(
    readLastActiveProject(storage),
    'C:/Projects/Enex'
  );
});

test('writes the last active project path', () => {
  const storage = createStorage();

  assert.equal(
    writeLastActiveProject(storage, 'C:/Projects/Enex'),
    true
  );

  assert.equal(
    storage.getItem(LAST_ACTIVE_PROJECT_KEY),
    'C:/Projects/Enex'
  );
});

test('trims the path before writing', () => {
  const storage = createStorage();

  assert.equal(
    writeLastActiveProject(storage, '  C:/Projects/Enex  '),
    true
  );

  assert.equal(
    storage.getItem(LAST_ACTIVE_PROJECT_KEY),
    'C:/Projects/Enex'
  );
});

test('rejects empty project paths', () => {
  const storage = createStorage();

  assert.equal(
    writeLastActiveProject(storage, '   '),
    false
  );

  assert.equal(
    storage.getItem(LAST_ACTIVE_PROJECT_KEY),
    null
  );
});

test('removes the last active project without touching other keys', () => {
  const storage = createStorage({
    [LAST_ACTIVE_PROJECT_KEY]: 'C:/Projects/Enex',
    samp_engine_recent_projects: '[]'
  });

  assert.equal(
    removeLastActiveProject(storage),
    true
  );

  assert.equal(
    storage.getItem(LAST_ACTIVE_PROJECT_KEY),
    null
  );

  assert.equal(
    storage.getItem('samp_engine_recent_projects'),
    '[]'
  );
});

test('handles unavailable storage while reading', () => {
  const storage = {
    getItem() {
      throw new Error('Storage unavailable');
    }
  };

  assert.equal(
    readLastActiveProject(storage),
    null
  );
});

test('handles unavailable storage while writing', () => {
  const storage = {
    setItem() {
      throw new Error('Storage unavailable');
    }
  };

  assert.equal(
    writeLastActiveProject(storage, 'C:/Projects/Enex'),
    false
  );
});

test('handles unavailable storage while removing', () => {
  const storage = {
    removeItem() {
      throw new Error('Storage unavailable');
    }
  };

  assert.equal(
    removeLastActiveProject(storage),
    false
  );
});