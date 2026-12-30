<script lang="ts">
    import {drawCrop,resizeCrop} from '$lib/crop-frame';
    let {viewW,viewH,crop,ratio,change,commit,leveling}:{
        leveling:boolean;viewW:number;viewH:number;crop:number[];ratio:number;
        change:(v:number[],record:boolean)=>void;commit:()=>void
    }=$props();
    const full=$derived(crop.every(v=>v===0));
    let drag:{left:number;top:number;width:number;height:number;id:number;x:number;y:number;start:number[];handle:string}|null=null;
    function cancelDrag(){
        if(!drag)return;
        const {start}=drag;
        drag=null;
        change(start,false);
    }
    let bounds:HTMLDivElement;
    function pointer(e:PointerEvent){
        const el=e.currentTarget as HTMLDivElement;
        if(e.type==='pointerdown'){
            if(e.button!==0||!e.isPrimary||e.ctrlKey)return;
            const {left,top,width,height}=bounds.getBoundingClientRect();
            if(!width||!height)return;
            // A new press can reuse the mouse ID after a missed release.
            if(drag){
                if(drag.id!==e.pointerId)return;
                cancelDrag();
            }
            e.preventDefault();el.focus({preventScroll:true});el.setPointerCapture(e.pointerId);
            drag={left,top,width,height,id:e.pointerId,x:e.clientX,y:e.clientY,start:[...crop],handle:(e.target as HTMLElement).dataset.handle||(full?'draw':'move')};
            return;
        }
        if(!drag||drag.id!==e.pointerId)return;
        if(e.type==='pointercancel'||e.type==='lostpointercapture'||
           (e.type==='pointermove' && !(e.buttons&1))){
            cancelDrag();return;
        }
        const {start,handle,x,y,width,height}=drag;
        const lock=ratio||(e.shiftKey?(100-start[0]-start[2])/(100-start[1]-start[3]):0);
        const next=handle==='draw'?drawCrop((x-drag.left)*100/width,(y-drag.top)*100/height,
            (e.clientX-drag.left)*100/width,(e.clientY-drag.top)*100/height,lock):resizeCrop(start,handle,(e.clientX-x)*100/width,(e.clientY-y)*100/height,lock);
        const done=e.type==='pointerup';
        if(done)drag=null;
        change(next,done);
    }
    function key(e:KeyboardEvent){
        if(e.key==="Enter"||e.key===" "){e.preventDefault();e.stopPropagation();commit();return}
        const k=e.shiftKey?10:1;
        if(!e.key.startsWith('Arrow'))return;
        const {width,height}=bounds.getBoundingClientRect();
        if(!width||!height)return;
        e.preventDefault();
        change(resizeCrop(crop,'move',k*100/width*(+(e.key==='ArrowRight')-+(e.key==='ArrowLeft')),
            k*100/height*(+(e.key==='ArrowDown')-+(e.key==='ArrowUp'))),true);
    }
</script>
<svelte:window onblur={cancelDrag} onresize={cancelDrag}/>
<div class="bounds" class:leveling inert={leveling} bind:this={bounds}
    style:--view-width={viewW+'px'} style:--view-height={viewH+'px'}>
    <div class="shade"><div style:inset={[crop[1],crop[2],crop[3],crop[0]].map(x=>x+'%').join(' ')}></div></div>
    <div class="frame" class:full role="button" aria-label="Crop frame" tabindex="0"
        style:inset={[crop[1],crop[2],crop[3],crop[0]].map(x=>x+'%').join(' ')}
        onpointerdown={pointer} onpointermove={pointer} onpointerup={pointer}
        onpointercancel={pointer} onlostpointercapture={pointer} onkeydown={key} ondblclick={e=>{if(e.button===0&&!e.ctrlKey)commit()}}>
        {#each ['nw','n','ne','e','se','s','sw','w'] as h}
            <i data-handle={h} style:left={h.includes('w')?'0%':h.includes('e')?'100%':'50%'}
                style:top={h.includes('n')?'0%':h.includes('s')?'100%':'50%'} style:cursor={h+'-resize'}></i>
        {/each}
    </div>
</div>
<style>
.bounds{grid-area:1/1;position:relative;pointer-events:none;width:var(--view-width);height:var(--view-height)}
/* Older WebKit falls back to the canvas observation. Modern WebKit fits both
   surfaces in the same layout pass, before a freshly opened crop is clickable. */
@supports (width:1cqw){
    .bounds{width:min(100cqw,var(--photo-width),calc(100cqh * var(--photo-ratio)));height:auto;aspect-ratio:var(--photo-ratio)}
}
.leveling .frame{pointer-events:none}
.leveling .shade{opacity:.5}
.leveling .frame::after,.leveling i{display:none}
.shade{position:absolute;inset:0;overflow:hidden}
.shade div{position:absolute;box-shadow:0 0 0 5000px #000a}
.full{cursor:crosshair!important}
.frame:focus-visible{outline:2px solid #a2dcff}
.frame{position:absolute;pointer-events:auto;cursor:move;touch-action:none;outline:1px solid white;box-shadow:0 0 2px #000b;user-select:none}
.frame::after{content:'';position:absolute;inset:0;pointer-events:none;background:linear-gradient(to right,transparent calc(100% - 1px),#ffffff85 0) 0 0/33.333% 100%,linear-gradient(to bottom,transparent calc(100% - 1px),#ffffff85 0) 0 0/100% 33.333%}
i{position:absolute;width:24px;height:24px;transform:translate(-50%,-50%);display:grid;place-items:center;z-index:1}
i::before{content:'';height:10px;width:10px;border-radius:2px;background:white;box-shadow:0 0 3px #000b}
i[data-handle=n]::before,i[data-handle=s]::before{width:20px;height:4px}
i[data-handle=e]::before,i[data-handle=w]::before{width:4px;height:20px}
i[data-handle=nw]::before,i[data-handle=ne]::before,i[data-handle=sw]::before,i[data-handle=se]::before{
    position:absolute;top:10px;left:10px;width:17px;height:17px;box-shadow:none;background:none;filter:drop-shadow(0 1px 2px #000a);
    border-top:4px solid white;border-left:4px solid white;border-radius:2px 0 0;transform-origin:2px 2px}
i[data-handle=ne]::before{transform:rotate(90deg)}
i[data-handle=se]::before{transform:rotate(180deg)}
i[data-handle=sw]::before{transform:rotate(270deg)}
</style>
