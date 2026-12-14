import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

import { after, before, test } from 'node:test';
import { get } from 'svelte/store';
import { createServer } from 'vite';

const fixture = JSON.parse(
  await readFile(
    new URL('./fixtures/visual-codegen-integration.json', import.meta.url),
    'utf8'
  )
);

let vite;
let projectStore;
let duplicateFunction;
let createGraphAnnotation;
let updateGraphAnnotation;
let deleteGraphAnnotation;
let currentView;

before(async () => {
  vite = await createServer({
    configFile: false,
    root: process.cwd(),
    server: { middlewareMode: true },
    appType: 'custom'
  });

  const projectModule = await vite.ssrLoadModule(
    '/src/lib/features/visual/state/project.ts'
  );
  const functionCommands = await vite.ssrLoadModule(
    '/src/lib/features/visual/commands/functions.ts'
  );

  projectStore = projectModule.project;
  duplicateFunction = functionCommands.duplicateFunction;

  const annotationCommands = await vite.ssrLoadModule('/src/lib/features/visual/commands/annotations.ts');
  const editorState = await vite.ssrLoadModule('/src/lib/features/visual/state/editor.ts');
  createGraphAnnotation = annotationCommands.createGraphAnnotation;
  updateGraphAnnotation = annotationCommands.updateGraphAnnotation;
  deleteGraphAnnotation = annotationCommands.deleteGraphAnnotation;
  currentView = editorState.currentView;
});

after(async () => {
  if (vite) {
    await vite.close();
    vite = undefined;
  }
});

test('duplicates a Function Graph with isolated node, pin, wire and variable identities', () => {
  const sourceProject = structuredClone(fixture);
  const sourceFunction = sourceProject.functions[0];

  assert.ok(sourceFunction, 'Fixture должен содержать Function Graph');

  sourceFunction.localVariables.push({
    id: 'duplicate_test_local',
    name: 'duplicate_test_local',
    type: 'integer',
    scope: 'local',
    functionId: sourceFunction.id,
    defaultValue: '7'
  });

  sourceFunction.nodes.push({
    id: 'duplicate_test_local_read',
    kind: 'var_get',
    title: 'Get Local',
    x: 700,
    y: 300,
    pins: [
      {
        id: 'duplicate_test_local_output',
        name: 'Value',
        type: 'integer',
        direction: 'output'
      }
    ],
    varId: 'duplicate_test_local',
    pinValues: {}
  });

  sourceFunction.nodes.push({
    id: 'duplicate_test_recursive_call',
    kind: 'call',
    title: sourceFunction.name,
    subtitle: 'function',
    x: 900,
    y: 300,
    pins: [],
    functionId: sourceFunction.id,
    pinValues: {}
  });

  projectStore.set(sourceProject);

  const duplicatedId = duplicateFunction(sourceFunction.id);

  assert.ok(duplicatedId, 'Команда должна вернуть ID новой функции');

  const updatedProject = get(projectStore);
  const duplicated = updatedProject.functions.find(
    (fn) => fn.id === duplicatedId
  );

  assert.ok(duplicated, 'Новая функция должна быть добавлена в проект');
  assert.notEqual(duplicated.id, sourceFunction.id);
  assert.notEqual(duplicated.name, sourceFunction.name);
  assert.equal(duplicated.pure, sourceFunction.pure);

  const sourceNodeIds = new Set(sourceFunction.nodes.map((node) => node.id));
  const copiedNodeIds = new Set(duplicated.nodes.map((node) => node.id));

  for (const id of copiedNodeIds) {
    assert.ok(!sourceNodeIds.has(id), `Node ID ${id} должен быть новым`);
  }

  const sourcePinIds = new Set(
    sourceFunction.nodes.flatMap((node) => node.pins.map((pin) => pin.id))
  );
  const copiedPinIds = new Set(
    duplicated.nodes.flatMap((node) => node.pins.map((pin) => pin.id))
  );

  for (const id of copiedPinIds) {
    assert.ok(!sourcePinIds.has(id), `Pin ID ${id} должен быть новым`);
  }

  const sourceConnectionIds = new Set(
    sourceFunction.connections.map((connection) => connection.id)
  );

  for (const connection of duplicated.connections) {
    assert.ok(
      !sourceConnectionIds.has(connection.id),
      'Каждое скопированное соединение должно иметь новый ID'
    );

    const fromNode = duplicated.nodes.find(
      (node) => node.id === connection.fromNode
    );
    const toNode = duplicated.nodes.find(
      (node) => node.id === connection.toNode
    );

    assert.ok(fromNode, 'Source Node соединения должен принадлежать копии');
    assert.ok(toNode, 'Target Node соединения должен принадлежать копии');
    assert.ok(
      fromNode.pins.some((pin) => pin.id === connection.fromPin),
      'Source Pin соединения должен принадлежать копии'
    );
    assert.ok(
      toNode.pins.some((pin) => pin.id === connection.toPin),
      'Target Pin соединения должен принадлежать копии'
    );
  }

  const copiedLocal = duplicated.localVariables.find(
    (variable) => variable.name === 'duplicate_test_local'
  );

  assert.ok(copiedLocal, 'Локальная переменная должна быть скопирована');
  assert.notEqual(copiedLocal.id, 'duplicate_test_local');
  assert.equal(copiedLocal.functionId, duplicated.id);

  const copiedRead = duplicated.nodes.find(
    (node) => node.id !== 'duplicate_test_local_read' &&
      node.kind === 'var_get' &&
      node.title === 'Get Local'
  );

  assert.ok(copiedRead, 'Node чтения локальной переменной должен быть скопирован');
  assert.equal(copiedRead.varId, copiedLocal.id);

  const copiedRecursiveCall = duplicated.nodes.find(
    (node) => node.kind === 'call' &&
      node.title === duplicated.name
  );

  assert.ok(copiedRecursiveCall, 'Рекурсивный Call Node должен быть скопирован');
  assert.equal(
    copiedRecursiveCall.functionId,
    duplicated.id,
    'Рекурсивный вызов должен ссылаться на новую функцию'
  );
});


