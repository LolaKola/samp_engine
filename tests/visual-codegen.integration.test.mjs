import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';

import {
  after,
  before,
  test
} from 'node:test';

import { createServer } from 'vite';

let vite;
let generatePawnCode;
let getPawnEventContract;
let formatPawnLiteral;
let formatPawnFunctionSignature;
let formatPawnVariableDeclaration;

const fixtureContent = await readFile(
  new URL(
    './fixtures/visual-codegen-integration.json',
    import.meta.url
  ),
  'utf8'
);

const fixture = JSON.parse(fixtureContent);

const pawnLiteralFixtureContent = await readFile(
  new URL(
    './fixtures/pawn-literal-parity.json',
    import.meta.url
  ),
  'utf8'
);

const pawnLiteralFixture = JSON.parse(
  pawnLiteralFixtureContent
);

const pawnFunctionAbiFixtureContent = await readFile(
  new URL(
    './fixtures/pawn-function-abi-parity.json',
    import.meta.url
  ),
  'utf8'
);

const pawnEventFixtureContent = await readFile(
  new URL(
    './fixtures/pawn-event-callback-parity.json',
    import.meta.url
  ),
  'utf8'
);

const pawnEventFixture = JSON.parse(
  pawnEventFixtureContent
);

const pawnFunctionAbiFixture = JSON.parse(
  pawnFunctionAbiFixtureContent
);

before(async () => {
  vite = await createServer({
    configFile: false,
    root: process.cwd(),
    resolve: {
      // В тестовом Vite без svelte.config.ts вручную подключаем
      // тот же $lib alias, который используется приложением.
      alias: {
        '$lib': resolve(process.cwd(), 'src/lib')
      }
    },
    server: {
      middlewareMode: true
    },
    appType: 'custom'
  });

  const codegenModule = await vite.ssrLoadModule(
    '/src/lib/visual/codegen.ts'
  );

  generatePawnCode = codegenModule.generatePawnCode;
  formatPawnLiteral = codegenModule.formatPawnLiteral;

  formatPawnFunctionSignature =
    codegenModule.formatPawnFunctionSignature;

  formatPawnVariableDeclaration =
    codegenModule.formatPawnVariableDeclaration;

  getPawnEventContract =
    codegenModule.getPawnEventContract;
});

after(async () => {
  if (vite) {
    await vite.close();
    vite = undefined;
  }
});

// ============================================================================
// SHARED RUST / TYPESCRIPT PAWN LITERAL PARITY
// ============================================================================

test(
  'matches shared Pawn literal parity fixture',
  () => {
    assert.equal(
      typeof formatPawnLiteral,
      'function',
      'TypeScript Codegen должен экспортировать formatPawnLiteral'
    );

    for (const sample of pawnLiteralFixture.valid) {
      const actual = formatPawnLiteral(
        sample.type,
        sample.raw
      );

      assert.equal(
        actual,
        sample.expected,
        `Некорректное форматирование ${sample.type}: ${JSON.stringify(sample.raw)}`
      );
    }

    for (const sample of pawnLiteralFixture.invalid) {
      assert.throws(
        () => formatPawnLiteral(
          sample.type,
          sample.raw
        ),
        undefined,
        `Некорректный ${sample.type} literal должен отклоняться: ${JSON.stringify(sample.raw)}`
      );
    }
  }
);

// ============================================================================
// SHARED RUST / TYPESCRIPT PAWN FUNCTION ABI PARITY
// ============================================================================

test(
  'matches shared Pawn function ABI fixture',
  () => {
    assert.equal(
      typeof formatPawnFunctionSignature,
      'function',
      'TypeScript Codegen должен экспортировать formatPawnFunctionSignature'
    );

    for (const sample of pawnFunctionAbiFixture.validFunctions) {
      const actual = abiFunctionSignature(sample);

      assert.equal(
        actual,
        sample.expected,
        `Function ABI mismatch: ${sample.name}`
      );
    }

    for (const sample of pawnFunctionAbiFixture.invalidFunctions) {
      assert.throws(
        () => abiFunctionSignature(sample),
        /Pawn Codegen/,
        `Некорректная Pawn Function ABI должна отклоняться: ${sample.name}`
      );
    }
  }
);

