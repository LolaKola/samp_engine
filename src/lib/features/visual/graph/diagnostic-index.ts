/**
 * Индексирует Rust Compiler diagnostics по Node ID текущего графа.
 */
export interface GraphNodeDiagnosticLike {
  graph_id?:string;
  node_id?:string;
}

export function indexDiagnosticsByNode<T extends GraphNodeDiagnosticLike>(
  diagnostics:readonly T[],
  graphId:string
):Map<string,T[]> {
  const result=new Map<string,T[]>();

  for(const diagnostic of diagnostics){
    if(diagnostic.graph_id!==graphId||!diagnostic.node_id) continue;
    const current=result.get(diagnostic.node_id)??[];
    current.push(diagnostic);
    result.set(diagnostic.node_id,current);
  }

  return result;
}
