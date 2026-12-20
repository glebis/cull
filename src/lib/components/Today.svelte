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
    let panel=$state<'preview'|'picks'|'share'>('preview');
    let looking=$state(false);
    let videosOnly=$state(false);
    let primary=$derived(related[0]);
    const evidenceText = {
        verified:'Verified file · checksum matches',
        reply:'Exact file linked in reply',
        reference:'Exact path mentioned',
        folder:'Related chat · same folder'
    };
    function switchPanel(next:typeof panel){
        if(next!=='preview')player?.pause();
        panel=next;
    }
    function openChat(){
        if(current?.thread)return todayChat(active);
        if(primary && (primary.evidence!=='folder'||related.length===1))return todayChat(active,primary.id);
        status=looking?'Finding the chat…':related.length?'Choose a related chat':'No matching chat';
        return Promise.resolve();
    }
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
    let items=$derived(visible(feed.items,day,search,generated).filter(i=>!videosOnly||i.video));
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
        day=dayKey(new Date()); search='';generated=false;videosOnly=false;panel='preview';active='';source='';draft=undefined;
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
        active=id;source='';related=[];panel='preview';looking=!item.generated;
        if(!item.generated)void todayRelated(id).then(rows=>{if(id===active)related=rows}).catch(()=>{}).finally(()=>{if(id===active)looking=false});
        status='Preparing preview…';
        const path=await todayPreview(id,false);
        if(!dialog.open||active!==id)return;
        source=url(path);status=item.video?'Muted review copy':'Review copy';
        await tick();if(play)await player?.play();
    }
    async function prepare(){
        switchPanel('share');draft=undefined;status='Preparing review copies…';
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
            case 'today':day=dayKey(new Date());search='';generated=false;videosOnly=false;await refresh();break;
            case 'keep':case 'drop':case 'first':change(changeSet(picks,a.kind,a.ids));break;
            case 'undo': {const prev=undo.pop();if(prev){sets[name]=prev;draft=undefined;save();status='Undone'}else status='Nothing to undo';break}
            case 'play':case 'open':await inspect(a.ids[0],a.kind==='play');break;
            case 'chat':await openChat();break;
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
                catch(e){node.alt=String(e).includes('iCloud')?'In iCloud':'Preview unavailable'}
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
        <h2>Media</h2>
        <button onclick={()=>{day=dayKey(new Date());search='';generated=false;videosOnly=false}}>Today</button>
        <input aria-label="Review date" type="date" bind:value={day}/>
        <button onclick={()=>day=''} aria-pressed={!day}>All dates</button>
        <input type="search" aria-label="Search folders or chat titles" placeholder="Folder or chat" bind:value={search}/>
        <button aria-pressed={videosOnly} onclick={()=>{videosOnly=!videosOnly;generated=false}}>Videos</button>
        <button aria-pressed={generated} onclick={()=>{generated=!generated;videosOnly=false}}>Codex images</button>
        <button disabled={busy||scanning} onclick={()=>run(refresh)}>{scanning?"Scanning…":"Refresh"}</button>
        <button class="end" onclick={()=>dialog.close()}>Close</button>
    </header>
    <details>
        <summary>Sources · {feed.folders.length+2} folders{feed.skipped?" · "+feed.skipped+" unavailable":""}</summary>
        Scans local modification dates every 30 seconds while open. Folder files may include inputs. For a selected project file, Cull checks local Codex replies and tool records for matching paths. Only references stay in memory. Folder suggestions are approximate.
        {#each feed.folders as path}
            <p>{path} <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(path);await refresh()})}>Stop watching</button></p>
        {/each}
        <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(null);await refresh()})}>Add folder</button>
    </details>
    <form onsubmit={e=>{e.preventDefault();void run(()=>execute(grid.map(i=>i.id)))}}>
        <button type="button" class:live={recording} disabled={finishing||busy} onclick={mic}>{recording?'Stop listening':finishing?'Finishing…':'Speak · ⌥ Space'}</button>
        <select aria-label="Speech language" bind:value={locale} onchange={save}><option value="en-US">EN</option><option value="ru-RU">RU</option></select>
        <input class="command" disabled={busy} aria-label="Media command" bind:value={input} placeholder="Keep 2 and 5 · Play 3 · Note, good intro · Put 5 first · Prepare share" />
        <button disabled={busy||recording||finishing}>Run</button>
        <button type="button" disabled={!undo.length||busy} onclick={()=>{input='undo';void run(()=>execute([]))}}>Undo</button>
    </form>
    <div role="status">{items.length} files · {status}</div>
    <div class="columns">
        <section aria-label="Numbered media">
            <div class="grid">
                {#each grid as item,n (item.id)}
                    <article class:selected={active===item.id} class:kept={picks.includes(item.id)}>
                        <button class="card" title={item.path} disabled={busy} aria-label={'Open '+(n+1)+' '+base(item.path)} onclick={()=>run(()=>inspect(item.id))}>
                            <img use:poster={item.id} alt=""/>
                            <strong>{n+1}</strong> {item.video?'Clip':item.generated?'Codex':'Folder'} · {time(item.modified)}
                            <span>{base(item.path)}</span>
                        </button>
                        <button aria-pressed={picks.includes(item.id)} aria-label={'Keep '+(n+1)} onclick={()=>change(changeSet(picks,picks.includes(item.id)?'drop':'keep',[item.id]))}>{picks.includes(item.id)?'Kept':'Keep'}</button>
                        {#if item.thread}<button class="chat" title={item.title??''} aria-label={'Open chat for '+(n+1)+' '+item.title} onclick={()=>run(()=>todayChat(item.id))}>Chat ↗</button>{/if}
                    </article>
                {/each}
            </div>
            {#if !items.length&&!busy}<p>No matching files. Try another date or add a source folder.</p>{/if}
            {#if limit<items.length}<button onclick={()=>limit+=48}>Show more</button>{/if}
        </section>
        <section class="inspector" aria-label="Selection and sharing">
            <nav aria-label="Review tools">
                <button aria-pressed={panel==='preview'} onclick={()=>switchPanel('preview')}>Preview</button>
                <button aria-pressed={panel==='picks'} onclick={()=>switchPanel('picks')}>Picks · {picks.length}</button>
                <button aria-pressed={panel==='share'} onclick={()=>switchPanel('share')}>Share</button>
            </nav>
            <div hidden={panel!=='preview'}>
            {#if current}
                {#key current.id}
                <div class="stage">
                    {#if source && current.video}
                        <video controls muted playsinline bind:this={player} src={source} aria-label="Review clip"></video>
                    {:else if source}<img src={source} alt={base(current.path)}/>
                    {:else}<p>{busy?'Preparing preview…':'Preview unavailable'}</p>{/if}
                </div>
                <div class="filename">
                    <h3 title={current.path}>{base(current.path)}</h3>
                    <button class="plain" aria-label="Reveal in Finder" onclick={()=>run(()=>revealItemInDir(current!.path))}>Finder ↗</button>
                </div>
                <details class="location">
                    <summary>{current.path.split('/').at(-2)} · {time(current.modified)}</summary>
                    <p>{current.path}</p>
                </details>
                {#if looking}
                    <p>Finding the chat…</p>
                {:else if current.thread || primary}
                    <div class="origin">
                        <div class="eyebrow" class:verified={primary?.evidence==='verified'}>
                            {current.thread?'Created in this chat':evidenceText[primary.evidence]}
                        </div>
                        <div class="title" title={current.title||primary?.title||''}>{current.title||primary?.title||'Untitled chat'}</div>
                        <button class="open-chat" disabled={busy} onclick={()=>run(()=>current?.thread?todayChat(active):todayChat(active,primary.id))}>
                            {primary?.evidence==='folder'?'Open related chat':'Open in Codex'} ↗
                        </button>
                        {#if related.length>1}
                            <details>
                                <summary>{related.length-1} more {primary.evidence==='folder'?'related chats':'file matches'}</summary>
                                {#each related.slice(1) as chat}
                                    <button class="alternate" title={chat.title} onclick={()=>run(()=>todayChat(active,chat.id))}>{chat.title||'Untitled chat'} ↗</button>
                                {/each}
                            </details>
                        {/if}
                    </div>
                {:else}<p>No local chat found</p>{/if}
                {#each notes[active]??[] as note}
                    <p><button onclick={()=>{if(player)player.currentTime=note.at}}>{note.at.toFixed(1)} s</button> {note.text}</p>
                {/each}
                {/key}
            {:else}
                <p class="hint">Select a file to preview it and find its Codex chat.</p>
            {/if}
            </div>
            {#if panel==='picks'}
            <h3>Active collection</h3>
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
            {:else if panel==='share'}
            <h3>{name} · {picks.length} selected</h3>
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
            {/if}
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
    .columns {display:grid;grid-template-columns:minmax(0,1fr) minmax(300px,34%);gap:16px;min-height:0;flex:1}
    section,dialog>details {overflow:auto}
    details:not([open]) {flex-shrink:0}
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
    article.selected {outline:2px solid var(--blue);outline-offset:-2px}
    .inspector {min-width:0;padding-right:4px}
    nav {display:flex;gap:12px;border-bottom:1px solid var(--border);margin-bottom:12px}
    nav button,.plain,.alternate {background:transparent;border:0;color:var(--text-secondary)}
    nav button {padding:8px 2px;border-radius:0;border-bottom:2px solid transparent}
    nav button[aria-pressed=true] {color:var(--text);border-color:var(--blue)}
    .stage {display:grid;place-items:center;min-height:120px}
    .stage img,.stage video {max-height:40vh}
    .filename {display:flex;align-items:center;justify-content:space-between;gap:8px;margin-top:8px}
    .filename h3 {white-space:nowrap;overflow:hidden;text-overflow:ellipsis;font-size:14px}
    .plain {flex:none;color:var(--blue);padding-right:0}
    .location,.eyebrow {color:var(--text-secondary);font-size:12px}
    .origin,.hint {border-top:1px solid var(--border);margin-top:16px;padding:16px 0}
    .verified {color:var(--green)}
    .title {display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;line-clamp:2;overflow:hidden;overflow-wrap:anywhere;line-height:1.55;margin:6px 0 12px}
    .open-chat {background:var(--blue);border-color:var(--blue);color:var(--bg);font-weight:600;padding:9px 14px}
    .open-chat:hover {background:var(--text);color:var(--bg)}
    .origin details {margin-top:12px}
    .alternate {text-align:left;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;display:block;width:100%;padding:8px 0}
</style>