// ============================================================================
// SHARED RUST / TYPESCRIPT LOCAL VARIABLE ABI PARITY
// ============================================================================

test(
  'matches shared Pawn variable declaration fixture',
  () => {
    assert.equal(
      typeof formatPawnVariableDeclaration,
      'function',
      'TypeScript Codegen должен экспортировать formatPawnVariableDeclaration'
    );

    for (const sample of pawnFunctionAbiFixture.validVariables) {
      const actual = formatPawnVariableDeclaration({
        name: sample.name,
        type: sample.type,
        defaultValue: sample.defaultValue
      });

      assert.equal(
        actual,
        sample.expected,
        `Variable ABI mismatch: ${sample.name}`
      );
    }

    for (const sample of pawnFunctionAbiFixture.invalidVariables) {
      assert.throws(
        () => formatPawnVariableDeclaration({
          name: sample.name,
          type: sample.type,
          defaultValue: sample.defaultValue
        }),
        /Pawn Codegen/,
        `Некорректная Pawn Variable должна отклоняться: ${sample.name}`
      );
    }
  }
);

// ============================================================================
// SHARED RUST / TYPESCRIPT EVENT CALLBACK ABI PARITY
// ============================================================================

test(
  'matches shared SA-MP Event Callback ABI fixture',
  () => {
    assert.equal(
      typeof getPawnEventContract,
      'function',
      'TypeScript Codegen должен экспортировать getPawnEventContract'
    );

    assert.equal(
      pawnEventFixture.events.length,
      22,
      'Fixture должен содержать все 22 SA-MP callbacks'
    );

    for (const expected of pawnEventFixture.events) {
      const actual = getPawnEventContract(expected.kind);

      assert.ok(
        actual,
        `TypeScript не зарегистрировал Event ${expected.kind}`
      );

      assert.equal(
        actual.signature,
        expected.signature,
        `Event signature mismatch: ${expected.kind}`
      );

      assert.equal(
        actual.defaultReturn,
        expected.defaultReturn,
        `Event default return mismatch: ${expected.kind}`
      );

      assert.deepEqual(
        actual.parameters,
        expected.parameters,
        `Event parameters mismatch: ${expected.kind}`
      );
    }
  }
);

// ============================================================================
// PAWN FUNCTION ABI TEST HELPERS
// ============================================================================

function abiPins(pins, defaultDirection) {
  return pins.map((pin, index) => ({
    id: pin.id ?? `${defaultDirection}_${index}`,
    name: pin.name,
    type: pin.type,
    direction: pin.direction ?? defaultDirection
  }));
}

function abiFunctionSignature(sample) {
  return formatPawnFunctionSignature(
    sample.name,
    abiPins(sample.inputs, 'input'),
    abiPins(sample.outputs, 'output')
  );
}

// ============================================================================
// HELPERS
// ============================================================================

function makePin(id, name, type, direction) {
  return {
    id,
    name,
    type,
    direction
  };
}

function makeNode(
  id,
  kind,
  title,
  pins,
  extra = {}
) {
  return {
    id,
    kind,
    title,
    x: 0,
    y: 0,
    pins,
    pinValues: {},
    ...extra
  };
}

function makeConnection(
  id,
  fromNode,
  fromPin,
  toNode,
  toPin
) {
  return {
    id,
    fromNode,
    fromPin,
    toNode,
    toPin
  };
}

function makeEventInit() {
  return makeNode(
    'event_init',
    'event_init',
    'OnGameModeInit',
    [
      makePin(
        'event_then',
        'Then',
        'exec',
        'output'
      )
    ]
  );
}

// ============================================================================
// MAIN JSON -> PAWN INTEGRATION
// ============================================================================

