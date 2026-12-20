<script lang="ts">
    import { onDestroy, tick } from 'svelte';
    import { convertFileSrc } from '@tauri-apps/api/core';
    import { listen, type UnlistenFn } from '@tauri-apps/api/event';
    import { revealItemInDir } from '@tauri-apps/plugin-opener';
    import { todayScan,todayPreview,todayPrepare,todayShare,todayChat,todayFolder,startDictation,stopDictation,
        type TodayFeed,type TodayDraft,todayRelated,type RelatedChat } from '../api';
    import { changeSet,dayKey,visible,parseAction } from '../today';

    let dialog: HTMLDialogElement;
    let feed=$state<TodayFeed>({items:[],folders:[],skipped:0});
    let day=$state(dayKey(new Date())), search=$state(''), generated=$state(false);
    let status=$state(''), input=$state(''), busy=$state(false), limit=$state(48);
    let scanning=$state(false), related=$state<RelatedChat[]>([]);
    let active=$state(''), source=$state(''), player=$state<HTMLVideoElement>();
    let draft=$state<TodayDraft>(), name=$state('Picks'), newName=$state('');
    let sets=$state<Record<string,string[]>>({Picks:[]});
    let history=$state<{set:string;at:string;path:string}[]>([]);
    let notes=$state<Record<string,{at:number;text:string}[]>>({});
    let undo=$state<string[][]>([]);
    let recording=$state(false), finishing=$state(false), locale=$state('en-US');
    let timer:ReturnType<typeof setInterval>,timeout:ReturnType<typeof setTimeout>;
    let listeners:UnlistenFn[]=[];
    let micVersion=0;
    const key='cull.today.v1';
    const base=(s:string)=>s.split('/').pop();
    const url=(s:string)=>convertFileSrc(s);
    const time=(ts:number)=>new Date(ts).toLocaleTimeString('en-GB',{hour:'2-digit',minute:'2-digit'});
    let items=$derived(visible(feed.items,day,search,generated));
    let index=$derived(new Map(feed.items.map(i=>[i.id,i])));
    let current=$derived(index.get(active));
    let picks=$derived(sets[name]??[]);
    let grid=$derived(items.slice(0,limit));
    let frozen:string[]=[];
    let savedContext='';
    let holding=false;
    const context=()=>JSON.stringify([grid.map(i=>i.id),active,name,picks]);

    function save(){
        try{localStorage.setItem(key,JSON.stringify({name,sets,history,notes,locale}));}
        catch{status='Storage full. Changes are temporary.'}
    }
    function selectSet(next:string){
        if(!next || Object.hasOwn(Object.prototype,next))return;
        if(!Object.hasOwn(sets,next)) sets[next]=[];
        name=next; newName=''; undo=[]; draft=undefined; save();
    }
    function change(next:string[]){
        undo=[...undo.slice(-29),[...picks]];
        sets[name]=next; draft=undefined; status=next.length+' in '+name;save();
    }
    async function run(task:()=>Promise<void>){
        if(busy)return;
        busy=true;
        try{await task()}catch(e){status=String(e)}finally{busy=false}
    }
    async function refresh(){
        if(scanning)return;
        scanning=true;
        try{
            const next=await todayScan();
            if(dialog.open){
                feed=next;
                if(active&&!index.has(active)){active='';source='';related=[]}
            }
        }finally{scanning=false}
    }
    function background(){
        if(!recording&&!finishing&&!busy&&!draft&&!document.hidden&&dialog.open)
            void refresh().catch(e=>status=String(e));
    }
    async function show(){
        const previous=JSON.parse(localStorage.getItem(key)??'null');
        if(previous)({name,sets,history,notes,locale}=previous);
        day=dayKey(new Date()); search='';generated=false;active='';source='';draft=undefined;
        dialog.showModal();
        status='Scanning local files…';
        if(!scanning)await run(async()=>{feed=await todayScan(true);status='Recent files · '+time(Date.now())});
        if(dialog.open){
            background();
            timer=setInterval(background,30000);
        }
    }
    function resetMic(){
        micVersion++;clearTimeout(timeout);
        if(recording)void stopDictation().catch(()=>{});
        recording=false;finishing=false;
        for(const unlisten of listeners)unlisten();
        listeners=[];
    }
    function close(){
        clearInterval(timer);resetMic();player?.pause(); source='';active='';draft=undefined;
    }
    onDestroy(close);
    async function mic(){
        if(recording){
            recording=false;finishing=true;
            timeout=setTimeout(()=>{resetMic();status='No final transcript. Check the command and press Run.'},3500);
            try{await stopDictation()}catch(e){resetMic();status=String(e)}
            return;
        }
        if(finishing||busy)return;
        const version=++micVersion;
        player?.pause(); frozen=grid.map(i=>i.id);savedContext=context();input='';
        try{
            listeners.push(await listen<{message:string}>('today-dictation-error',e=>{resetMic();status=e.payload.message}));
            listeners.push(await listen<{text:string;is_final:boolean}>('today-dictation-result',e=>{
                if(!recording&&!finishing)return;
                input=e.payload.text;
                if(!e.payload.is_final)return;
                resetMic();
                if(savedContext!==context()){status='View changed. Check numbers and run again.';return}
                void run(()=>execute(frozen));
            }));
            if(!dialog.open||version!==micVersion){resetMic();return}
            recording=true;
            await startDictation(locale,true);
            if(!dialog.open||version!==micVersion)void stopDictation().catch(()=>{});
        }catch(e){recording=false;resetMic();status=String(e)}
    }
    async function inspect(id:string,play=false){
        const item=index.get(id);
        if(!item)throw Error('Missing file');
        active=id;source='';related=[];
        if(!item.generated)void todayRelated(id).then(rows=>{if(id===active)related=rows}).catch(()=>{});
        status='Preparing preview…';
        const path=await todayPreview(id,false);
        if(!dialog.open||active!==id)return;
        source=url(path);status=item.video?'Muted review copy':'Review copy';
        await tick();if(play)await player?.play();
    }
    async function prepare(){
        draft=undefined;status='Preparing review copies…';
        const ids=[...picks], set=name;
        const result=await todayPrepare(ids);
        if(dialog.open&&set===name&&JSON.stringify(ids)===JSON.stringify(picks)){
            draft=result;status='Review every copy before sharing.';player?.pause();
        }
    }
    async function execute(ids:string[]){
        const a=parseAction(input,ids);
        if(!a){status='Unrecognized command or hidden number. Nothing changed.';return}
        input='';
        switch(a.kind){
            case 'today':day=dayKey(new Date());search='';generated=false;await refresh();break;
            case 'keep':case 'drop':case 'first':change(changeSet(picks,a.kind,a.ids));break;
            case 'undo': {const prev=undo.pop();if(prev){sets[name]=prev;draft=undefined;save();status='Undone'}else status='Nothing to undo';break}
            case 'play':case 'open':await inspect(a.ids[0],a.kind==='play');break;
            case 'chat':await todayChat(active);break;
            case 'prepare':await prepare();break;
            case 'pause':player?.pause();break;
            case 'resume':await player?.play();break;
            case 'back':if(player)player.currentTime=Math.max(0,player.currentTime-2);break;
            case 'note':
                if(!current){status='Open an item first';return}
                (notes[active]??=[]).push({text:a.text,at:player?.currentTime??0});
                status='Private note saved';save();break;
        }
    }
    function shortcut(e:KeyboardEvent){
        if(!dialog?.open)return;
        if(e.key==='Escape'&&(recording||finishing)){e.preventDefault();resetMic();input='';status='Cancelled'}
        if(e.altKey&&e.code==='Space'){e.preventDefault();if(!e.repeat&&!recording&&!busy&&!finishing){holding=true;void mic()}}
    }
    // Render only cards near the viewport. Bound parallel native decodes.
    let pending=Promise.resolve();
    function poster(node:HTMLImageElement,id:string){
        let alive=true;
        const observer=new IntersectionObserver(entries=>{
            if(!entries.some(e=>e.isIntersecting))return;
            observer.disconnect();
            pending=pending.then(async()=>{
                if(!alive||!dialog.open)return;
                try{const p=await todayPreview(id,true);if(alive)node.src=url(p)}
                catch{node.alt='Preview unavailable'}
            });
        });
        observer.observe(node);
        return {destroy(){alive=false;observer.disconnect()}};
    }
