<script lang="ts">
    import { onMount } from 'svelte';
    import type { TodayItem } from '$lib/api';
    let {loadRecent,openToday}:{loadRecent:()=>Promise<TodayItem[]>;openToday:(item?:TodayItem)=>void}=$props();
    const storageKey='cull.home.recent.v1';
    const modifiedFormat=new Intl.DateTimeFormat(undefined,{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});
    let open=$state(false),loading=$state(false),failed=$state(false);
    let items=$state<TodayItem[]>();
    let request=0;
    const filename=(item:TodayItem)=>item.path.split(/[\\/]/).at(-1)||'Media';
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
            if(request===token)items=next;
        }catch{
            if(request===token)failed=true;
        }finally{
            if(request===token)loading=false;
        }
    }
    function toggle(){
        open=!open;
        try{localStorage.setItem(storageKey,String(open))}catch{/* optional preference */}
        if(open&&!items&&!loading)void refresh();
    }
</script>

<section class="recent" aria-label="Recent items on the first screen">
    <div class="top">
        <button class="toggle" type="button" aria-expanded={open} aria-controls="home-recent-items" onclick={toggle}>
            <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" class:expanded={open}><path d="M4 2.5 7.5 6 4 9.5"/></svg>
            Recent items
        </button>
        <button class="today-link" type="button" onclick={()=>openToday()}>Open Today <span aria-hidden="true">→</span></button>
    </div>
    <div id="home-recent-items" hidden={!open}>
        {#if open}
            <div class="note"><span>Recently modified · Codex media</span>{#if items?.length}<button type="button" onclick={()=>void refresh()} disabled={loading}>Refresh recent</button>{/if}</div>
            {#if loading}<p role="status">Checking recent items…</p>
            {:else if failed}<p role="status">Couldn’t load recent items. <button type="button" onclick={()=>void refresh()}>Try again</button></p>
            {:else if items?.length}
                <ul>
                    {#each items as item (item.id)}
                        <li><button type="button" onclick={()=>openToday(item)} title={filename(item)}>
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
    .today-link {color:var(--blue)}
    .note,p,.meta {color:var(--text-caption);font-size:12px}
    .note {min-height:28px}
    p {margin:5px 0}
    p button,.note button {color:var(--blue)}
    ul {display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,240px),1fr));gap:4px 12px;margin:2px 0 0;padding:0;list-style:none}
    li {min-width:0}
    li button {display:grid;gap:2px;width:100%;padding:6px 8px;background:var(--surface);border-radius:3px}
    .filename,.meta {overflow:hidden;text-overflow:ellipsis;white-space:nowrap;max-width:100%}
</style>