test(
  'generates complete Pawn code from shared VisualProject JSON',
  () => {
    const project = JSON.parse(fixtureContent);

    const pawn = generatePawnCode(project);

    // ----------------------------------------------------------------------
    // HEADER
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /#include <a_samp>/
    );

    // ----------------------------------------------------------------------
    // GLOBAL VARIABLES
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /new score = 5;/
    );

    assert.match(
      pawn,
      /new welcome\[144\] = "Welcome to \\"Samp Engine\\"";/
    );

    // ----------------------------------------------------------------------
    // GET / SET VARIABLE
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /score = 12;/
    );

    // ----------------------------------------------------------------------
    // NATIVE SCALAR RETURN
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /new _ReturnValue_\d+;/
    );

    assert.match(
      pawn,
      /_ReturnValue_\d+ = SetPlayerScore\(0, score\);/
    );

    // ----------------------------------------------------------------------
    // NATIVE REF / OUT
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /new Float:_X_\d+;/
    );

    assert.match(
      pawn,
      /new Float:_Y_\d+;/
    );

    assert.match(
      pawn,
      /new Float:_Z_\d+;/
    );

    assert.match(
      pawn,
      /new _Success_\d+;/
    );

    assert.match(
      pawn,
      /_Success_\d+ = GetPlayerPos\(0, _X_\d+, _Y_\d+, _Z_\d+\);/
    );

    // ----------------------------------------------------------------------
    // USER FUNCTION
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /stock CalculateScore\(base, &bonus\)/
    );

    assert.match(
      pawn,
      /CalculateScore\(7, _bonus_\d+\)/
    );

    // ----------------------------------------------------------------------
    // BRANCH + MULTIPLE RETURN NODES
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /if \(true\)/
    );

    assert.match(
      pawn,
      /bonus = 1;/
    );

    assert.match(
      pawn,
      /return 10;/
    );

    assert.match(
      pawn,
      /else/
    );

    assert.match(
      pawn,
      /bonus = 2;/
    );

    assert.match(
      pawn,
      /return 20;/
    );

    // ----------------------------------------------------------------------
    // SEQUENCE: ALL FOUR OUTPUTS
    // ----------------------------------------------------------------------

    for (let index = 0; index < 4; index++) {
      assert.ok(
        pawn.includes(`print("Sequence output ${index}");`),
        `Sequence output ${index} должен попасть в Pawn`
      );
    }

    // ----------------------------------------------------------------------
    // FILE FOOTER
    // ----------------------------------------------------------------------

    assert.match(
      pawn,
      /main\(\) \{\}/
    );
  }
);

test(
  'recognizes Native Call Success pin case-insensitively',
  () => {
    const project = JSON.parse(fixtureContent);

    const nativeCall = project.eventGraph.nodes.find(
      (node) => node.id === 'native_get_pos'
    );

    assert.ok(nativeCall);

    const successPin = nativeCall.pins.find(
      (pin) =>
        pin.direction === 'output' &&
        pin.name === 'Success'
    );

    assert.ok(successPin);

    successPin.name = 'success';

    const pawn = generatePawnCode(project);

    assert.match(
      pawn,
      /new _success_\d+;/
    );

    assert.match(
      pawn,
      /_success_\d+ = GetPlayerPos\(0, _X_\d+, _Y_\d+, _Z_\d+\);/
    );
  }
);

test(
  'materializes MakeVector as Pawn array before Native Call',
  () => {
    const project = JSON.parse(fixtureContent);

    project.eventGraph.nodes.push(
      makeNode(
        'event_vector_init',
        'event_init',
        'OnGameModeInit',
        [
          makePin(
            'event_vector_then',
            'Then',
            'exec',
            'output'
          )
        ]
      ),

      makeNode(
        'make_vector_parity',
        'make_vector',
        'Make Vector',
        [
          makePin('vector_x', 'X', 'float', 'input'),
          makePin('vector_y', 'Y', 'float', 'input'),
          makePin('vector_z', 'Z', 'float', 'input'),
          makePin('vector_out', 'Vector', 'vector', 'output')
        ],
        {
          pinValues: {
            vector_x: '1',
            vector_y: '2',
            vector_z: '3'
          }
        }
      ),

      makeNode(
        'native_vector_consumer',
        'call',
        'ConsumeVector',
        [
          makePin('native_vector_in', 'In', 'exec', 'input'),
          makePin('native_vector_value', 'value', 'vector', 'input'),
          makePin('native_vector_then', 'Then', 'exec', 'output')
        ],
        {
          subtitle: 'native'
        }
      )
    );

    project.eventGraph.connections.push(
      makeConnection(
        'vector_event_to_native',
        'event_vector_init',
        'event_vector_then',
        'native_vector_consumer',
        'native_vector_in'
      ),

      makeConnection(
        'vector_data_to_native',
        'make_vector_parity',
        'vector_out',
        'native_vector_consumer',
        'native_vector_value'
      )
    );

    const pawn = generatePawnCode(project);

    assert.match(
      pawn,
      /new Float:_Vector_\d+\[3\];/
    );

    assert.match(
      pawn,
      /_Vector_\d+\[0\] = 1\.0;/
    );

    assert.match(
      pawn,
      /_Vector_\d+\[1\] = 2\.0;/
    );

    assert.match(
      pawn,
      /_Vector_\d+\[2\] = 3\.0;/
    );

    assert.match(
      pawn,
      /ConsumeVector\(_Vector_\d+\);/
    );
  }
);

