<script lang="ts">
 import {onMount} from 'svelte';
 import {convertFileSrc} from '@tauri-apps/api/core';
 import {listen} from '@tauri-apps/api/event';
 import {images,selectedIds} from '$lib/stores';
 import {readPass,writePass,previewPicks,savePicks,analyzeImageQuality,listCollections,createCollection,type ImageWithFile} from '$lib/api';
 import {safeAssetPreviewPath} from '$lib/view-utils';
 import {reviewUpdates,reviewScope,nextWarning,type Choice,type Frame,type Review,type Picks} from '$lib/first-pass';
 import FirstPassPair from './FirstPassPair.svelte';
 let {close}:{close:()=>void}=$props();
 let dialog:HTMLDialogElement;
 let assets=$state.raw(new Map<string,ImageWithFile>());
 let review=$state<Review>({frames:[],preview_token:''});
 let busy=$state(false), message=$state(''), error=$state('');
 let mode=$state<'pass'|'deferred'|'preset'>('pass');
 let current=$state<string|null>(null);
 let complete=$state(false);
 let undo=$state<{ids:string[];mode:'pass'|'deferred';token:string}|null>(null);
 let ids=$state.raw<string[]>([]);
 let targets=$state<[string,string,number][]>([]);
 let destination=$state(''),newName=$state('');
 let focus=$state(100),exposure=$state(.5),stars=$state(0),cap=$state(1);
 let picks=$state<Picks|null>(null);
 const frames=$derived(review.frames);
 const pending=$derived(frames.filter(f=>f.warning&&f.choice==='pending'));
 const deferred=$derived(frames.filter(f=>f.choice==='deferred'));
 const queue=$derived(mode==='deferred'?deferred.filter(f=>f.warning):pending);
 const selected=$derived(frames.find(f=>f.id===current));
 const reference=$derived(frames.find(f=>f.id===selected?.sharpest));
 const groups=$derived.by(()=>{
   const out=new Map<string,Frame[]>();
   for(const f of frames){
     if((mode==='deferred')!==(f.choice==='deferred'))continue;
     const key=f.group??'';
     if(!out.has(key))out.set(key,[]);
     out.get(key)?.push(f);
   }
   return Array.from(out);
 });
 const needs=$derived(frames.filter(f=>f.focus===null&&f.protected!=='Unavailable'));
 const undoKey=()=> 'first-pass.last.'+JSON.stringify([...ids].sort());
 function filename(id:string){return assets.get(id)?.path.split('/').pop()||id}
 function thumb(id:string){const path=safeAssetPreviewPath(assets.get(id)!);return path?convertFileSrc(path):''}
 function switchTo(tab:typeof mode){mode=tab;current=null;complete=false;picks=null;message=''}
 function inspect(id:string){current=id;complete=false;message=''}
 function move(step:number){
    const i=queue.findIndex(f=>f.id===current);
    if(i>=0&&queue[i+step])inspect(queue[i+step].id);
 }
 const updates = reviewUpdates(() => busy, () => {
    if (dialog?.open) void refresh();
 });
 async function run(fn:()=>Promise<void>){
   if(busy)return;
   busy=true;error='';
   try{await fn()}catch(e){error=String(e)}finally{busy=false;updates.flush()}
 }
 async function refresh(){
    await run(async()=>{
       const data=await readPass(ids);
       if(data.preview_token!==review.preview_token)picks=null;
       review=data;
       if(current&&!queue.some(f=>f.id===current))current=null;
       if(mode==='deferred'&&!deferred.length)mode='pass';
       if(complete&&queue.length)complete=false;
       try{
         const last=JSON.parse(localStorage.getItem(undoKey())??'null');
         undo=last?.token===review.preview_token?last:null;
       }catch{undo=null}
       targets=await listCollections();
       if(!targets.some(t=>t[0]===destination))destination=targets[0]?.[0]??'';
    });
 }
 onMount(()=>{
   dialog.showModal();
   try{
     const rows=reviewScope($images,$selectedIds);
     assets=new Map(rows.map(i=>[i.image.id,i]));
     ids=Array.from(assets.keys());
   }catch(e){error=String(e);return}
   const listener = listen('first-pass-changed', updates.request);
   // Subscribe before reading so a change during the initial load cannot be lost.
   void listener.then(updates.request, updates.request);
   return () => { void listener.then(stop => stop(), () => {}); };
 });
 function remember(value:typeof undo){
    undo=value;
    try{localStorage.setItem(undoKey(),JSON.stringify(value))}catch{message+=' Undo available until close.'}
 }
 async function change(rows:Frame[],choice:Choice,advance=false){
   if(!rows.length)return;
   const next=advance?nextWarning(queue,rows[0].id):null;
   await run(async()=>{
     const changed=rows.map(f=>f.id);
     review=await writePass(review,Object.fromEntries(changed.map(id=>[id,choice])));
     picks=null;
     message=(rows.length===1?filename(rows[0].id):rows.length+' frames')+' · '+(choice==='pending'?'mark cleared':choice);
     remember({ids:changed,mode:mode==='deferred'?'deferred':'pass',token:review.preview_token});
     current=next;
     complete=advance&&!next;
     if(!deferred.length&&mode==='deferred')mode='pass';
   });
 }
 async function revert(){
   const last=undo;
   if(!last||last.token!==review.preview_token)return;
   await run(async()=>{
      review=await writePass(review,Object.fromEntries(last.ids.map(id=>[id,'undo'])));
      switchTo(last.mode);
      const f=frames.find(f=>f.id===last.ids[0]);
      if(f?.warning&&queue.some(item=>item.id===f.id))inspect(f.id);
      if(!deferred.length&&mode==='deferred')mode='pass';
      message='Undone · '+filename(last.ids[0]);remember(null);
   });
 }
 function analyze(){
   void run(async()=>{
      const count=await analyzeImageQuality(needs.map(f=>f.id));
      review=await readPass(ids);picks=null;
      message=count+' analyzed. Similarity groups are separate from quality analysis.';
   });
 }
 function preview(){
   void run(async()=>{
     picks=null;
     picks=await previewPicks({preset:'event-v1',image_ids:ids,collection_id:destination,min_focus:focus,min_exposure:exposure,min_stars:stars,group_cap:cap});
     message='Review the ranked list before saving.';
   });
 }
 function save(){
   const snapshot=picks;
   if(!snapshot)return;
   void run(async()=>{
     const result=await savePicks(snapshot);
     message=result.added+' added to '+targets.find(t=>t[0]===destination)?.[1]+'. Existing members kept.';
     picks=null;
   });
 }
 function key(e:KeyboardEvent){
   if(!dialog?.open||e.isComposing||e.target instanceof HTMLInputElement||e.target instanceof HTMLSelectElement)return;
   if(e.key==='Escape'&&(current||complete)){e.preventDefault();current=null;complete=false;return}
   if(e.metaKey&&e.key.toLowerCase()==='z'&&!e.shiftKey){e.preventDefault();if(!e.repeat)void revert();return}
   if(!selected||e.metaKey||e.ctrlKey||e.altKey||e.repeat||busy)return;
   switch(e.key.toLowerCase()){
     case 'n':move(1);break;
     case 'p':move(-1);break;
     case 'k':void change([selected],'keeper',true);break;
     case 'd':if(selected.choice==='pending')void change([selected],'deferred',true);break;
     default:return;
   }
   e.preventDefault();
 }
