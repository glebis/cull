<script lang="ts">
    import { onMount } from 'svelte';
    import { convertFileSrc } from '@tauri-apps/api/core';
    import { todayPreview, type TodayItem } from '$lib/api';
    let {loadRecent,openToday}:{loadRecent:()=>Promise<TodayItem[]>;openToday:(item?:TodayItem)=>void}=$props();
    const storageKey='cull.home.recent.v1';
    const modifiedFormat=new Intl.DateTimeFormat(undefined,{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});
    let open=$state(false),loading=$state(false),failed=$state(false);
    let items=$state<TodayItem[]>();
    let request=0;
    const filename=(item:TodayItem)=>item.path.split(/[\\/]/).at(-1)||'Media';
    // Native posters are versioned by Today ID. Never resolve an original path here.
    let images=$state<Record<string,string>>({});
    let issues=$state<Record<string,string>>({});
    const visible=new Set<string>();
    const pending=new Map<string,Promise<string>>();
    function pump(){
        for(const id of visible){
            if(pending.size>=2 || !open)break;
            if(images[id] || issues[id] || pending.has(id))continue;
            const job=todayPreview(id,true);
            pending.set(id,job);
            void job.then(path=>{
                if(visible.has(id))images[id]=convertFileSrc(path);
            }).catch(error=>{
                if(!visible.has(id))return;
                issues[id]=/File is in the cloud/i.test(String(error)) ? 'No local preview' :
                    /Not enough (free )?space/i.test(String(error)) ? 'Low disk space' : 'Preview unavailable';
            }).finally(()=>{pending.delete(id);pump()});
        }
    }
    function preview(node:HTMLElement,id:string){
        let alive=true;
        const observer=new IntersectionObserver(entries=>{
            if(!alive)return;
            if(entries.at(-1)?.isIntersecting)visible.add(id);
            else visible.delete(id);
            pump();
        });
        observer.observe(node);
        return {destroy(){alive=false;observer.disconnect();visible.delete(id)}};
    }
    onMount(()=>{
        try{open=localStorage.getItem(storageKey)==='true'}catch{/* optional preference */}
        if(open)void refresh();
        return ()=>{request++};
    });
    async function refresh(){
        const token=++request;
        loading=true;failed=false;
        try{
            const next=await loadRecent();
            if(request!==token)return;
            items=next;
            const retained=new Set(next.map(item=>item.id));
            for(const id of Object.keys(images))if(!retained.has(id))delete images[id];
            for(const id of visible)if(!retained.has(id))visible.delete(id);
            issues={};
            pump();
        }catch{
            if(request===token)failed=true;
        }finally{
            if(request===token)loading=false;
        }
    }
    function toggle(){
        open=!open;
        try{localStorage.setItem(storageKey,String(open))}catch{/* optional preference */}
        if(!open){request++;loading=false;visible.clear()}
        else if(!items || failed)void refresh();
    }
</script>

<section class="recent" aria-label="Recent items on the first screen">
    <div class="top">
        <button class="toggle" type="button" aria-expanded={open} aria-controls="home-recent-items" onclick={toggle}>
            <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" class:expanded={open}><path d="M4 2.5 7.5 6 4 9.5"/></svg>
            Recent items
        </button>

    </div>
    <div id="home-recent-items" hidden={!open}>
        {#if open}
            <div class="note"><span>Recently modified · Codex media</span>{#if items?.length}<button type="button" onclick={()=>void refresh()} disabled={loading} title="Check for changes and retry unavailable previews">{loading?'Checking…':items.some(item=>issues[item.id])?'Retry previews':'Refresh recent'}</button>{/if}</div>
            {#if loading&&!items?.length}<p role="status">Checking recent items…</p>
            {:else if failed&&!items?.length}<p role="status">Couldn’t load recent items. <button type="button" onclick={()=>void refresh()}>Try again</button></p>
            {:else if items?.length}
                {#if failed}<p role="status">Refresh failed. Showing the last results.</p>{/if}
                <ul>
                    {#each items as item (item.id)}
                        <li><button type="button" onclick={()=>openToday(item)} title={filename(item)}
                            aria-label={[filename(item),item.cloud?'In iCloud':'',issues[item.id],modifiedFormat.format(item.modified)].filter(Boolean).join(' · ')}>
                            <span class="poster" use:preview={item.id}>
                                {#if images[item.id]}
                                    <img alt="" src={images[item.id]} decoding="async"
                                        onload={e=>{const im=e.currentTarget as HTMLImageElement;im.classList.toggle('tall',!item.video && im.naturalHeight>3*im.naturalWidth)}}
                                        onerror={()=>{delete images[item.id];issues[item.id]='Preview unavailable'}} />
                                {:else}
                                    <span>{issues[item.id]??'Loading…'}</span>
                                {/if}
                            </span>
                            <span class="filename">{filename(item)}</span>
                            <span class="meta">{item.cloud?'In iCloud · ':item.video?'Video · ':''}<time datetime={new Date(item.modified).toISOString()}>{modifiedFormat.format(item.modified)}</time></span>
                        </button></li>
                    {/each}
                </ul>
            {:else}<p role="status">No recent Codex media found.</p>{/if}
        {/if}
    </div>
</section>
<style>
    .recent {padding:8px 16px 10px;flex-shrink:0;max-height:46%;overflow:auto;color:var(--text)}
    .top,.note {display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:4px 12px}
    button {border:0;background:transparent;color:inherit;font:inherit;cursor:pointer;padding:6px 2px;text-align:left}
    button:hover {color:var(--blue)}
    button:focus-visible {outline:2px solid var(--blue);outline-offset:1px}
    button:disabled {opacity:.55;cursor:default}
    .toggle {display:inline-flex;align-items:center;gap:6px;font-weight:600}
    .expanded {transform:rotate(90deg)}
    .recent{font:13px -apple-system,BlinkMacSystemFont,Arial,sans-serif;padding:0 16px 8px}
    .toggle{font-weight:500;color:var(--text-caption)}
    .note,p,.meta {color:var(--text-caption);font-size:12px}
    .note {min-height:28px}
    p {margin:5px 0}
    p button,.note button {color:var(--blue)}
    #home-recent-items {container-type:inline-size}
    ul {display:grid;grid-template-columns:repeat(6,minmax(0,1fr));gap:12px 10px;margin:4px 0;padding:0;list-style:none}
    @container (width < 920px) {ul {grid-template-columns:repeat(3,minmax(0,1fr))}}
    @container (width < 515px) {ul {grid-template-columns:repeat(2,minmax(0,1fr))}}
    @container (width < 320px) {ul {grid-template-columns:1fr}}
    li {min-width:0}
    li button {display:grid;grid-template-columns:minmax(0,1fr);gap:2px;width:100%;padding:0}
    .poster {display:grid;place-items:center;width:100%;aspect-ratio:3/2;max-height:188px;background:var(--surface);overflow:hidden;border-radius:4px;margin-bottom:3px;color:var(--text-caption);font-size:12px;position:relative}
    .poster img {position:absolute;inset:0;width:100%;height:100%;object-fit:contain}
    .poster img:global(.tall) {object-fit:cover;object-position:top}
    li button:hover .poster {outline:1px solid var(--text-caption)}
    .filename {overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:100%}
</style>
