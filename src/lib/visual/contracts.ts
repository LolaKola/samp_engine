export type PinType =
  | 'exec'
  | 'boolean'
  | 'integer'
  | 'float'
  | 'string'
  | 'vector'
  | 'vector2d';

export type PinDirection = 'input' | 'output';

export interface Pin {
  id: string;
  name: string;
  type: PinType;
  direction: PinDirection;
}

export interface GraphNode {
  id: string;
  kind: string;
  title: string;
  subtitle?: string;

  x: number;
  y: number;

  pins: Pin[];

  varId?: string;
  functionId?: string;

  pinValues?: Record<string, string>;
}

export interface Connection {
  id: string;
  fromNode: string;
  fromPin: string;
  toNode: string;
  toPin: string;
}

export interface GraphVariable {
  id: string;
  name: string;
  type: PinType;
  scope: 'global' | 'local';
  functionId?: string;
  defaultValue?: string;
}

export interface GraphFunction {
  id: string;
  name: string;

  inputs: Pin[];
  outputs: Pin[];

  nodes: GraphNode[];
  connections: Connection[];

  localVariables: GraphVariable[];
}

export interface VisualProject {
  version: 1;
  name: string;
  globals: GraphVariable[];

  eventGraph: {
    nodes: GraphNode[];
    connections: Connection[];
  };

  functions: GraphFunction[];
}