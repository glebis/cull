<script lang="ts">
    import { onMount, untrack } from 'svelte';
    import { EditHistory } from '$lib/develop-history';
    import {
        checkSpot, checkStrokes, checkWork, clamp, coverage, emptyWork, projection,
        type Pin, type Stroke, type Spot, type LocalEdits, type Projection
    } from '$lib/retouch';

    type Mode = 'local' | 'imported' | 'heal';
    type Drag = { id:number; x:number; y:number; start:Pin; points:Pin[]; add:boolean;
        kind:'move'|'stroke'|'sample'|'repair'|'from'|'to'; pan:Pin };
    type Props = {
        label: string;
        initial: LocalEdits;
        imported?: string;
        focus?: {center: Pin; zoom: number};
        paint: (canvas: HTMLCanvasElement, edits: LocalEdits, mask: boolean) => Projection;
        commit: (edits: LocalEdits) => void;
        dismiss: () => void;
    };
    let { label, initial, imported, focus, paint, commit, dismiss }: Props = $props();
    let dialog: HTMLDialogElement, plane:HTMLCanvasElement, stage:HTMLDivElement;
    const start = untrack(() => $state.snapshot(initial));
    const same=(a:LocalEdits,b:LocalEdits) => JSON.stringify(a)===JSON.stringify(b);
    const history=new EditHistory(start,same);
    let current=$state.raw<LocalEdits>(start);
    let mode=$state<Mode>(untrack(()=>imported?'imported':start.work.heals.length?'heal':'local'));
    let brushMode=$state<'local'|'imported'>(untrack(()=>imported?'imported':'local'));
    let subtract=$state(untrack(()=>!!imported));
    let overlay=$state(true), before=$state(false), panMode=$state(false), space=$state(false);
    let error=$state(''), failure=$state(''), selected=$state(-1);
    let brush=$state(90), repair=$state(64), mix=$state(100);
    let sample=$state<Pin>(), choosing=$state(false), hover=$state<Pin>();
    let drag=$state<Drag>(), canUndo=$state(false), canRedo=$state(false);
    let view=$state.raw<Projection>(projection(1,1));
    let w=$state(1), h=$state(1), sw=$state(1), sh=$state(1);
    let zoom=$state(1), dx=$state(0), dy=$state(0);
    let scheduled=0, serial=0, gesture:number|undefined;
    const scale=$derived(Math.max(.001,Math.min(sw/w,sh/h))*zoom);
    const ox=$derived((sw-w*scale)/2+clamp(dx,-maxPan(w,sw,scale),maxPan(w,sw,scale)));
    const oy=$derived((sh-h*scale)/2+clamp(dy,-maxPan(h,sh,scale),maxPan(h,sh,scale)));
    const moving=$derived(panMode||space);
    const healing=$derived(mode==='heal');
    const radius=$derived(healing?repair:brush);
    const diameterText=$derived(+(radius/50).toFixed(2)+'%');
    const lightText=$derived(current.work.ev.toFixed(2)+' EV');
    const pen=$derived(view.radius(radius));
    const points=$derived(drag?.kind==='stroke' ? drag.points.map(p=>view.project(p).join(',')).join(' ') : '');
    const layer=$derived(mode==='imported'?current.cuts:current.work.strokes);
    // Light can be prepared before painting, but without exposure strokes
    // there is nothing to apply. This must also hold after clearing a layer.
    const applied=$derived(current.work.strokes.length ? current :
        {...current,work:{...current.work,ev:start.work.ev}});
    const dirty=$derived(!same(start,applied));
    const selectedSpot=$derived(current.work.heals[selected]);
    const hint=$derived(moving?'Drag to pan':before?'Retouch hidden':healing ?
        choosing?'Click an area to sample':sample?'Click a spot to repair':selectedSpot?
        'Drag either circle to adjust · Delete removes the spot':'Drag from a spot to clean skin, or ⌥-click a source' :
        (subtract?'Subtract from the mask':mode==='imported'?'Restore the original mask':'Paint the mask')+' · Hold ⌥ to reverse');
    function maxPan(source:number,size:number,k:number){return Math.max(0,(source*k-size)/2)}
    function redraw(){
        cancelAnimationFrame(scheduled);
        scheduled=0;
        try {
            const edits=before?{work:emptyWork(),cuts:[]}:current;
            view=paint(plane,edits,!before&&overlay&&mode==='imported');
            w=plane.width; h=plane.height;
            if(!before && overlay && mode==='local' && edits.work.strokes.length){
                const alpha=coverage(w,h,view,edits.work.strokes);
                const ctx=plane.getContext('2d')!, data=ctx.getImageData(0,0,w,h);
                for(let i=0;i<alpha.length;i++){
                    if(!alpha[i]) continue;
                    const k=i*4, a=.68*alpha[i]/255;
                    // False color for the inspection overlay only.
                    data.data[k]+=a*(255-data.data[k]);
                    data.data[k+1]+=a*(75-data.data[k+1]);
                    data.data[k+2]+=a*(86-data.data[k+2]);
                }
                ctx.putImageData(data,0,0);
            }
            failure='';
        } catch(e) {failure=e instanceof Error?e.message:String(e)}
    }
    function queue(){
        if (!scheduled) scheduled=requestAnimationFrame(redraw);
    }
    function limits(){
        canUndo=history.canUndo;
        canRedo=history.canRedo;
    }
    function record(next: LocalEdits, group?:number) {
        try {
            checkStrokes(next.cuts);
            checkWork(next.work);
            for(const h of next.work.heals) checkSpot(h,view);
        } catch(e) {error=e instanceof Error?e.message:String(e);return false}
        error='';
        before=false;
        if(history.record(next,group)){
            current=next;
            limits();
            queue();
        }
        return true;
    }
    function step(redo=false){
        if(drag){abort();return}
        gesture=undefined;
        const next=history.step(redo);
        if(next) {
            // Keep the original pins selected when reversing a drag, size or
            // mix change. Restoring a deleted repair reselects that repair.
            const prev=current.work.heals, now=next.work.heals;
            current=next;
            const restored = now.length>prev.length ? now.findIndex((spot,i)=>spot!==prev[i]) :
                now.length===prev.length ? selected : -1;
            select(healing?restored:-1);
            before=false;error='';
            limits();
            queue();
        }
    }
    function accept(){
        if (drag || !dirty) return;
        before=overlay=false;
        redraw();
        if (!failure) commit(applied);
    }
    function choose(next:Mode){
        if(drag)return;
        mode=next;
        if(next!=='heal')brushMode=next;
        select(next==='heal'?current.work.heals.length-1:-1);
        hover=undefined;
        panMode=before=choosing=false;
        error='';
        subtract=next==='imported';
        if(next!=='heal')overlay=true;
        queue();
    }
    function select(i:number) {
        selected=i;
        const spot=current.work.heals[i];
        if(spot){repair=spot.radius;mix=spot.mix}
        sample=undefined;choosing=false;
    }
    function changeSpot(i:number, value:Spot,group?:number){
        const heals=current.work.heals.slice();
        heals[i]=value;
        return record({...current,work:{...current.work,heals}},group);
    }
    function remove(){
        if(!selectedSpot)return;
        const heals=current.work.heals.filter((_,i)=>i!==selected);
        if(record({...current,work:{...current.work,heals}}))select(-1);
    }
    function resetMask() {
        if (mode==='imported') record({...current,cuts:[]});
        else record({...current,work:{...current.work,strokes:[]}});
    }
    function size(n:number){
        n=clamp(Math.round(n),8,healing?500:1000);
        if (!healing) { brush=n;return }
        if (!selectedSpot || changeSpot(selected,{...selectedSpot,radius:n},gesture)) repair=n;
    }
    function opacity(n:number){
        if (!selectedSpot || changeSpot(selected,{...selectedSpot,mix:n},gesture)) mix=n;
    }
    function setZoom(next:number, x=sw/2, y=sh/2) {
        if (drag) return;
        const z=clamp(next,1,16), k=scale*z/zoom;
        dx=clamp(x-(x-ox)*z/zoom-(sw-w*k)/2,-maxPan(w,sw,k),maxPan(w,sw,k));
        dy=clamp(y-(y-oy)*z/zoom-(sh-h*k)/2,-maxPan(h,sh,k),maxPan(h,sh,k));
        zoom=z;
        hover=undefined;
        if (z===1) panMode=false;
    }
    function center(){
        if(!focus)return;
        // A new top-layer dialog can paint before ResizeObserver delivers
        // its first measurement in WKWebView.
        sw=stage.clientWidth;sh=stage.clientHeight;
        if(sw<2||sh<2)return;
        const [x,y]=view.project(focus.center);
        setZoom(focus.zoom);
        dx=clamp((w/2-x)*scale,-maxPan(w,sw,scale),maxPan(w,sw,scale));
        dy=clamp((h/2-y)*scale,-maxPan(h,sh,scale),maxPan(h,sh,scale));
    }
    function wheel(e:WheelEvent){
        e.preventDefault();
        if(drag)return;
        const r=stage.getBoundingClientRect();
        setZoom(zoom*Math.exp(-clamp(e.deltaY,-150,150)/320),e.clientX-r.left,e.clientY-r.top);
    }
    function at(e:PointerEvent,edge=false){
        const r=plane.getBoundingClientRect();
        if(!edge&&(e.clientX<r.left||e.clientY<r.top||e.clientX>=r.right||e.clientY>=r.bottom))return;
        return view.unproject(w*clamp((e.clientX-r.left)/r.width,0,1),h*clamp((e.clientY-r.top)/r.height,0,1));
    }
    function distance(a:Pin,b:Pin){
        const [x,y]=view.project(a), [u,v]=view.project(b);
        return Math.hypot(u-x,v-y);
    }
    function down(e:PointerEvent){
        if (!e.isPrimary || e.button!==0 || e.ctrlKey) return;
        if (drag) {
            if(drag.id!==e.pointerId) return;
            abort();
        }
        const p=at(e,moving);
        if(!p||before&&!moving)return;
        e.preventDefault();
        stage.focus({preventScroll:true});
        stage.setPointerCapture(e.pointerId);
        error='';hover=p;
        let kind:Drag['kind']=moving?'move':!healing?'stroke':choosing||e.altKey?'sample':'repair';
        if (kind==='repair' && !sample){
            for(let i=current.work.heals.length-1;i>=0;i--){
                const s=current.work.heals[i];
                const limit=Math.max(view.radius(s.radius),6/scale);
                if (distance(p,s.to)<=limit) { select(i);kind='to';break }
                if (selected===i && distance(p,s.from)<=limit) { kind='from';break }
            }
            if (kind==='repair') select(-1);
        }
        drag={id:e.pointerId,x:e.clientX,y:e.clientY,start:p,points:[p],kind,add:subtract===e.altKey,pan:[ox-(sw-w*scale)/2,oy-(sh-h*scale)/2]};
    }
    function move(e:PointerEvent,final=false){
        if(!e.isPrimary || (drag && drag.id!==e.pointerId))return;
        if (drag && !final && !(e.buttons&1)){abort();return}
        hover=at(e,!!drag);
        if (!drag||!hover)return;
        if (drag.kind==='move') {
            dx=clamp(drag.pan[0]+e.clientX-drag.x,-maxPan(w,sw,scale),maxPan(w,sw,scale));
            dy=clamp(drag.pan[1]+e.clientY-drag.y,-maxPan(h,sh,scale),maxPan(h,sh,scale));
        } else if (drag.kind==='stroke') {
            const d=distance(drag.points[drag.points.length-1],hover);
            if (drag.points.length<=4096 && (d>=Math.max(.5,pen*.14)||final&&d>0))drag.points.push(hover);
        }
    }
    function abort(){
        const d=drag;
        drag=undefined;
        hover=undefined;
        if(d && stage.hasPointerCapture(d.id))stage.releasePointerCapture(d.id);
    }
    function up(e:PointerEvent){
        if(!drag||drag.id!==e.pointerId)return;
        move(e,true);
        const d=$state.snapshot(drag), end=hover;
        abort();
        if (!end||d.kind==='move')return;
        const moved=distance(d.start,end)*scale>2;
        if (d.kind==='stroke') {
            // Local brushes start empty. Imported masks start with their
            // original coverage. Neither has anything to undo at first.
            if(mode==='local'&&!d.add&&!layer.some(s=>s.add)){
                error='Paint an area first, then subtract.';return;
            }
            if(mode==='imported'&&d.add&&!layer.some(s=>!s.add)){
                error='Subtract an area first, then restore.';return;
            }
            const s:Stroke={points:d.points,radius:brush,add:d.add};
            if (mode==='imported')record({...current,cuts:[...current.cuts,s]});
            else record({...current,work:{...current.work,strokes:[...current.work.strokes,s]}});
        } else if (d.kind==='sample') {
            select(-1);sample=end;
        } else if (d.kind==='repair'){
            const from=moved?end:sample;
            if (!from) { error='Drag from the blemish to a clean area, or choose Set source first.';return }
            const i=current.work.heals.length;
            if (changeSpot(i,{to:d.start,from,radius:repair,mix})) select(i);
        } else if (selectedSpot && moved) {
            changeSpot(selected,{...selectedSpot,[d.kind]:end});
        }
    }
    function key(e:KeyboardEvent){
        if (e.isComposing) return;
        const k=e.key.toLowerCase();
        if (k==='escape'){
            if(drag)abort();
            else if(sample||choosing){sample=undefined;choosing=false}
            else dismiss();
        } else if((e.metaKey||e.ctrlKey)&&(k==='z'||e.code==='KeyZ')) step(e.shiftKey);
        else if(e.ctrlKey||e.metaKey||e.altKey||e.target instanceof HTMLSelectElement)return;
        else if (k===' ' && !(e.target instanceof HTMLButtonElement) &&
            !(e.target instanceof HTMLInputElement && e.target.type==='checkbox')) space=true;
        else if (drag) return;
        else if (k==='['||k===']')size(radius+(k==='['?-1:1)*Math.max(1,Math.round(radius*.12)));
        else if (k==='m' && !healing){overlay=!overlay;before=false;queue()}
        else if (k==='h')choose('heal');
        else if (k==='b')choose(brushMode);
        else if (k==='0')setZoom(1);
        else if (k==='+'||k==='=')setZoom(zoom*1.5);
        else if (k==='-')setZoom(zoom/1.5);
        else if (healing && selectedSpot && (k==='backspace'||k==='delete'))remove();
        else if (k==='enter' && e.target===stage)accept();
        else return;
        e.preventDefault();
        e.stopImmediatePropagation();
    }
    function keyup(e:KeyboardEvent){if(e.key===' ')space=false}
    function native(e:Event){step((e as CustomEvent).detail==='redo')}
    function blur(){space=false;gesture=undefined;abort()}
    onMount(()=>{
        dialog.showModal();
        if (healing) select(current.work.heals.length-1);
        redraw();
        stage.focus({preventScroll:true});
        const frame=requestAnimationFrame(center);
        window.addEventListener('keydown',key,true);
        window.addEventListener('keyup',keyup,true);
        window.addEventListener('develop-history',native);
        window.addEventListener('blur',blur);
        // A stroke or Heal donor cannot span two different photo projections.
        window.addEventListener('resize',abort);
        return ()=>{
            window.removeEventListener('keydown',key,true);
            window.removeEventListener('keyup',keyup,true);
            window.removeEventListener('develop-history',native);
            window.removeEventListener('blur',blur);
            window.removeEventListener('resize',abort);
            cancelAnimationFrame(frame);
            cancelAnimationFrame(scheduled);
            dialog.close();
        };
    });
