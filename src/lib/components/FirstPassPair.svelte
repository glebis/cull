<script lang="ts">
 import {onMount,untrack} from 'svelte';
 import {convertFileSrc} from '@tauri-apps/api/core';
 import {isRawFormat,getImageFileBytes,type ImageWithFile} from '$lib/api';
 import {safeAssetPreviewPath} from '$lib/view-utils';
 import {zoom,type Frame,type Transform} from '$lib/first-pass';
 let {pair,assets}:{pair:Frame[];assets:Map<string,ImageWithFile>}=$props();
 const key=untrack(()=>'cull.first-pass.pair.v1.'+JSON.stringify(pair.map(f=>f.id)));
 type PairState={linked:boolean;active:number;views:Transform[]};
 const initial=():PairState=>({linked:true,active:0,views:[0,1].map(()=>({x:0,y:0,s:0}))});
 function load(){
   try{
     const v=JSON.parse(localStorage.getItem(key)??'null');
     if(v&&typeof v.linked==='boolean'&&[0,1].includes(v.active)&&v.views?.length===2&&v.views.every((t:Transform)=>[t.x,t.y,t.s].every(Number.isFinite)&&t.s>=0&&t.s<=4))return v as PairState;
   }catch{}
   return initial();
 }
 let pairView=$state(load());
 let sources=$state<string[]>(['','']);
 let errors=$state<string[]>(['','']);
 let storage=$state('');
 let sizes=$state([{w:0,h:0},{w:0,h:0}]);
 let boxes:HTMLDivElement[]=[];
 let drag:{id:number;x:number;y:number;i:number}|null=null;
 function persist(){
    try{localStorage.setItem(key,JSON.stringify(pairView));storage=''}catch{storage='Pair view could not be saved.'}
 }
 function targets(i:number){return pairView.linked?[0,1]:[i]}
 function fitScale(i:number){
    const {w,h}=sizes[i],b=boxes[i];
    return w&&h&&b?Math.min(b.clientWidth/w,b.clientHeight/h,1):1;
 }
 function scale(i:number){return pairView.views[i].s||fitScale(i)}
 function fit(){
    for(const i of targets(pairView.active))pairView.views[i]={x:0,y:0,s:0};
    persist();
 }
 function pan(i:number,dx:number,dy:number){
    if(!pairView.views[i].s)return;
    const indexes=targets(i);
    for(const axis of ['x','y'] as const){
       let lo=-Infinity,hi=Infinity;
       for(const j of indexes){
          const size=axis==='x'?sizes[j].w:sizes[j].h;
          const extent=axis==='x'?boxes[j].clientWidth:boxes[j].clientHeight;
          const limit=Math.max(0,(size*scale(j)-extent)/2);
          lo=Math.max(lo,-limit-pairView.views[j][axis]);hi=Math.min(hi,limit-pairView.views[j][axis]);
       }
       const amount=lo>hi?(lo+hi)/2:Math.min(hi,Math.max(lo,axis==='x'?dx:dy));
       for(const j of indexes)pairView.views[j][axis]+=amount;
    }
    persist();
 }
 function magnify(i:number,factor:number,x=0,y=0,center=false){
   if(sizes.some(t=>!t.w))return;
   pairView.active=i;
   const indexes=targets(i);
   const ratio=Math.max(...indexes.map(j=>fitScale(j)/scale(j)),Math.min(factor,...indexes.map(j=>4/scale(j))));
   for(const j of indexes){
     const t=zoom({...pairView.views[j],s:scale(j)},ratio,x,y);
     if(center){t.x-=x;t.y-=y}
     pairView.views[j]=t;
   }
   pan(i,0,0);
 }
 function offset(i:number,e:{clientX:number;clientY:number}){
   const b=boxes[i].getBoundingClientRect();
   return [e.clientX-b.left-b.width/2,e.clientY-b.top-b.height/2] as const;
 }
 let tap:{time:number;x:number;y:number;i:number}|null=null;
 let lastTouch=-Infinity;
 function toggleZoom(i:number,e:MouseEvent){
    pairView.active=i;
    if(pairView.views[i].s)fit();
    else magnify(i,1/scale(i),...offset(i,e),true);
 }
 function endPointer(i:number,e:PointerEvent){
    if(drag?.id!==e.pointerId)return;
    drag=null;
    if(e.pointerType!=='touch')return;
    lastTouch=e.timeStamp;
    if(tap&&tap.i===i&&lastTouch-tap.time<350&&Math.hypot(e.clientX-tap.x,e.clientY-tap.y)<20){
       tap=null;
       toggleZoom(i,e);
    }else tap={time:lastTouch,x:e.clientX,y:e.clientY,i};
 }
 function wheel(e:WheelEvent,i:number){
   e.preventDefault();pairView.active=i;
   if(e.ctrlKey)magnify(i,Math.exp(-e.deltaY/100),...offset(i,e));
   else pan(i,-e.deltaX,-e.deltaY);
 }
 function keydown(e:KeyboardEvent){
   const delta=({ArrowUp:[0,16],ArrowDown:[0,-16],ArrowLeft:[16,0],ArrowRight:[-16,0]} as Record<string,number[]>)[e.key];
   if(delta){e.preventDefault();pan(pairView.active,delta[0],delta[1])}
 }
 onMount(()=>{
   let stopped=false;
   const urls:string[]=[];
   const cleanup: Array<()=>void>=[];
   pair.forEach(async(f,i)=>{
      const box=boxes[i];
      let previous=1;
      const gesture=(e:Event)=>{
        e.preventDefault();
        const g=e as MouseEvent & {scale:number};
        if(e.type==='gesturestart')previous=1;
        if(g.scale>0){magnify(i,g.scale/previous,...offset(i,g));previous=g.scale}
      };
      for(const type of ['gesturestart','gesturechange']){
        box.addEventListener(type,gesture,{passive:false});
        cleanup.push(()=>box.removeEventListener(type,gesture));
      }
      const item=assets.get(f.id)!;
      try{
        if(isRawFormat(item.image.format))throw Error();
        const data=await getImageFileBytes(f.id);
        if(stopped)return;
        const url=URL.createObjectURL(new Blob([new Uint8Array(data.bytes)],{type:data.mime_type}));
        urls.push(url);sources[i]=url;
      }catch{
        const path=safeAssetPreviewPath(item);
        if(!stopped){sources[i]=path?convertFileSrc(path):'';errors[i]=path?'Preview resolution':'Unavailable'}
      }
   });
   return ()=>{stopped=true;cleanup.forEach(fn=>fn());urls.forEach(url=>URL.revokeObjectURL(url))}
 });
