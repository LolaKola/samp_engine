/**
 * UI-семантика Blueprint Node.
 * Категории и цвета не входят в VisualProject или Compiler IR.
 */
export interface NodePresentation {
  category:string;
  accentColor:string;
  isGet:boolean;
  isSet:boolean;
  isPure:boolean;
  isStructNode:boolean;
  canAddMathInput:boolean;
  isEvent:boolean;
  isFunctionNode:boolean;
}

export function getNodeCategory(kind:string):string {
  if(kind.startsWith('event_')) return 'EVENT';
  if(kind==='entry') return 'FUNCTION ENTRY';
  if(kind==='return') return 'FUNCTION RETURN';
  if(kind==='call') return 'FUNCTION';
  if(kind==='var_get'||kind==='var_set') return 'VARIABLE';
  if(kind==='format_string'||kind==='append_string') return 'STRING';
  if(kind==='branch'||kind==='sequence'||kind==='delay') return 'FLOW CONTROL';

  if(/add_|sub_|mul_|div_|eq_|neq_|lt_|lte_|gt_|gte_|make_|break_|and_|or_|not_|to_float|to_integer/.test(kind)){
    return 'MATH';
  }

  if(kind==='native_call'||kind.startsWith('native_')) return 'NATIVE';
  if(kind==='print'||kind==='send_message'||kind.startsWith('set_')||kind.startsWith('get_')){
    return 'SA-MP API';
  }
  return 'SAMP ENGINE';
}

export function getNodeAccentColor(kind:string):string {
  if(kind.startsWith('make_')||kind.startsWith('break_')) return '#317fc1';
  if(kind==='and_bool'||kind==='or_bool'||kind==='not_bool') return '#8874b8';
  if(kind.startsWith('event')) return '#a33a3a';
  if(kind==='entry') return '#3d7a4a';
  if(kind==='return') return '#7a3d3d';
  if(kind==='var_get'||kind==='var_set') return '#6b4a8a';
  if(kind==='format_string'||kind==='append_string') return '#4f7ca8';
  if(kind==='branch'||kind==='sequence'||kind==='delay') return '#5a5a6e';
  if(kind==='call') return '#3d5a8a';
  if(/add|sub|mul|div|eq|neq|lt|gt|break|make/.test(kind)) return '#2a7b70';
  return '#3d5f8a';
}

export function getNodePresentation(kind:string):NodePresentation {
  const isGet=kind==='var_get';
  const isSet=kind==='var_set';
  const isStructNode=kind.startsWith('make_')||kind.startsWith('break_');

  return {
    category:getNodeCategory(kind),
    accentColor:getNodeAccentColor(kind),
    isGet,
    isSet,
    isPure:
      isGet||
      /add|sub|mul|div|eq|neq|lt|lte|gt|gte|break_|make_|get_name|and_|or_|not_|to_float|to_integer/.test(kind)||
      kind==='format_string'||kind==='append_string',
    isStructNode,
    canAddMathInput:
      /^(add|sub|mul|div|eq|neq|lt|lte|gt|gte)_(int|float)$/.test(kind)||
      kind==='and_bool'||
      kind==='or_bool'||
      kind==='append_string',
    isEvent:kind.startsWith('event_'),
    isFunctionNode:kind==='entry'||kind==='return'||kind==='call'
  };
}
