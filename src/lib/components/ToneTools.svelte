<script lang="ts">
 import './develop-range.css';
 import EditBlock from './EditBlock.svelte';
 import type {Snippet} from 'svelte';
 import {fields,flat,knots,interpolate,type Point} from '../adjustments';
 import {identity,toneName,tonePresets,type Recipe} from '../develop';
 import type {levels} from '../levels';
 let {recipe=$bindable(),histogram,commit,pick,armed,raf,allowLook,busy,clearLook,clearFilm,clearLut,lookPanel,rawPanel,filmPanel,lutPanel}:{
   raf:boolean,allowLook:boolean,busy:boolean,clearLook:()=>void,clearFilm:()=>void,clearLut:()=>void,
   lookPanel:Snippet,rawPanel:Snippet,filmPanel:Snippet,lutPanel:Snippet,
   recipe:Recipe,histogram:ReturnType<typeof levels>|null,commit:()=>void,pick:()=>void,armed:boolean
 }=$props();
 const names=['RGB','Red','Green','Blue','Luma'],colors=['#f1f3f5','#ff9292','#81daad','#93bcff','#e1cf9e'];
 const groups=[['White balance',0,2],['Exposure',2,6],['High dynamic range',6,10]] as const;
 let a=$derived(recipe.adjust),lc=$state(0),cc=$state(0),index=$state(0);
 let lev=$derived(a.levels[lc]), custom=$derived(a.points[cc]), pts=$derived(custom??knots(recipe.curves,cc));
 let ix=$derived(Math.min(index,pts.length-1));
 let curveName=$derived(a.points[0]?'Custom':toneName(recipe.curves[0]));
 let path=$derived(Array.from({length:256},(_,x)=>x+','+(255-interpolate(pts,x,!!custom))).join(' '));
 let shot=$derived(a.basic[0]===5500&&a.basic[1]===0);
 function number(el:HTMLInputElement,v:number){
    const n=el.valueAsNumber;
    if(!Number.isFinite(n))return el.value=String(v),v;
    const value=Math.min(+el.max,Math.max(+el.min,Math.round(n/(+el.step||1))*(+el.step||1)));
    el.value=String(+value.toFixed(2));return +value.toFixed(2);
 }
 function reset(lo:number,hi:number){for(let i=lo;i<hi;i++)a.basic[i]=fields[i][4];commit()}
 function setLevel(i:number,n:number){
    const min=[0,-2,lev[0]+1,0,lev[3]],max=[lev[2]-1,2,255,lev[4],255];
    lev[i]=Math.max(min[i],Math.min(max[i],i===1?Math.round(n*100)/100:Math.round(n)));
 }
 let moving=-1;
 function levelDrag(e:PointerEvent){
    const el=e.currentTarget as HTMLElement,b=el.getBoundingClientRect();
    const x=255*(e.clientX-b.left)/b.width;
    if(e.type==='pointerdown'){
        if(e.button||e.ctrlKey||!e.isPrimary)return;
        el.setPointerCapture(e.pointerId);
        const mid=lev[0]+(lev[2]-lev[0])*.5**(2**lev[1]);
        const ids=e.clientY<b.top+b.height/2?[3,4]:[0,1,2];
        moving=ids.reduce((i,j)=>Math.abs(x-(j===1?mid:lev[j]))<Math.abs(x-(i===1?mid:lev[i]))?j:i);
    }
    if(moving<0||!el.hasPointerCapture(e.pointerId))return;
    setLevel(moving,moving===1?Math.log2(-Math.log2(Math.max(.001,Math.min(.999,(x-lev[0])/(lev[2]-lev[0]))))):x);
 }
 function changePoint(i:number,x:number,y:number){
    const p:Point[]=pts.map(([u,v])=>[u,v]);
    p[i]=[i===0?0:i===p.length-1?255:Math.max(p[i-1][0]+1,Math.min(p[i+1][0]-1,Math.round(x))),Math.max(0,Math.min(255,Math.round(y)))];
    if(p[i][0]!==pts[i][0]||p[i][1]!==pts[i][1])a.points[cc]=p;
 }
 let drag=-1;
 function curveDrag(e:PointerEvent){
    const el=e.currentTarget as HTMLElement,b=el.getBoundingClientRect();
    const x=Math.round(255*(e.clientX-b.left)/b.width),y=Math.round(255*(b.bottom-e.clientY)/b.height);
    if(e.type==='pointerdown'){
        if(e.button||e.ctrlKey||!e.isPrimary)return;
        let i=pts.findIndex(([u,v])=>Math.hypot((u-x)*b.width/255,(v-y)*b.height/255)<10);
        if(i<0){
            if(pts.length>=32||x<=0||x>=255||pts.some(p=>p[0]===x))return;
            i=pts.findIndex(p=>p[0]>x);
            const next=pts.slice();next.splice(i,0,[x,Math.min(255,Math.max(0,y))]);a.points[cc]=next;
        }
        index=drag=i;el.setPointerCapture(e.pointerId);return;
    }
    if(drag>=0&&el.hasPointerCapture(e.pointerId))changePoint(drag,x,y);
 }
 const layoutKey='develop.panelOrder.v1';
 const all=['Fuji look',...groups.map(g=>g[0]),'Levels','Curves','Vignetting','Custom LUT','RAW settings','Film negative'];
 function loadOrder(){
   try{
     const list=JSON.parse(localStorage.getItem(layoutKey)??'[]');
     if(Array.isArray(list))return [...new Set<string>([...list.filter(k=>all.includes(k)),...all])];
   }catch{/* Layout preferences are optional */}
   return [...all];
 }
 let order=$state(loadOrder());
 let visible=$derived(order.filter(k=>k==='Fuji look'?raf&&allowLook:k==='RAW settings'||k==='Film negative'?raf:true));
 function move(name:string,delta:number){
   const target=visible[visible.indexOf(name)+delta];
   if(!target)return;
   const next=order.slice();
   next.splice(order.indexOf(name),1);
   next.splice(order.indexOf(target),0,name);
   order=next;
   try{localStorage.setItem(layoutKey,JSON.stringify(next))}catch{/* Keep the in-session order */}
 }
 function resetCurves(){
   a.points=Array(5).fill(null);recipe.curves=Array.from({length:4},identity);index=0;commit()
 }