test(
  'copies Vector ref/out values and passes array buffer to User Function',
  () => {
    const project = JSON.parse(fixtureContent);

    const fn = project.functions.find(
      (candidate) => candidate.id === 'fn_calculate_score'
    );

    assert.ok(fn);

    const bonusOutput = fn.outputs.find(
      (pin) => pin.name === 'bonus'
    );

    assert.ok(bonusOutput);

    bonusOutput.type = 'vector';

    for (const node of fn.nodes) {
      if (node.kind !== 'return') {
        continue;
      }

      const bonusInput = node.pins.find(
        (pin) =>
          pin.direction === 'input' &&
          pin.name === 'bonus'
      );

      assert.ok(bonusInput);

      bonusInput.type = 'vector';

      node.pinValues[bonusInput.id] =
        node.id === 'function_return_true'
          ? '1, 2, 3'
          : '4, 5, 6';
    }

    const call = project.eventGraph.nodes.find(
      (node) => node.functionId === fn.id
    );

    assert.ok(call);

    const callBonusOutput = call.pins.find(
      (pin) =>
        pin.direction === 'output' &&
        pin.name === 'bonus'
    );

    assert.ok(callBonusOutput);

    callBonusOutput.type = 'vector';

    const pawn = generatePawnCode(project);

    assert.match(
      pawn,
      /stock CalculateScore\(base, Float:bonus\[3\]\)/
    );

    assert.match(
      pawn,
      /new Float:_bonus_\d+\[3\];/
    );

    assert.match(
      pawn,
      /CalculateScore\(7, _bonus_\d+\);/
    );

    assert.match(
      pawn,
      /bonus\[0\] = 1\.0;/
    );

    assert.match(
      pawn,
      /bonus\[1\] = 2\.0;/
    );

    assert.match(
      pawn,
      /bonus\[2\] = 3\.0;/
    );

    assert.match(
      pawn,
      /bonus\[0\] = 4\.0;/
    );

    assert.match(
      pawn,
      /bonus\[1\] = 5\.0;/
    );

    assert.match(
      pawn,
      /bonus\[2\] = 6\.0;/
    );
  }
);

test(
  'generates fallback Return when only one Branch path returns',
  () => {
    const project = JSON.parse(fixtureContent);

    const fn = project.functions.find(
      (candidate) => candidate.id === 'fn_calculate_score'
    );

    assert.ok(fn);

    // Удаляем False -> Return.
    // True по-прежнему заканчивается Return.
    fn.connections = fn.connections.filter(
      (connection) =>
        connection.id !== 'function_branch_false_return'
    );

    const pawn = generatePawnCode(project);

    const start = pawn.indexOf(
      'stock CalculateScore'
    );

    assert.notEqual(start, -1);

    const end = pawn.indexOf('\n}', start);

    assert.notEqual(end, -1);

    const body = pawn.slice(start, end + 2);

    assert.match(
      body,
      /return 10;/
    );

    assert.match(
      body,
      /return 0;/
    );
  }
);