</script>

{#snippet ring(p:Pin,r:number,kind:'target'|'source'|'hover',active=true)}
    {@const [x,y]=view.project(p)}
    <circle cx={x} cy={y} r={r} class="outline" class:quiet={!active}/>
    <circle cx={x} cy={y} r={r} class:donor={kind==='source'} class:quiet={!active}/>
    {#if kind==='source' && active}
        <path d={'M'+(x-4/scale)+' '+y+'h'+(8/scale)+'M'+x+' '+(y-4/scale)+'v'+(8/scale)} />
    {/if}
{/snippet}

<dialog bind:this={dialog} data-retouch aria-label="Retouch" oncancel={e=>e.preventDefault()}>
    <header>
        <strong>Retouch</strong><span title={label}>{label}</span>
        <button class="round" disabled={!canUndo} aria-label="Undo retouch" title="Undo · ⌘Z" onclick={()=>step()}>
            <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 8h8a5 5 0 0 1 0 10H9M8 3 3 8l5 5"/></svg>
        </button>
        <button class="round" disabled={!canRedo} aria-label="Redo retouch" title="Redo · ⇧⌘Z" onclick={()=>step(true)}>
            <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M16 8H8a5 5 0 0 0 0 10h3M12 3l5 5-5 5"/></svg>
        </button>
        <button aria-pressed={before} title="Compare without manual adjustments" onclick={()=>{before=!before;queue()}}>
            {before?'Show edits':'Before'}
        </button>
        <button onclick={dismiss}>Cancel</button>
        <button class="primary" disabled={!dirty||!!drag||!!failure} onclick={accept}>Apply</button>
    </header>
    <div class="workspace">
        <div class="area">
            <div class="stage" bind:this={stage} bind:clientWidth={sw} bind:clientHeight={sh}
                class:hand={moving} class:grabbing={drag?.kind==='move'} class:paint={!moving&&!before}
                role="application" aria-label="Retouch photo" tabindex="-1"
                onpointerdown={down} onpointermove={e=>move(e)} onpointerup={up}
                onpointerleave={()=>{if(!drag)hover=undefined}} onwheel={wheel}
                onpointercancel={e=>{if(drag?.id===e.pointerId)abort()}}
                onlostpointercapture={e=>{if(drag?.id===e.pointerId)abort()}}>
                <div class="image" style:left={ox+'px'} style:top={oy+'px'} style:width={w*scale+'px'} style:height={h*scale+'px'}>
                    <canvas bind:this={plane} aria-label="Retouch preview"></canvas>
                    <svg class="marks" aria-hidden="true" viewBox={'0 0 '+w+' '+h}>
                        {#if !before && healing}
                            {#each current.work.heals as spot,i}
                                {@const from=selected===i&&drag?.kind==='from'&&hover?hover:spot.from}
                                {@const to=selected===i&&drag?.kind==='to'&&hover?hover:spot.to}
                                {@const r=view.radius(spot.radius)}
                                {#if selected===i}
                                    <line x1={view.project(from)[0]} y1={view.project(from)[1]} x2={view.project(to)[0]} y2={view.project(to)[1]}/>
                                    {@render ring(from,r,'source')}
                                {/if}
                                {@render ring(to,r,'target',selected===i)}
                            {/each}
                            {#if sample}{@render ring(sample,pen,'source')}{/if}
                            {#if drag?.kind==='repair'&&hover}
                                {@render ring(drag.start,pen,'target')}
                                <line x1={view.project(drag.start)[0]} y1={view.project(drag.start)[1]} x2={view.project(hover)[0]} y2={view.project(hover)[1]}/>
                            {/if}
                        {/if}
                        {#if drag?.kind==='stroke'}
                            <polyline {points} class:erase={!drag.add} stroke-width={2*pen}/>
                        {/if}
                        {#if !before&&!moving&&hover&&!['to','from'].includes(drag?.kind??'')}
                            {@render ring(hover,pen,choosing||drag?.kind==='repair'?'source':'hover')}
                        {/if}
                    </svg>
                </div>
            </div>
            <footer>
                <div role="group" aria-label="Preview zoom">
                    <button onclick={()=>setZoom(1)} disabled={zoom===1}>Fit</button>
                    <button aria-label="Zoom out" disabled={zoom===1} onclick={()=>setZoom(zoom/1.5)}>−</button>
                    <output>{+zoom.toFixed(1)}×</output>
                    <button aria-label="Zoom in" disabled={zoom===16} onclick={()=>setZoom(zoom*1.5)}>+</button>
                    {#if focus}<button onclick={center}>Detail</button>{/if}
                    <button aria-pressed={panMode} disabled={zoom===1} onclick={()=>panMode=!panMode}>Pan</button>
                </div>
                <span role="status" class:issue={error||failure}>{failure || error || hint}</span>
            </footer>
        </div>
        <aside>
            <div class="tabs" role="group" aria-label="Retouch tools">
                <button aria-pressed={!healing} onclick={()=>choose(brushMode)}>
                    <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7 12 16 2q2-1 2 1L10 14M10 14c-1 4-5 4-8 3 3-1 1-6 6-5Z"/></svg>Brush
                </button>
                <button aria-pressed={healing} onclick={()=>choose('heal')}>
                    <svg viewBox="0 0 20 20" aria-hidden="true"><path d="m3 12 9-9a3.54 3.54 0 0 1 5 5L8 17a3.54 3.54 0 0 1-5-5ZM6 9l5 5M9 6l5 5"/></svg>Heal
                </button>
            </div>
            {#if !healing}
                {#if imported}
                    <label class="target">Mask
                        <select value={mode} onchange={e=>choose(e.currentTarget.value as Mode)}>
                            <option value="imported">{imported}</option>
                            <option value="local">Local exposure</option>
                        </select>
                    </label>
                {:else}
                    <h3>Local exposure</h3>
                {/if}
                <div class="tabs" role="group" aria-label="Brush action">
                    <button aria-pressed={!subtract} onclick={()=>{subtract=false;error='';panMode=false;before=false;queue()}}>
                        {mode==='imported'?'Restore':'Add'}
                    </button>
                    <button aria-pressed={subtract} onclick={()=>{subtract=true;error='';panMode=false;before=false;queue()}}>Subtract</button>
                </div>
            {/if}
            <label title="Diameter relative to the short side of the original · [ ]">Size
                <input type="range" min="8" max={healing?500:1000} step="1" value={radius}
                    aria-label="Size" aria-valuetext={diameterText}
                    onpointerdown={()=>gesture=++serial} onpointerup={()=>gesture=undefined} onpointercancel={()=>gesture=undefined}
                    oninput={e=>{size(e.currentTarget.valueAsNumber);e.currentTarget.value=String(radius)}}/>
                <span aria-hidden="true" class="readout">{diameterText}</span>
            </label>
            {#if healing}
                <label>Mix
                    <input type="range" min="1" max="100" value={mix} aria-label="Mix" aria-valuetext={mix+'%'}
                        onpointerdown={()=>gesture=++serial}
                        onpointerup={()=>gesture=undefined} onpointercancel={()=>gesture=undefined}
                        oninput={e=>opacity(e.currentTarget.valueAsNumber)}/>
                    <span aria-hidden="true" class="readout">{mix}%</span>
                </label>
                <button aria-pressed={choosing} onclick={()=>{const on=!choosing;select(-1);choosing=on;panMode=before=false;queue()}}>
                    {choosing?'Click a source…':sample?'Change source':'Set source'}
                </button>
                {#if current.work.heals.length}
                    <label class="target">Spot
                        <select value={selected} onchange={e=>select(+e.currentTarget.value)}>
                            <option value={-1}>New spot</option>
                            {#each current.work.heals as _,i}<option value={i}>Spot {i+1}</option>{/each}
                        </select>
                    </label>
                    <button disabled={!selectedSpot} onclick={remove}>Remove spot</button>
                {/if}
            {:else}
                {#if mode==='local'}
                    <label>Light
                        <input type="range" min="-2" max="2" step=".05" value={current.work.ev}
                            aria-label="Light" aria-valuetext={lightText}
                            onpointerdown={()=>gesture=++serial} onpointerup={()=>gesture=undefined} onpointercancel={()=>gesture=undefined}
                            oninput={e=>record({...current,work:{...current.work,ev:e.currentTarget.valueAsNumber}},gesture)}/>
                        <span aria-hidden="true" class="readout">{lightText}</span>
                    </label>
                {/if}
                <label class="show"><input type="checkbox" checked={overlay&&!before} onchange={e=>{overlay=e.currentTarget.checked;before=false;queue()}}/> Show mask</label>
                <button disabled={!layer.length} onclick={resetMask}>{mode==='imported'?'Reset mask':'Clear paint'}</button>
            {/if}
        </aside>
    </div>
</dialog>

<style>
    dialog {
        position:fixed;inset:0;width:100vw;height:100vh;max-width:none;max-height:none;
        background:var(--bg);color:var(--text);border:none;margin:0;padding:0;
        font:13px/1.35 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;
        color-scheme:dark;overflow:hidden;user-select:none;
    }
    dialog[open]{display:flex;flex-direction:column}
    header,footer,footer div,button,label,.tabs{display:flex;align-items:center;gap:8px}
    header{background:var(--surface);padding:12px 18px 12px 92px;border-bottom:1px solid var(--border)}
    strong{font-size:15px;margin-right:8px}
    header span{flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--text-caption)}
    .workspace{display:grid;grid-template-columns:minmax(0,1fr) 256px;min-height:0;flex:1}
    .area{display:grid;grid-template-rows:minmax(0,1fr) auto;min-height:0;min-width:0;padding:12px 14px 0}
    .stage{overflow:hidden;position:relative;touch-action:none;overscroll-behavior:contain;outline:0}
    .image{position:absolute;pointer-events:none}
    .image canvas,.marks{position:absolute;inset:0;width:100%;height:100%;display:block}
    .stage.hand{cursor:grab}
    .stage.grabbing{cursor:grabbing}
    .stage.paint{cursor:crosshair}
    .marks{fill:none;stroke:var(--text);stroke-width:1.6;stroke-linecap:round;stroke-linejoin:round}
    .marks circle,.marks line,.marks path{vector-effect:non-scaling-stroke}
    .marks .outline{stroke:var(--bg);stroke-width:3}
    .marks .donor,.marks path{stroke:var(--blue)}
    .marks line{stroke-dasharray:4 4;stroke-width:1.2}
    .marks .quiet{opacity:.45}
    .marks polyline{stroke:var(--red);opacity:.48}
    .marks .erase{stroke:var(--bg)}
    aside{border-left:1px solid var(--border);padding:18px 14px;background:var(--surface);
        overflow:auto;display:flex;flex-direction:column;gap:16px}
    aside label{display:grid;grid-template-columns:30px minmax(0,1fr) 58px;gap:6px}
    /* Use the same range geometry as Compare versions. WebKit's dark
       native track was almost indistinguishable from this panel. */
    aside input[type=range]{appearance:none;background:none;width:100%;min-width:0;
        margin:0;height:24px;border-radius:4px;cursor:pointer}
    aside input[type=range]::-webkit-slider-runnable-track{height:4px;border-radius:2px;background:var(--text-secondary)}
    aside input[type=range]::-webkit-slider-thumb{appearance:none;width:14px;height:14px;
        border-radius:50%;margin-top:-5px;background:var(--text);box-shadow:0 0 0 1px var(--bg)}
    aside input[type=range]::-moz-range-track{height:4px;border-radius:2px;background:var(--text-secondary)}
    aside input[type=range]::-moz-range-thumb{width:14px;height:14px;border-radius:50%;
        background:var(--text);border:1px solid var(--bg)}
    aside input{accent-color:var(--blue)}
    aside button,select,.tabs{flex-shrink:0}
    aside .target{grid-template-columns:38px minmax(0,1fr)}
    .show{display:flex;gap:8px}
    h3{margin:0;font:inherit;color:var(--text-caption)}
    button,select {
        justify-content:center;border:1px solid transparent;
        font:inherit;padding:5px 10px;min-height:30px;
        border-radius:6px;background:transparent;color:inherit;cursor:pointer;white-space:nowrap;
    }
    aside button,select,.round{background:color-mix(in srgb,var(--text) 7%,var(--surface))}
    .round{border-radius:50%;aspect-ratio:1;flex:0 0 30px;width:30px;height:30px;padding:0}
    button svg{width:16px;height:16px;fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round;stroke-linejoin:round}
    button:not(:disabled):hover{background:color-mix(in srgb,var(--text) 14%,var(--surface))}
    .primary:not(:disabled),.primary:not(:disabled):hover{background:var(--blue);color:var(--bg);font-weight:600}
    button:disabled{opacity:.48;cursor:default}
    button:focus-visible,select:focus-visible,input:focus-visible{outline:2px solid var(--orange);outline-offset:2px}
    button[aria-pressed=true]{background:color-mix(in srgb,var(--blue) 23%,var(--surface));box-shadow:inset 0 0 0 1px var(--blue);font-weight:600}
    .tabs{gap:4px}
    .tabs button{flex:1;padding-inline:5px}
    footer{min-height:48px;justify-content:space-between;font-size:12px}
    footer div{gap:1px}
    footer span{color:var(--text-caption);text-align:right;padding-left:4px}
    output,.readout{font-variant-numeric:tabular-nums;text-align:right;font-size:12px}
    footer output{min-width:34px;text-align:center}
    .issue{color:var(--orange)}
    @media(max-width:850px) {
        .workspace{grid-template-columns:minmax(0,1fr) 222px}
        header{gap:4px;padding-right:10px}
        aside{padding:12px 10px}
        .area{padding:8px 8px 0}
        footer{align-items:flex-start;flex-direction:column;gap:2px;padding:6px}
        footer span{text-align:left}
    }
</style>