</script>

<svelte:window onkeydown={shortcut} onkeyup={e=>{if(e.code==='Space'&&holding){holding=false;if(recording)void mic();else resetMic()}}} />
<button class="launch" onclick={show}>Today <span>Media review</span></button>
<dialog bind:this={dialog} data-today aria-label="Today media review" onclose={close}>
    <header>
        <h2>Today</h2>
        <button onclick={()=>{day=dayKey(new Date());search='';generated=false}}>Today</button>
        <input aria-label="Review date" type="date" bind:value={day}/>
        <button onclick={()=>day=''} aria-pressed={!day}>All dates</button>
        <input type="search" aria-label="Search folders or chat titles" placeholder="Folder or chat" bind:value={search}/>
        <label><input type="checkbox" bind:checked={generated}/> Codex images only</label>
        <button disabled={busy||scanning} onclick={()=>run(refresh)}>{scanning?"Scanning…":"Refresh"}</button>
        <button class="end" onclick={()=>dialog.close()}>Close</button>
    </header>
    <details>
        <summary>Sources · Codex images, Codex projects and {feed.folders.length} added folders · {feed.skipped} unavailable</summary>
        Scans local modification dates every 30 seconds while open. Folder files may include inputs. Direct links use the local session index. Open a folder item to see chats from its nearest matching project. They may not have created the file.
        {#each feed.folders as path}
            <p>{path} <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(path);await refresh()})}>Stop watching</button></p>
        {/each}
        <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(null);await refresh()})}>Add folder</button>
    </details>
    <form onsubmit={e=>{e.preventDefault();void run(()=>execute(grid.map(i=>i.id)))}}>
        <button type="button" class:live={recording} disabled={finishing||busy} onclick={mic}>{recording?'Stop listening':finishing?'Finishing…':'Speak · ⌥ Space'}</button>
        <select aria-label="Speech language" bind:value={locale} onchange={save}><option value="en-US">EN</option><option value="ru-RU">RU</option></select>
        <input class="command" aria-label="Media command" bind:value={input} placeholder="Keep 2 and 5 · Play 3 · Note, good intro · Put 5 first · Prepare share" />
        <button disabled={busy||recording||finishing}>Run</button>
        <button type="button" disabled={!undo.length||busy} onclick={()=>{input='undo';void run(()=>execute([]))}}>Undo</button>
    </form>
    <div role="status">{items.length} files · {status}</div>
    <div class="columns">
        <section aria-label="Numbered media">
            <div class="grid">
                {#each grid as item,n (item.id)}
                    <article class:kept={picks.includes(item.id)}>
                        <button class="card" title={item.path} disabled={busy} aria-label={'Open '+(n+1)+' '+base(item.path)} onclick={()=>run(()=>inspect(item.id))}>
                            <img use:poster={item.id} alt=""/>
                            <strong>{n+1}</strong> {item.video?'Clip':item.generated?'Codex':'Folder'} · {time(item.modified)}
                            <span>{base(item.path)}</span>
                        </button>
                        <button aria-pressed={picks.includes(item.id)} aria-label={'Keep '+(n+1)} onclick={()=>change(changeSet(picks,picks.includes(item.id)?'drop':'keep',[item.id]))}>{picks.includes(item.id)?'Kept':'Keep'}</button>
                        {#if item.thread}<button class="chat" title={item.title??''} aria-label={'Open chat for '+(n+1)+' '+item.title} onclick={()=>run(()=>todayChat(item.id))}>{item.title||'Open chat'}</button>{/if}
                    </article>
                {/each}
            </div>
            {#if !items.length&&!busy}<p>No matching files. Try another date or add a source folder.</p>{/if}
            {#if limit<items.length}<button onclick={()=>limit+=48}>Show more</button>{/if}
        </section>
        <section aria-label="Selection and sharing">
            {#if current}
                {#if source && current.video}
                    <video controls muted playsinline bind:this={player} src={source} aria-label="Review clip"></video>
                {:else if source}<img src={source} alt={base(current.path)}/>{/if}
                <p>{current.path}</p>
                <button onclick={()=>run(()=>revealItemInDir(current!.path))}>Reveal</button>
                {#if current.thread}<button onclick={()=>run(()=>todayChat(active))}>Open chat</button>{/if}
                {#if related.length}
                    <details open>
                        <summary>Related chats · same project folder</summary>
                        {#each related as chat}
                            <button onclick={()=>run(()=>todayChat(active,chat.id))}>{chat.title||'Untitled chat'}</button>
                        {/each}
                    </details>
                {/if}
                {#each notes[active]??[] as note}
                    <p><button onclick={()=>{if(player)player.currentTime=note.at}}>{note.at.toFixed(1)} s</button> {note.text}</p>
                {/each}
            {/if}
            <h3>Collection · {picks.length}</h3>
            <select aria-label="Active collection" value={name} onchange={e=>selectSet(e.currentTarget.value)}>
                {#each Object.keys(sets) as set}<option>{set}</option>{/each}
            </select>
            <input aria-label="Collection name" placeholder="New collection" bind:value={newName}/>
            <button disabled={!newName.trim()} onclick={()=>selectSet(newName.trim())}>Create</button>
            {#each picks as id,n (id)}
                <div class="row">
                    <button class="chat" disabled={!index.has(id)||busy} onclick={()=>run(()=>inspect(id))}>{n+1}. {base(index.get(id)?.path??'Unavailable')}</button>
                    <button disabled={!n} aria-label={'Move pick '+(n+1)+' up'} onclick={()=>{const next=[...picks];next.splice(n,1);next.splice(n-1,0,id);change(next)}}>↑</button>
                    <button aria-label={'Remove pick '+(n+1)} onclick={()=>change(picks.filter(i=>i!==id))}>Remove</button>
                </div>
            {/each}
            <h3>Shares</h3>
            <button disabled={!picks.length||busy} onclick={()=>run(prepare)}>Prepare share</button>
            <p>Numbered JPEGs and full-length muted MP4s. Private notes and chat links stay here. Copies remain on this Mac.</p>
            {#if draft}
                {#each draft.paths as path}
                    <p>{base(path)}</p>
                    {#if path.endsWith('.mp4')}<video controls muted src={url(path)} aria-label={base(path)}></video>
                    {:else}<img src={url(path)} alt={base(path)}/>{/if}
                {/each}
                <button disabled={busy} onclick={()=>run(async()=>{
                    const copy=draft!, set=name;
                    await todayShare(copy.key);
                    history=[{set,at:new Date().toLocaleString('en-GB'),path:copy.paths[0]},...history];save();
                })}>Open share sheet · {draft.paths.length}</button>
            {/if}
            {#each history as h}
                <p>{h.at} · {h.set} · Picker opened <button onclick={()=>run(()=>revealItemInDir(h.path))}>Show copies</button></p>
            {/each}
        </section>
    </div>
</dialog>

<style>
    .launch,dialog {color:var(--text);background:var(--bg);font:inherit}
    .launch {display:flex;justify-content:space-between;width:100%;padding:var(--spacing);color:var(--blue)}
    dialog {width:96vw;height:94vh;border:1px solid var(--border);border-radius:var(--radius);padding:16px}
    dialog[open] {display:flex;flex-direction:column;gap:var(--spacing)}
    header,form,.row {display:flex;align-items:center;gap:var(--spacing);flex-wrap:wrap}
    h2,h3 {font-weight:500;margin:8px 0}
    h2 {margin-right:12px}
    .end {margin-left:auto}
    button,input,select {background:var(--surface);color:var(--text);border:1px solid var(--border);border-radius:var(--radius);font:inherit;padding:6px;max-width:100%}
    button,summary {cursor:pointer}
    button:hover,button[aria-pressed=true],.kept {border-color:var(--blue);color:var(--blue)}
    :focus-visible {outline:2px solid var(--blue)}
    button:disabled {opacity:.55}
    .live {color:var(--red)}
    .command {flex:1}
    .columns {display:grid;grid-template-columns:minmax(0,1fr) minmax(290px,32%);gap:16px;min-height:0;flex:1}
    section,details {overflow:auto}
    section:last-child {border-left:1px solid var(--border);padding-left:12px}
    .grid {display:grid;grid-template-columns:repeat(auto-fill,minmax(175px,1fr));gap:var(--spacing)}
    article {min-width:0;border:1px solid var(--border);padding:4px;border-radius:var(--radius)}
    .card {display:block;width:100%;text-align:left;border:none;margin-bottom:4px}
    img,video {display:block;width:100%;object-fit:contain;max-height:36vh}
    .card img {height:140px;margin-bottom:8px}
    strong {color:var(--blue);margin-right:6px}
    .chat,span {overflow:hidden;white-space:nowrap;text-overflow:ellipsis;vertical-align:middle}
    .chat {max-width:64%;color:var(--blue)}
    .row {flex-wrap:nowrap;margin-top:6px}
    .row .chat {flex:1;text-align:left}
    span {display:block}
    p,span,summary,[role=status] {color:var(--text-secondary);overflow-wrap:anywhere;line-height:1.55}
</style>
