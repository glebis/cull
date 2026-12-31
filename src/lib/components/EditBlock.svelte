<script lang="ts">
 import type {Snippet} from 'svelte';
 let {name,children,initial=false,changed=false,reset,caption='',move,disabled=false}:{
   name:string,children:Snippet,initial?:boolean,changed?:boolean,caption?:string,disabled?:boolean,
   reset?:()=>void,move:(name:string,delta:number)=>void
 }=$props();
 let root:HTMLDivElement,handle:HTMLElement,pressed:number|null=null,start=0,delta=0;
 let dragging=$state(false),marker:HTMLElement|undefined,scroll:HTMLElement|null;
 let suppress=false;
 // The user can fold a block independently of its default. Reapplying the
 // default on hover/drag changes all hit targets under the pointer.
 let expanded=$derived(initial);
 function clear(){
   marker?.removeAttribute('data-insert');marker=undefined;
   dragging=false;pressed=null;delta=0;
 }
 function down(e:PointerEvent){
   if(e.button||e.ctrlKey||!e.isPrimary)return;
   suppress=false;start=e.clientY;pressed=e.pointerId;
   handle.setPointerCapture(e.pointerId);scroll=root.closest('aside');
 }
 function track(e:PointerEvent){
   if(pressed!==e.pointerId||(!dragging&&Math.abs(e.clientY-start)<5))return;
   dragging=suppress=true;
   const y=e.clientY;
   if(scroll){
     const b=scroll.getBoundingClientRect();
     if(y<b.top+32)scroll.scrollTop-=16;
     if(y>b.bottom-32)scroll.scrollTop+=16;
   }
   const blocks=Array.from(root.parentElement!.querySelectorAll<HTMLElement>(':scope > [data-tool]'));
   const current=blocks.indexOf(root);
   let target=current;
   for(const [i,node] of blocks.entries()){
     const box=node.getBoundingClientRect();
     if(i<current&&y<box.bottom){target=i;break}
     if(i>current&&y>box.top)target=i;
   }
   marker?.removeAttribute('data-insert');marker=undefined;
   delta=target-current;
   if(delta){
     marker=blocks[target];marker.dataset.insert=delta<0?'before':'after';
   }
 }
 function finish(e:PointerEvent){
   if(pressed!==e.pointerId)return;
   const offset=delta;
   clear();
   if(offset)move(name,offset);
 }
 function keyboard(e:KeyboardEvent){
   if(e.key==='Escape'&&dragging){e.preventDefault();clear();return}
   if(!e.altKey||!['ArrowUp','ArrowDown'].includes(e.key))return;
   e.preventDefault();e.stopPropagation();
   move(name,e.key==='ArrowUp'?-1:1);
   requestAnimationFrame(()=>handle?.focus());
 }
</script>
<div bind:this={root} data-tool={name} class:dragging>
 <details bind:open={expanded}>
  <summary bind:this={handle} title="Drag to reorder · ⌥↑ / ⌥↓" aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
   onpointerdown={down} onpointermove={track} onpointerup={finish}
   onpointercancel={clear} onlostpointercapture={clear} onkeydown={keyboard}
   onclick={e=>{if(suppress&&e.detail)e.preventDefault();suppress=false}}>
   <span>{name}</span>{#if changed}<i aria-label="Edited"></i>{/if}
   {#if caption}<small>{caption}</small>{/if}
  </summary>
  {@render children()}
 </details>
 {#if reset}
  <button class="restore" title={'Reset '+name.toLowerCase()} aria-label={'Reset '+name.toLowerCase()}
   disabled={disabled||!changed} onclick={reset}>
   <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 3v5h5M4 8a6.5 6.5 0 1 1 .8 6"/></svg>
  </button>
 {/if}
</div>
<style>
 [data-tool]{position:relative;border-bottom:1px solid #333639;padding:5px 0}
 details[open]{padding-bottom:7px}
 summary{font-weight:600;cursor:grab;touch-action:none;user-select:none;-webkit-user-select:none;padding:9px 30px 9px 0;font-size:14px;line-height:18px}
 summary small{float:right;color:#bbc1c7;font-weight:400;font-size:12px}
 i{display:inline-block;width:5px;height:5px;border-radius:50%;margin:0 0 3px 6px;background:#b9d8d2}
 .restore{position:absolute;right:0;top:9px;display:grid;place-items:center;width:28px;height:28px;padding:0;border:0;border-radius:6px;color:#d4dbde;background:transparent;cursor:pointer}
 .restore:disabled{opacity:.36;cursor:default}
 .restore:enabled:hover{background:#384143}
 svg{width:17px;height:17px;stroke:currentColor;fill:none;stroke-width:1.75;stroke-linecap:round;stroke-linejoin:round}
 .dragging summary{background:#283537;cursor:grabbing}
 [data-tool]:global([data-insert=before]){box-shadow:inset 0 2px #bae5de}
 [data-tool]:global([data-insert=after]){box-shadow:inset 0 -2px #bae5de}
 :focus-visible{outline:2px solid #ffdb94;outline-offset:1px}
</style>