</script>
<svelte:window onkeydown={keydown}/>
<div class="tools">
 <button onclick={fit}>Fit</button>
 <button onclick={()=>magnify(pairView.active,1/scale(pairView.active))}>100%</button>
 <button onclick={()=>{pairView.linked=!pairView.linked;persist()}}>{pairView.linked?'Unlink':'Relink'}</button>
 <button onclick={()=>{pairView=initial();persist()}}>Reset pair</button>
 <span>{storage||(pairView.linked?'Linked · Double-click a detail or pinch to zoom':'Independent · Align, then relink')}</span>
</div>
<div class="pair">
 {#each pair as frame,i}
 {@const t=pairView.views[i]}
 <figure>
  <div class="pane" role="application" aria-label={'Inspect '+frame.id} bind:this={boxes[i]} class:active={!pairView.linked&&pairView.active===i}
   onpointerdown={e=>{if(e.button!==0||e.ctrlKey||!e.isPrimary)return;pairView.active=i;persist();drag={id:e.pointerId,x:e.clientX,y:e.clientY,i};e.currentTarget.setPointerCapture(e.pointerId)}}
   onpointermove={e=>{if(drag?.id===e.pointerId){pan(i,e.clientX-drag.x,e.clientY-drag.y);drag.x=e.clientX;drag.y=e.clientY}}}
   onpointerup={e=>endPointer(i,e)} onpointercancel={()=>{drag=null;tap=null}}
   ondblclick={e=>{if(e.timeStamp-lastTouch>450)toggleZoom(i,e)}}
   onwheel={e=>wheel(e,i)}>
   {#if sources[i]}
    <img alt={assets.get(frame.id)?.path.split('/').pop()} draggable="false" src={sources[i]}
     onload={e=>{sizes[i]={w:(e.currentTarget as HTMLImageElement).naturalWidth,h:(e.currentTarget as HTMLImageElement).naturalHeight}}}
     onerror={()=>errors[i]='Image unavailable'}
     style:transform={'translate(-50%, -50%) translate('+t.x+'px,'+t.y+'px) scale('+scale(i)+')'} />
   {/if}
  </div>
  <figcaption>{i===0?frame.warning:'Sharpest'} · {assets.get(frame.id)?.path.split('/').pop()} · {t.s?Math.round(t.s*100)+'%':'Fit'} {errors[i]}<br/><small>Focus {frame.focus?.toFixed(1)} · Clipped {Math.round((frame.clipping??0)*100)}%</small></figcaption>
 </figure>
 {/each}
</div>
<style>
 .tools{display:flex;align-items:center;gap:8px;flex-wrap:wrap;color:var(--text-secondary)}
 .pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;margin:12px 0}
 figure{margin:0;min-width:0}
 .pane{height:clamp(180px,42vh,620px);position:relative;overflow:hidden;background:var(--bg);cursor:grab;touch-action:none}
 .active{outline:2px solid var(--blue)}
 img{position:absolute;top:50%;left:50%;max-width:none;max-height:none;pointer-events:none}
 figcaption{margin:8px 0;color:var(--orange);overflow-wrap:anywhere}
 figure+figure figcaption{color:var(--green)}
</style>