</script>
<!-- The focused action may disappear on advance or undo. -->
<svelte:window onkeydown={key}/>
<dialog data-first-pass aria-label="First pass" bind:this={dialog} onclose={close}>
 <header><h2>First pass</h2><span>{frames.length} photos · {pending.length} flagged · {deferred.length} deferred</span>
 <button onclick={()=>dialog.close()}>Close</button></header>
 <nav>
 {#if current||complete}<button onclick={()=>{current=null;complete=false}}>Back to groups</button>{/if}
 <button aria-pressed={mode==='pass'} onclick={()=>switchTo('pass')}>Review {frames.length-deferred.length}</button>
 <button aria-pressed={mode==='deferred'} disabled={!deferred.length} onclick={()=>switchTo('deferred')}>Deferred {deferred.length}</button>
 <button aria-pressed={mode==='preset'} disabled={!frames.length} onclick={()=>switchTo('preset')}>Preset selection</button>
 {#if undo}<button disabled={busy} onclick={revert}>Undo ⌘Z</button>{/if}
 {#if needs.length}<button disabled={busy} onclick={analyze}>Analyze {needs.length} missing</button>{/if}
 </nav>
 {#if error}<p role="alert">{error} {#if ids.length}<button onclick={refresh}>Refresh</button>{/if}</p>{/if}
 <div role="status">{busy?'Working…':message}</div>
 {#if mode==='preset'}
 <h3>Event v1 · {frames.length} photos</h3>
 <p>Rank by stars, exposure and focus. Keepers, deferred frames and incomplete measurements stay out of automatic picks.</p>
 <div class="controls" oninput={()=>picks=null}>
 <label>Min. stars<input type="number" min="0" max="5" bind:value={stars}/></label>
 <label>Min. focus<input type="number" min="0" bind:value={focus}/></label>
 <label>Min. exposure<input type="number" min="0" max="1" step=".05" bind:value={exposure}/></label>
 <label>Per group<input type="number" min="1" max="10" bind:value={cap}/></label>
 <label>Destination<select bind:value={destination} onchange={()=>picks=null}>{#each targets as t}<option value={t[0]}>{t[1]}</option>{/each}</select></label>
 <button class="primary" disabled={!destination||busy} onclick={preview}>Preview picks</button>
 </div>
 <details open={!targets.length}><summary>New manual collection</summary><input placeholder="Collection name" bind:value={newName}/>
 <button disabled={!newName.trim()||busy} onclick={()=>run(async()=>{destination=await createCollection(newName.trim());targets=await listCollections();newName='';picks=null;message='Collection created.'})}>Create collection</button></details>
 {#if picks}
 <div class="controls"><h3>{picks.selected_ids.length} picks</h3><button class="primary" disabled={busy||!picks.selected_ids.length} onclick={save}>Add {picks.selected_ids.length} to collection</button></div>
 {#each [...picks.ranked_ids,...ids.filter(id=>!picks?.ranked_ids.includes(id))] as id}
 {@const info=picks.items[id]}
 <div class="result"><img src={thumb(id)} alt=""/><span>{info.rank??'–'} · {filename(id)}</span><strong class:good={info.status==='selected'}>{info.status}</strong><span>{info.reasons.join(', ').replaceAll('_',' ')}</span></div>
 {/each}
 {/if}
 {:else if complete}
 <h3>Review complete</h3><p>Ratings and originals are unchanged.</p>
 {:else if selected&&reference}
 {@const index=queue.findIndex(f=>f.id===current)}
 <div class="controls"><button disabled={index<=0||busy} onclick={()=>move(-1)}>Previous P</button><span>{index+1} of {queue.length}</span><button disabled={index>=queue.length-1||busy} onclick={()=>move(1)}>Next N</button></div>
 {#key selected.id+':'+reference.id}<FirstPassPair pair={[selected,reference]} {assets}/>{/key}
 <div class="controls">
 <button class="primary" disabled={busy} onclick={()=>selected&&change([selected],'keeper',true)}>Keep K</button>
 {#if selected.choice==='deferred'}<button disabled={busy} onclick={()=>selected&&change([selected],'restored',true)}>Restore</button>
 {:else}<button disabled={busy} onclick={()=>selected&&change([selected],'deferred',true)}>Set aside D</button>{/if}
 </div>
 {:else}
 <div class="controls">
 {#if queue.length}<button class="primary" onclick={()=>inspect(queue[0].id)}>Review {queue.length} flags</button>{/if}
 {#if mode==='pass'&&pending.length}<button disabled={busy} onclick={()=>change(pending,'deferred')}>Set aside {pending.length} flagged</button>{/if}
 {#if mode==='deferred'}<button disabled={busy} onclick={()=>change(deferred,'restored')}>Restore all</button>{/if}
 <span>Stored similarity groups · No changes to ratings or originals</span>
 </div>
 {#each groups as [group,rows],index}
 <h3>{group?'Group '+(index+1):'Ungrouped or ambiguous'} · {rows.length}</h3>
 <div class="sheet">
 {#each rows as f (f.id)}
 {@const flag=!!f.warning&&(f.choice==='pending'||f.choice==='deferred')}
 <article>
 <button class:flag disabled={!flag} onclick={()=>inspect(f.id)} title={filename(f.id)}><img alt={filename(f.id)} src={thumb(f.id)}/>
 <small>{filename(f.id)}</small><span>{flag?f.warning:f.choice!=='pending'?f.choice:f.protected??'Review'}</span></button>
 {#if f.choice==='deferred'}<button disabled={busy} onclick={()=>change([f],'restored')}>Restore</button>
 {:else if f.choice==='keeper'}<button disabled={busy} onclick={()=>change([f],'pending')}>Unmark keeper</button>
 {:else if flag}<button disabled={busy} onclick={()=>change([f],'keeper')}>Mark keeper</button>{/if}
 </article>
 {/each}
 </div>
 {/each}
 {/if}
</dialog>
<style>
 dialog{margin:auto;width:min(1160px,96vw);height:92vh;max-height:92vh;box-sizing:border-box;padding:18px;background:var(--surface);color:var(--text);border:1px solid var(--border);border-radius:var(--radius);font:13px/1.45 var(--font);text-align:left;overflow:auto}
 dialog::backdrop{background:color-mix(in srgb,var(--bg) 88%,transparent)}
 header,nav,.controls,.result{display:flex;align-items:center;gap:10px;flex-wrap:wrap;margin-bottom:12px}
 header{justify-content:space-between;border-bottom:1px solid var(--border);padding-bottom:10px}
 h2,h3{margin:0}h3{margin:14px 0 8px}
 dialog :global(button),input,select{background:var(--bg);color:var(--text);border:1px solid var(--border);border-radius:var(--radius);font:inherit;padding:7px 10px;min-height:34px}
 dialog :global(button){cursor:pointer}
 dialog :global(button:disabled){opacity:.55;cursor:default}
 dialog :global(button:hover:not(:disabled)),button[aria-pressed=true]{border-color:var(--blue);color:var(--blue)}
 button.primary{background:var(--blue);color:var(--bg)}
 dialog :global(button.primary:hover:not(:disabled)){color:var(--bg)}
 .sheet{display:grid;grid-template-columns:repeat(auto-fill,minmax(164px,1fr));gap:10px}
 article button{display:block;width:100%;margin-bottom:4px}
 article button:first-child{opacity:1;padding:5px;text-align:left}
 article img{width:100%;height:112px;object-fit:contain;background:var(--bg)}
 small{display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;margin:5px 0}
 .flag{border-color:var(--orange);color:var(--orange)}
 .good,[role=status]{color:var(--green)}
 [role=status]{min-height:22px}
 [role=alert]{color:var(--red)}
 input{display:block;width:100px}select{display:block;max-width:230px}
 .result{border-bottom:1px solid var(--border);margin:0;padding:5px;flex-wrap:nowrap;overflow-wrap:anywhere}
 .result img{width:60px;height:42px;object-fit:contain}
 summary{cursor:pointer}
</style>
