import type { WirePoint } from './geometry';

export type WireRoutingStyle='bezier'|'manhattan'|'subway';
export interface WireRoutingSettings {
  style:WireRoutingStyle;
  cornerRadius:number;
  leadLength:number;
}

/** Создаёт SVG Path для последовательности точек со скруглением углов. */
export function roundedPolyline(points:readonly WirePoint[],radius:number):string {
  if(points.length<2) return '';

  const compact=points.filter((point,index)=>{
    if(index===0) return true;
    const previous=points[index-1];
    return Math.hypot(point.x-previous.x,point.y-previous.y)>0.001;
  });

  if(compact.length<2) {
    return compact.length===1 ? `M ${compact[0].x} ${compact[0].y}` : '';
  }

  let path=`M ${compact[0].x} ${compact[0].y}`;

  for(let index=1;index<compact.length-1;index++){
    const previous=compact[index-1];
    const current=compact[index];
    const next=compact[index+1];

    const incomingLength=Math.hypot(current.x-previous.x,current.y-previous.y);
    const outgoingLength=Math.hypot(next.x-current.x,next.y-current.y);

    if(incomingLength<0.001||outgoingLength<0.001){
      path+=` L ${current.x} ${current.y}`;
      continue;
    }

    const corner=Math.min(radius,incomingLength/2,outgoingLength/2);
    if(corner<=0.001){
      path+=` L ${current.x} ${current.y}`;
      continue;
    }

    const incomingX=(current.x-previous.x)/incomingLength;
    const incomingY=(current.y-previous.y)/incomingLength;
    const outgoingX=(next.x-current.x)/outgoingLength;
    const outgoingY=(next.y-current.y)/outgoingLength;

    const before={
      x:current.x-incomingX*corner,
      y:current.y-incomingY*corner
    };
    const after={
      x:current.x+outgoingX*corner,
      y:current.y+outgoingY*corner
    };

    path+=` L ${before.x} ${before.y} Q ${current.x} ${current.y} ${after.x} ${after.y}`;
  }

  const last=compact[compact.length-1];
  path+=` L ${last.x} ${last.y}`;
  return path;
}

/**
 * Строит Bezier, Manhattan или Subway маршрут в world-space.
 * Модуль не зависит от DOM, Svelte stores и глобальных настроек.
 */
export function buildWirePath(
  start:WirePoint,
  end:WirePoint,
  settings:WireRoutingSettings,
  cameraZoom:number
):string {
  const zoom=Math.max(cameraZoom,0.25);
  const lead=settings.leadLength/zoom;
  const deltaX=end.x-start.x;
  const deltaY=end.y-start.y;
  const directionX=deltaX>=0?1:-1;

  if(settings.style==='bezier'){
    const control=Math.max(lead,Math.abs(deltaX)*0.45);
    const controlStartX=start.x+directionX*control;
    const controlEndX=end.x-directionX*control;

    return [
      `M ${start.x} ${start.y}`,
      `C ${controlStartX} ${start.y}`,
      `${controlEndX} ${end.y}`,
      `${end.x} ${end.y}`
    ].join(' ');
  }

  if(settings.style==='manhattan'){
    const leadDistance=Math.min(lead,Math.abs(deltaX)*0.45);
    const sourceLeadX=start.x+directionX*leadDistance;
    const targetLeadX=end.x-directionX*leadDistance;
    const middleX=(sourceLeadX+targetLeadX)/2;
    const points:WirePoint[]=[
      start,
      {x:sourceLeadX,y:start.y},
      {x:middleX,y:start.y},
      {x:middleX,y:end.y},
      {x:targetLeadX,y:end.y},
      end
    ];
    return roundedPolyline(points,settings.cornerRadius/zoom);
  }

  const directionY=deltaY>=0?1:-1;
  const diagonal=Math.min(lead,Math.abs(deltaX)/3,Math.abs(deltaY)/2);
  const sourceDiagonal={
    x:start.x+directionX*diagonal,
    y:start.y+directionY*diagonal
  };
  const targetDiagonal={
    x:end.x-directionX*diagonal,
    y:end.y-directionY*diagonal
  };
  const middleX=(sourceDiagonal.x+targetDiagonal.x)/2;
  const points:WirePoint[]=[
    start,
    sourceDiagonal,
    {x:middleX,y:sourceDiagonal.y},
    {x:middleX,y:targetDiagonal.y},
    targetDiagonal,
    end
  ];
  return roundedPolyline(points,settings.cornerRadius/zoom);
}
