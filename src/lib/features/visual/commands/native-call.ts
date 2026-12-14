import type { GraphNode, Pin, PinType } from '../domain/contracts';
import {
  makeDataPin,
  makeExecPin,
  uid
} from '../domain/types';
import { updateActiveGraph } from './graph-context';
import { selectNodes } from './selection';

export function addNativeCall(
  name: string,
  returnType: string,
  params: {
    name: string;
    type_hint: string;
    is_ref?: boolean;
    is_const?: boolean;
    is_variadic?: boolean;
  }[],
  x: number,
  y: number,
  callKind: 'native' | 'function' = 'native'
): void {
  // Преобразуем Pawn-типы в Blueprint Data Pin.
  const mapType = (hint: string): PinType => {
    if (hint === 'float') return 'float';
    if (hint === 'boolean') return 'boolean';
    if (hint === 'string') return 'string';
    if (hint === 'vector') return 'vector';
    if (hint === 'vector2d') return 'vector2d';

    return 'integer';
  };

  // Variadic параметры пока не имеют отдельного Data Pin.
  const usableParams = params.filter(
    (parameter) =>
      parameter.type_hint !== 'varargs' &&
      !parameter.is_variadic
  );

  // Обычные входные значения.
  const inputParams = usableParams.filter(
    (parameter) => !parameter.is_ref
  );

  // Параметры, которые возвращаются через ссылку.
  const outputParams = usableParams.filter(
    (parameter) => parameter.is_ref
  );

  const inputPins: Pin[] = inputParams.map((parameter) =>
    makeDataPin(
      'input',
      mapType(parameter.type_hint),
      parameter.name
    )
  );

  const outputReferencePins: Pin[] = outputParams.map((parameter) =>
    makeDataPin(
      'output',
      mapType(parameter.type_hint),
      parameter.name
    )
  );

  const resultType = mapType(returnType || 'integer');

  // Native с ref/out-параметрами использует Success,
  // если возвращаемое значение integer.
  const resultPinName =
    callKind === 'native' &&
    outputReferencePins.length > 0 &&
    resultType === 'integer'
      ? 'Success'
      : 'ReturnValue';

  const returnPin = makeDataPin(
    'output',
    resultType,
    resultPinName
  );

  // Порядок выходов зависит от вида Pawn-вызова.
  const outputPins =
    callKind === 'native'
      ? [
          ...outputReferencePins,
          returnPin
        ]
      : [
          returnPin,
          ...outputReferencePins
        ];

  const pins: Pin[] = [
    makeExecPin('input', 'In'),

    ...inputPins,

    makeExecPin('output', 'Then'),

    ...outputPins
  ];

  const node: GraphNode = {
    id: uid('node'),

    kind: 'call',

    title: name,

    // Codegen различает Native и обычный вызов функции.
    subtitle: callKind,

    x,
    y,

    pins,

    pinValues: {}
  };

  updateActiveGraph((nodes, connections) => ({
    nodes: [
      ...nodes,
      node
    ],
    connections
  }));

  selectNodes(new Set([node.id]));
}