test(
  'rejects cyclic Execution Flow even in detached graph components',
  () => {
    const project = JSON.parse(fixtureContent);

    project.eventGraph.nodes.push(
      makeNode(
        'detached_exec_cycle',
        'sequence',
        'Sequence',
        [
          makePin('cycle_in', 'In', 'exec', 'input'),
          makePin('cycle_out', 'Then 0', 'exec', 'output')
        ]
      )
    );

    project.eventGraph.connections.push(
      makeConnection(
        'detached_exec_cycle_self',
        'detached_exec_cycle',
        'cycle_out',
        'detached_exec_cycle',
        'cycle_in'
      )
    );

    assert.throws(
      () => generatePawnCode(project),
      /циклический Execution Flow/
    );
  }
);

test(
  'rejects User Function Call with mismatched output ABI',
  () => {
    const project = JSON.parse(fixtureContent);

    const call = project.eventGraph.nodes.find(
      (node) => node.functionId === 'fn_calculate_score'
    );

    assert.ok(call);

    const bonusPin = call.pins.find(
      (pin) =>
        pin.direction === 'output' &&
        pin.name === 'bonus'
    );

    assert.ok(bonusPin);

    bonusPin.type = 'float';

    assert.throws(
      () => generatePawnCode(project),
      /FunctionCall.*Output ABI/
    );
  }
);

// ============================================================================
// RETURN AFTER NORMAL EXECUTION NODE
// ============================================================================

test(
  'does not lose Return connected after Print',
  () => {
    const project = JSON.parse(fixtureContent);

    project.functions.push({
      id: 'fn_return_after_print',
      name: 'ReturnAfterPrint',
      inputs: [],
      outputs: [
        makePin(
          'return_after_print_result',
          'result',
          'integer',
          'output'
        )
      ],
      nodes: [
        makeNode(
          'return_after_print_entry',
          'entry',
          'ReturnAfterPrint',
          [
            makePin(
              'return_after_print_entry_then',
              'Then',
              'exec',
              'output'
            )
          ]
        ),

        makeNode(
          'return_after_print_node',
          'print',
          'print',
          [
            makePin(
              'return_after_print_in',
              'In',
              'exec',
              'input'
            ),
            makePin(
              'return_after_print_text',
              'Text',
              'string',
              'input'
            ),
            makePin(
              'return_after_print_out',
              'Then',
              'exec',
              'output'
            )
          ],
          {
            pinValues: {
              return_after_print_text: 'Before return'
            }
          }
        ),

        makeNode(
          'return_after_print_return',
          'return',
          'Return',
          [
            makePin(
              'return_after_print_return_in',
              'In',
              'exec',
              'input'
            ),
            makePin(
              'return_after_print_return_value',
              'result',
              'integer',
              'input'
            )
          ],
          {
            pinValues: {
              return_after_print_return_value: '9'
            }
          }
        )
      ],
      connections: [
        makeConnection(
          'return_after_print_c1',
          'return_after_print_entry',
          'return_after_print_entry_then',
          'return_after_print_node',
          'return_after_print_in'
        ),
        makeConnection(
          'return_after_print_c2',
          'return_after_print_node',
          'return_after_print_out',
          'return_after_print_return',
          'return_after_print_return_in'
        )
      ],
      localVariables: []
    });

    const pawn = generatePawnCode(project);

    assert.match(
      pawn,
      /print\("Before return"\);/
    );

    assert.match(
      pawn,
      /return 9;/
    );

    const functionStart = pawn.indexOf(
      'stock ReturnAfterPrint()'
    );

    assert.notEqual(functionStart, -1);

    const functionEnd = pawn.indexOf('\n}', functionStart);

    assert.notEqual(
      functionEnd,
      -1,
      'Сгенерированная функция должна иметь закрывающую скобку'
    );

    const functionBody = pawn.slice(
      functionStart,
      functionEnd + 2
    );

    assert.ok(
      functionBody.indexOf('print("Before return");') <
      functionBody.indexOf('return 9;')
    );
  }
);