test('stores Blueprint comments and regions per graph and validates annotation updates', () => {
  const sourceProject = structuredClone(fixture);
  projectStore.set(sourceProject);
  currentView.set('event');

  const commentId = createGraphAnnotation('comment', 120, 240);
  let updatedProject = get(projectStore);
  let comment = updatedProject.eventGraph.annotations.find((annotation) => annotation.id === commentId);
  assert.ok(comment, 'Comment должен сохраниться в Event Graph');
  assert.equal(comment.kind, 'comment');
  assert.equal(comment.width, 240);

  assert.equal(updateGraphAnnotation(commentId, {
    title: 'Connection flow',
    text: 'Explains the player connection sequence.',
    x: 180,
    y: 300,
    width: 10,
    height: 12,
    color: 'invalid'
  }), true);

  updatedProject = get(projectStore);
  comment = updatedProject.eventGraph.annotations.find((annotation) => annotation.id === commentId);
  assert.equal(comment.title, 'Connection flow');
  assert.equal(comment.text, 'Explains the player connection sequence.');
  assert.equal(comment.x, 180);
  assert.equal(comment.y, 300);
  assert.equal(comment.width, 120, 'Минимальная ширина должна быть ограничена');
  assert.equal(comment.height, 80, 'Минимальная высота должна быть ограничена');
  assert.equal(comment.color, '#64748b', 'Некорректный цвет должен быть нормализован');

  if (sourceProject.functions[0]) {
    currentView.set(sourceProject.functions[0].id);
    const regionId = createGraphAnnotation('region', 500, 300);
    updatedProject = get(projectStore);
    const targetFunction = updatedProject.functions.find((fn) => fn.id === sourceProject.functions[0].id);
    assert.ok(targetFunction.annotations.some((annotation) => annotation.id === regionId));
    assert.ok(!targetFunction.annotations.some((annotation) => annotation.id === commentId));
    assert.equal(deleteGraphAnnotation(regionId), true);
    assert.equal(deleteGraphAnnotation(regionId), false);
  }
});