</script>

 {#snippet field(i:number,title:string)}
  <label>{title}<input type="number" aria-label={names[lc]+' '+title} min={i===1?-2:0} max={i===1?2:255} step={i===1?.01:1} value={lev[i]}
   onchange={e=>{setLevel(i,number(e.currentTarget,lev[i]));e.currentTarget.value=String(lev[i]);commit()}}/></label>
 {/snippet}
{#snippet hist(c:number)}
 {#if histogram}
  <svg viewBox="0 0 255 100" preserveAspectRatio="none" role="img" aria-label={names[c]+' preview histogram'}>
   {#each histogram.paths as d,i}
    {#if c===0||c===4||c===i+1}<path {d} stroke={colors[i+1]} fill={colors[i+1]} fill-opacity=".26" vector-effect="non-scaling-stroke"/>{/if}
   {/each}
  </svg>
 {/if}
{/snippet}
{#each visible as name (name)}
 {@const g=groups.findIndex(row=>row[0]===name)}
 {#if g>=0}
  {@const [,lo,hi]=groups[g]}
  <EditBlock {name} {move} initial={g===1} changed={a.basic.slice(lo,hi).some((n,i)=>n!==fields[lo+i][4])}
    reset={()=>{if(!g&&armed)pick();reset(lo,hi)}}>
  {#if !g}
   <div class="row"><select aria-label="White balance mode" value={shot?'shot':a.basic[1]===0&&[3200,5200,6500,7500].includes(a.basic[0])?String(a.basic[0]):'custom'} onchange={e=>{
    const v=e.currentTarget.value;if(v==='custom')return;
    a.basic[0]=+v||5500;a.basic[1]=0;commit();
   }}>
    <option value="shot">As rendered</option><option value="3200">Tungsten</option><option value="5200">Daylight</option><option value="6500">Cloudy</option><option value="7500">Shade</option>
    <option value="custom" disabled>Custom</option>
   </select><button aria-pressed={armed} onclick={pick}>{armed?'Cancel':'Pick neutral'}</button></div>
   <small>{armed?'Click a neutral midtone · Esc cancels':'Relative to render · 5500 K neutral'}</small>
  {/if}
  {#each fields.slice(lo,hi) as [title,min,max,step,initial],j}
   {@const i=j+lo}
   <label class="slider"><span>{title}</span>
    <input class="develop-range" type="range" aria-label={title} class:temp={i===0} class:tint={i===1}
     aria-valuetext={i===0?a.basic[i]+' K':i===2?a.basic[i]+' EV':undefined} {min} {max} {step} value={a.basic[i]}
     ondblclick={()=>{a.basic[i]=initial;commit()}} oninput={e=>{a.basic[i]=e.currentTarget.valueAsNumber;commit()}}/>
    <input type="number" aria-label={title+' value'} {min} {max} {step} value={a.basic[i]} onchange={e=>{a.basic[i]=number(e.currentTarget,a.basic[i]);commit()}}/>
   </label>
  {/each}
  </EditBlock>
 {:else if name==='Levels'}
 <EditBlock {name} {move} initial caption={names[lc]+' preview'} changed={a.levels.some(row=>row.join()!==flat().join())}
    reset={()=>{a.levels=Array.from({length:4},flat);commit()}}>
 <div class="tabs">{#each names.slice(0,4) as ch,i}<button aria-pressed={lc===i} onclick={()=>lc=i}>{ch}</button>{/each}</div>

 <div class="ends">{@render field(3,'Out black')}{@render field(4,'Out white')}</div>
 <div class="plot levels" role="group" aria-label="Output above, input below" onpointerdown={levelDrag} onpointermove={levelDrag} onlostpointercapture={()=>{moving=-1;commit()}}>
  {@render hist(lc)}
  {#each lev as v,i}
   <i class:upper={i>=3} style:left={(i===1?lev[0]+(lev[2]-lev[0])*.5**(2**v):v)/255*100+'%'} style:background={['#101214','#999','#fff','#101214','#fff'][i]}></i>
  {/each}
 </div>
 <div class="ends">{@render field(0,'Black')}{@render field(1,'Midtone')}{@render field(2,'White')}</div>
 <div class="ends"><small>{histogram?.low[lc]??0} at 0 · {histogram?.high[lc]??0} at 255</small></div>
 </EditBlock>
 {:else if name==='Curves'}
 <EditBlock {name} {move} initial changed={a.points.some(Boolean)||recipe.curves.some(row=>toneName(row)!=='Linear')} reset={resetCurves}>
 {#if cc===0}
 <select aria-label="RGB curve preset" value={curveName} onchange={e=>{
    const p=tonePresets.find(x=>x.name===e.currentTarget.value);if(!p)return;
    cc=0;index=0;a.points[0]=null;recipe.curves[0]=[...p.points];commit();
 }}>
 {#each tonePresets as p}<option value={p.name}>{p.name}</option>{/each}
 {#if curveName==='Custom'}<option disabled>Custom</option>{/if}
 </select>
 {/if}
 <div class="tabs">{#each [0,4,1,2,3] as i}<button aria-pressed={cc===i} onclick={()=>{cc=i;index=0}}>{names[i]}</button>{/each}</div>
 <div class="plot curve" role="group" aria-label="Add or drag curve points" onpointerdown={curveDrag} onpointermove={curveDrag} onlostpointercapture={()=>{drag=-1;commit()}}>
  {@render hist(cc)}
  <svg viewBox="0 0 255 255" preserveAspectRatio="none" aria-hidden="true">
   <path d="M0 255L255 0" stroke="#777" stroke-dasharray="4 4"/>
   <polyline fill="none" stroke={colors[cc]} stroke-width="1.6" vector-effect="non-scaling-stroke" points={path}/>
  </svg>
  {#each pts as [x,y],i}<i class:selected={ix===i} style:left={x/255*100+'%'} style:top={(255-y)/255*100+'%'}></i>{/each}
 </div>
 <div class="ends">
  {#each ['Input','Output'] as title,i}
   <label>{title}<input type="number" min="0" max="255" disabled={!i&&(!ix||ix===pts.length-1)} aria-label={'Curve '+title} value={pts[ix][i]}
    onchange={e=>{const n=number(e.currentTarget,pts[ix][i]);changePoint(ix,i?pts[ix][0]:n,i?n:pts[ix][1]);e.currentTarget.value=String(pts[ix][i]);commit()}}/></label>
  {/each}
  <button disabled={!ix||ix===pts.length-1} onclick={()=>{a.points[cc]=pts.filter((_,i)=>i!==ix);index=0;commit()}}>Remove</button>
 </div>
 </EditBlock>
 {:else if name==='Vignetting'}
 <EditBlock {name} {move} changed={!!a.vignette||!!a.circular} reset={()=>{a.vignette=0;a.circular=false;commit()}}>
 <label class="slider"><span>Amount</span>
  <input class="develop-range" type="range" min="-4" max="4" step=".01" aria-label="Vignette amount" aria-valuetext={(a.vignette??0)+' EV'} value={a.vignette??0}
   oninput={e=>{a.vignette=e.currentTarget.valueAsNumber;commit()}} ondblclick={()=>{a.vignette=0;commit()}}/>
  <input type="number" min="-4" max="4" step=".01" aria-label="Vignette stops" value={a.vignette??0}
   onchange={e=>{a.vignette=number(e.currentTarget,a.vignette??0);commit()}}/>
 </label>
 <label class="row">Method
  <select aria-label="Vignette method" value={a.circular?'circle':'ellipse'} onchange={e=>{a.circular=e.currentTarget.value==='circle';commit()}}>
   <option value="ellipse">Elliptic on Crop</option><option value="circle">Circular on Crop</option>
  </select>
 </label>
 </EditBlock>
 {:else if name==='Fuji look'}
  <EditBlock {name} {move} initial changed={!!recipe.fujiLut||recipe.look!=='off'} reset={clearLook} disabled={busy}>{@render lookPanel()}</EditBlock>
 {:else if name==='RAW settings'}
  <EditBlock {name} {move}>{@render rawPanel()}</EditBlock>
 {:else if name==='Film negative'}
  <EditBlock {name} {move} initial={recipe.film!=='off'} changed={recipe.film!=='off'} reset={clearFilm} disabled={busy}>{@render filmPanel()}</EditBlock>
 {:else}
  <EditBlock {name} {move} initial changed={!!recipe.lut} reset={clearLut}>{@render lutPanel()}</EditBlock>
 {/if}
{/each}
<style>
 small,label{font-size:12px;color:#c7cccf;font-weight:400}
 .row,.tabs,.ends{display:flex;align-items:center;justify-content:space-between;gap:6px;margin:6px 0}
 button,select,input{font:inherit;color:inherit;min-width:0;box-sizing:border-box;font-variant-numeric:tabular-nums}
 button,select,input[type=number]{background:#292d30;border:1px solid #45494c;border-radius:5px;padding:4px 6px;font-size:12px}
 select{width:100%}button{cursor:pointer;white-space:nowrap}button:hover{background:#374144}button:disabled{opacity:.5}
 .row button{flex:none}
 .tabs{gap:0} .tabs button{flex:1;background:transparent;border:0;border-bottom:2px solid transparent;border-radius:0;padding:6px 0}
 button[aria-pressed=true]{color:#ceece6;border-color:#badad6;font-weight:650}
 .slider{display:grid;grid-template-columns:74px minmax(0,1fr) 64px;align-items:center;gap:6px;margin:5px 0}
 input.temp{--develop-track:linear-gradient(90deg,#6b91ed,#ebcd73)}input.tint{--develop-track:linear-gradient(90deg,#83c894,#e582bf)}
 input[type=number]{width:100%;text-align:right;padding:4px}
 .ends label{max-width:76px;display:grid;gap:4px}
 .plot{position:relative;background:#0e1012;touch-action:none;cursor:crosshair;margin:14px 6px}
 .plot::before{content:"";position:absolute;inset:-6px}
 .levels{height:92px}.curve{height:184px;background-image:linear-gradient(#fff1 1px,transparent 1px),linear-gradient(90deg,#fff1 1px,transparent 1px);background-size:25% 25%}
 svg{position:absolute;width:100%;height:100%;pointer-events:none;overflow:visible}
 .curve svg:first-child{opacity:.42}
 i{position:absolute;bottom:0;transform:translate(-50%,50%);width:10px;height:10px;box-sizing:border-box;border-radius:50%;border:1px solid white;pointer-events:none;background:#eee}
 i.upper{bottom:100%}.curve i{bottom:auto;transform:translate(-50%,-50%)}i.selected{background:#1b2929;outline:2px solid #a6dfd5}
 :focus-visible{outline:2px solid #ffdb94;outline-offset:2px}
</style>