test(
  'generates both Return nodes after Print inside separate Branch paths',
  () => {
    const project = JSON.parse(fixtureContent);

    project.functions.push(
      {
        id: 'fn_branch_print_return',
        name: 'BranchPrintReturn',
        inputs: [],
        outputs: [
          makePin(
            'branch_print_result',
            'result',
            'integer',
            'output'
          )
        ],
        nodes: [
          makeNode(
            'branch_print_entry',
            'entry',
            'BranchPrintReturn',
            [
              makePin(
                'branch_print_entry_then',
                'Then',
                'exec',
                'output'
              )
            ]
          ),

          makeNode(
            'branch_print_branch',
            'branch',
            'Branch',
            [
              makePin('branch_print_in', 'In', 'exec', 'input'),
              makePin('branch_print_condition', 'Condition', 'boolean', 'input'),
              makePin('branch_print_true', 'True', 'exec', 'output'),
              makePin('branch_print_false', 'False', 'exec', 'output')
            ],
            {
              pinValues: {
                branch_print_condition: 'true'
              }
            }
          ),

          makeNode(
            'branch_print_true_node',
            'print',
            'print',
            [
              makePin('branch_print_true_in', 'In', 'exec', 'input'),
              makePin('branch_print_true_text', 'Text', 'string', 'input'),
              makePin('branch_print_true_out', 'Then', 'exec', 'output')
            ],
            {
              pinValues: {
                branch_print_true_text: 'True path'
              }
            }
          ),

          makeNode(
            'branch_print_true_return',
            'return',
            'Return',
            [
              makePin('branch_print_true_return_in', 'In', 'exec', 'input'),
              makePin('branch_print_true_value', 'result', 'integer', 'input')
            ],
            {
              pinValues: {
                branch_print_true_value: '1'
              }
            }
          ),

          makeNode(
            'branch_print_false_node',
            'print',
            'print',
            [
              makePin('branch_print_false_in', 'In', 'exec', 'input'),
              makePin('branch_print_false_text', 'Text', 'string', 'input'),
              makePin('branch_print_false_out', 'Then', 'exec', 'output')
            ],
            {
              pinValues: {
                branch_print_false_text: 'False path'
              }
            }
          ),

          makeNode(
            'branch_print_false_return',
            'return',
            'Return',
            [
              makePin('branch_print_false_return_in', 'In', 'exec', 'input'),
              makePin('branch_print_false_value', 'result', 'integer', 'input')
            ],
            {
              pinValues: {
                branch_print_false_value: '2'
              }
            }
          )
        ],
        connections: [
          makeConnection(
            'branch_print_c1',
            'branch_print_entry',
            'branch_print_entry_then',
            'branch_print_branch',
            'branch_print_in'
          ),
          makeConnection(
            'branch_print_c2',
            'branch_print_branch',
            'branch_print_true',
            'branch_print_true_node',
            'branch_print_true_in'
          ),
          makeConnection(
            'branch_print_c3',
            'branch_print_true_node',
            'branch_print_true_out',
            'branch_print_true_return',
            'branch_print_true_return_in'
          ),
          makeConnection(
            'branch_print_c4',
            'branch_print_branch',
            'branch_print_false',
            'branch_print_false_node',
            'branch_print_false_in'
          ),
          makeConnection(
            'branch_print_c5',
            'branch_print_false_node',
            'branch_print_false_out',
            'branch_print_false_return',
            'branch_print_false_return_in'
          )
        ],
        localVariables: []
      }
    );

    const pawn = generatePawnCode(project);

    const functionStart = pawn.indexOf(
      'stock BranchPrintReturn()'
    );

    assert.notEqual(functionStart, -1);

    const functionEnd = pawn.indexOf('\n}', functionStart);

    assert.notEqual(
      functionEnd,
      -1,
      'Сгенерированная функция должна иметь закрывающую скобку'
    );

    const functionBody = pawn.slice(
      functionStart,
      functionEnd + 2
    );

    assert.match(
      functionBody,
      /print\("True path"\);/
    );

    assert.match(
      functionBody,
      /print\("False path"\);/
    );

    assert.match(
      functionBody,
      /return 1;/
    );

    assert.match(
      functionBody,
      /return 2;/
    );

    assert.equal(
      (functionBody.match(/return [12];/g) ?? []).length,
      2,
      'Обе ветки должны содержать собственный Return'
    );
  }
);

