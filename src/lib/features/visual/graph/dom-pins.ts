/**
 * DOM-доступ к HTML-пинам Blueprint Node.
 * Поиск производится по устойчивой паре Node ID + Pin ID.
 */
export function findPinElement(
  root:ParentNode,
  nodeId:string,
  pinId:string
):HTMLElement|null {
  const elements=root.querySelectorAll<HTMLElement>('[data-pin]');

  for(const element of elements){
    if(element.dataset.pin!==pinId) continue;
    const owner=element.closest<HTMLElement>('[data-node-id]');
    if(owner?.dataset.nodeId===nodeId) return element;
  }

  return null;
}
