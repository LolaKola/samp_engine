import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

import {
  after,
  before,
  test
} from 'node:test';

import { createServer } from 'vite';

let vite;
let generatePawnCode;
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

const pawnFunctionAbiFixture = JSON.parse(
  pawnFunctionAbiFixtureContent
);

before(async () => {
  vite = await createServer({
    configFile: false,
    root: process.cwd(),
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
      /new _ReturnValue_\d+ = SetPlayerScore\(0, score\);/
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
      /new _Success_\d+ = GetPlayerPos\(0, _X_\d+, _Y_\d+, _Z_\d+\);/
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

    project.functions = [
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
    ];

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
      /массивный тип/i
    );
  }
);