// ============================================================================
// DATA FLOW CYCLE PROTECTION
// ============================================================================

test(
  'rejects cyclic Data Flow instead of recursing forever',
  () => {
    const event = makeEventInit();

    const call = makeNode(
      'native_echo',
      'call',
      'EchoValue',
      [
        makePin('echo_in', 'In', 'exec', 'input'),
        makePin('echo_value', 'value', 'integer', 'input'),
        makePin('echo_then', 'Then', 'exec', 'output')
      ],
      {
        subtitle: 'native'
      }
    );

    const addA = makeNode(
      'add_a',
      'add_int',
      'Integer +',
      [
        makePin('add_a_a', 'A', 'integer', 'input'),
        makePin('add_a_b', 'B', 'integer', 'input'),
        makePin('add_a_result', 'Result', 'integer', 'output')
      ]
    );

    const addB = makeNode(
      'add_b',
      'add_int',
      'Integer +',
      [
        makePin('add_b_a', 'A', 'integer', 'input'),
        makePin('add_b_b', 'B', 'integer', 'input'),
        makePin('add_b_result', 'Result', 'integer', 'output')
      ]
    );

    const project = {
      version: 1,
      name: 'Cyclic Data Flow',
      globals: [],
      functions: [],
      eventGraph: {
        nodes: [
          event,
          call,
          addA,
          addB
        ],
        connections: [
          makeConnection(
            'cycle_exec',
            'event_init',
            'event_then',
            'native_echo',
            'echo_in'
          ),
          makeConnection(
            'cycle_a_to_b',
            'add_a',
            'add_a_result',
            'add_b',
            'add_b_a'
          ),
          makeConnection(
            'cycle_b_to_a',
            'add_b',
            'add_b_result',
            'add_a',
            'add_a_a'
          ),
          makeConnection(
            'cycle_b_to_call',
            'add_b',
            'add_b_result',
            'native_echo',
            'echo_value'
          )
        ]
      }
    };

    assert.throws(
      () => generatePawnCode(project),
      /циклическая зависимость Data Flow/i
    );
  }
);

// ============================================================================
// UNSUPPORTED DELAY
// ============================================================================

test(
  'fails explicitly for Delay instead of generating immediate execution',
  () => {
    const project = JSON.parse(fixtureContent);

    project.eventGraph.nodes.push(
      makeNode(
        'unsupported_delay',
        'delay',
        'Delay',
        [
          makePin('delay_in', 'In', 'exec', 'input'),
          makePin('delay_duration', 'Duration', 'integer', 'input'),
          makePin('delay_completed', 'Completed', 'exec', 'output')
        ]
      )
    );

    assert.throws(
      () => generatePawnCode(project),
      /Delay node/i
    );
  }
);

// ============================================================================
// PAWN ABI
// ============================================================================

test(
  'rejects array return values from user functions',
  () => {
    const project = JSON.parse(fixtureContent);

    project.functions[0].outputs[0].type = 'string';

    assert.throws(
      () => generatePawnCode(project),
      /массивный или Execution тип/i
    );
  }
);

test(
  'rejects Event Node with incorrect callback parameter ABI',
  () => {
    const project = JSON.parse(fixtureContent);

    // Исходный integration fixture не содержит event_connect.
    // Создаём корректный callback и затем намеренно ломаем его ABI.
    project.eventGraph.nodes.push(
      makeNode(
        'event_connect_parity',
        'event_connect',
        'OnPlayerConnect',
        [
          makePin(
            'event_connect_then',
            'Then',
            'exec',
            'output'
          ),

          makePin(
            'event_connect_playerid',
            'playerid',
            'integer',
            'output'
          )
        ]
      )
    );

    const event = project.eventGraph.nodes.find(
      (node) => node.kind === 'event_connect'
    );

    assert.ok(event);

    const playerId = event.pins.find(
      (pin) =>
        pin.direction === 'output' &&
        pin.name === 'playerid'
    );

    assert.ok(playerId);

    playerId.type = 'float';

    assert.throws(
      () => generatePawnCode(project),
      /Event "event_connect".*Callback ABI/
    );
  }
);