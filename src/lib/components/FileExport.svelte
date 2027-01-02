<script lang="ts">
    import { onMount, onDestroy } from 'svelte';
    import { get } from 'svelte/store';
    import { convertFileSrc } from '@tauri-apps/api/core';
    import { activeCollection, activeSession, activeSmartCollection, collections, images, selectedIds, showRejected, exportFolderSmartCollection } from '$lib/stores';
    import { currentLibraryScope, type LibraryScope } from '$lib/library-scope';
    import { listImageIdsForScope } from '$lib/embedding-scope';
    import { safeAssetPreviewPath } from '$lib/view-utils';
    import { chooseFileExportFolder, previewFileExport, runFileExportNext, retryFileExport, latestFileExportReceipt, revealFileExport, groupExportPaths, displayBytes, type Destination, type FileExportReceipt } from '$lib/file-export-api';
    let { modal=false, onclose, onproof }:{modal?:boolean;onclose?:()=>void;onproof?:()=>void}=$props();
    let ids=$state<string[]>([]), scope=$state(''), collection=$state<string|null>(null), session=$state<string|null>(null);
    let alternative=$state<LibraryScope|null>(null), alternativeName=$state('');
    let destination=$state<Destination|null>(null), template=$state(''), naming=$state('{name}'), job=$state('');
    let plan=$state<FileExportReceipt|null>(null), latest=$state<FileExportReceipt|null>(null);
    let busy=$state(false), running=$state(false), stopping=$state(false), attempted=$state(false), details=$state(false), error=$state('');
    let destroyed=false;
    const cards=$derived($images.filter(i=>ids.includes(i.image.id)).slice(0,8));
    const groups=$derived(groupExportPaths(plan?.rows??[]));
    const canExport=$derived(!!plan && !plan.failed && !plan.blocked && plan.ready>0 && !running && !busy);
    const tokens=[
        ['Source session','{source_session}'], ['Session','{session}'],['Collection','{collection}'],['Source folder','{source_folder}'],
        ['Capture date','{capture_date:yyyyMMdd}'],['Session date','{session_date:yyyyMMdd}'],['Export date','{export_date:yyyyMMdd}'],
        ['Format','{format}'],['Recipe','{recipe}'],['Job','{job}'],
    ];
    function sourceName(s:LibraryScope){
        switch(s.type){
            case 'collection':return get(collections).find(c=>c[0]===s.id)?.[1]??get(activeSession)?.name??'collection';
            case 'smart':return get(activeSmartCollection)?.name??'smart collection';
            case 'folder':return s.path.split('/').filter(Boolean).at(-1)??'folder';
            case 'referenced_folder':return s.relative_path||'referenced folder';
            case 'import_batch':return 'import batch';
            case 'detected_class':return s.class_name;
            case 'filtered':return 'filtered images';
            default:return 'library';
        }
    }
    async function resolveScope(s:LibraryScope, label:string){
        busy=true;error='';plan=null;
        try{
            const next=await listImageIdsForScope(s);
            if(destroyed)return;
            ids=[...new Set(next)];scope=label;
            if(!ids.length)error='No available images in this scope.';
        }catch(e){if(!destroyed)error=String(e)}
        finally{busy=false}
    }
    onMount(()=>{
        const smart=modal?get(exportFolderSmartCollection):null;
        const current=currentLibraryScope();
        const active=get(activeSession);
        if(active)session=active.name;
        collection=get(activeCollection)?get(collections).find(c=>c[0]===get(activeCollection))?.[1]??null:get(activeSmartCollection)?.name??null;
        if(smart){
            collection=smart.name;
            if(!smart.filter_json){error='Smart collection has no filter.';return;}
            void resolveScope({type:'smart',id:smart.id,filter_json:smart.filter_json,include_rejected:get(showRejected)},smart.name);
        }else{
            ids=Array.from(get(selectedIds));scope=ids.length?'Selected images':'';
            if(current.type!=='all'){alternative=current;alternativeName=sourceName(current)}
        }
        void latestFileExportReceipt().then(r=>{if(!destroyed)latest=r}).catch(()=>{});
    });
    onDestroy(()=>{destroyed=true;stopping=true});
    function invalidate(){if(!running){plan=null;attempted=false;error='';details=false}}
    function insertToken(value:string){template=template?template+'/'+value:value;invalidate()}
    async function selectDestination(){
        if(busy||running)return;
        busy=true;error='';
        try{const picked=await chooseFileExportFolder();if(picked&&!destroyed){destination=picked;invalidate()}}
        catch(e){error=String(e)}finally{busy=false}
    }
    async function preview(){
        if(busy||running||!destination||!ids.length)return;
        busy=true;error='';plan=null;attempted=false;details=false;
        try{const next=await previewFileExport({destination_token:destination.token,image_ids:[...ids],collection,session,job:job.trim()||null,folder_template:template,filename_template:naming});if(!destroyed)plan=next}
        catch(e){error=String(e)}finally{busy=false}
    }
    async function execute(retry=false){
        if(!plan||running||busy||(!retry&&!canExport))return;
        running=true;stopping=false;attempted=true;error='';
        try{
            if(retry)plan=await retryFileExport(plan.id);
            while(plan.ready>0&&!stopping&&!destroyed){
                const previous=plan.ready;
                plan=await runFileExportNext(plan.id);
                if(plan.ready>=previous){throw Error('Export made no progress. Check the receipt before retrying.')}
            }
            if(!destroyed)latest=plan;
        }catch(e){if(!destroyed)error=String(e)}finally{running=false;stopping=false}
    }
    async function reveal(id:string){try{await revealFileExport(id)}catch(e){error=String(e)}}
</script>
<div class="file-export" class:modal>
    <div class="workspace">
        <main class="content" aria-label="Export source and receipt">
            <header><div><h2>Export files</h2><p>{ids.length ? `${ids.length} ${ids.length===1?'image':'images'} · ${scope}` : 'Select images in Grid first.'}</p></div>
                {#if onproof}<button class="quiet" disabled={running} onclick={onproof}>Create proof PDF / slides</button>{/if}
                {#if onclose}<button aria-label="Close export" disabled={running} onclick={onclose}>Close</button>{/if}
            </header>
            {#if alternative && !ids.length}
                <button disabled={busy} onclick={()=>alternative&&resolveScope(alternative,alternativeName)}>Use {alternativeName}</button>
                <p class="hint">Only this explicit scope will be resolved.</p>
            {/if}
            {#if !attempted && cards.length}
                <div class="thumbs">{#each cards as card (card.image.id)}
                    {@const path=safeAssetPreviewPath(card)}
                    <figure>{#if path}<img src={convertFileSrc(path)} alt="" />{/if}<figcaption title={card.path}>{card.path.split('/').at(-1)}</figcaption></figure>
                {/each}</div>
            {/if}
            {#if error}<p class="warning" role="alert">{error}</p>{/if}
            {#if plan && !attempted}
                <section class="summary" aria-label="Export preflight">
                    <h3>Preflight</h3>
                    <p>{plan.ready} ready · {plan.failed} need attention · {displayBytes(plan.bytes)}</p><p class="hint">One registered file per selected image · {plan.rows.length} planned files</p>
                    <p>{plan.free_bytes===null?'Free space unavailable':'Free space: '+displayBytes(plan.free_bytes)}</p>
                    {#if plan.blocked}<p class="warning" role="alert">{plan.blocked}</p>{/if}
                    {#each groups as group (group.path)}
                        <div class="path-row"><span>{group.path}<small>{group.example}</small></span><strong>{group.count}</strong></div>
                    {/each}
                    {#if plan.failed}
                        <p class="warning">Fix these items before copying. No files have been written.</p>
                        {#each plan.rows.filter(r=>r.error) as row}
                            <div class="path-row warning"><span>{row.source||row.image_id}<small>{row.error}</small></span></div>
                        {/each}
                    {/if}
                    <button class="quiet" onclick={()=>details=!details} aria-expanded={details}>{details?'Hide exact paths':'Show every resolved path'}</button>
                    {#if details}<div class="receipt-list">{#each plan.rows.filter(r=>r.destination) as row}<p>{row.destination}</p>{/each}</div>{/if}
                </section>
            {:else if plan && attempted}
                <section class="summary" aria-live="polite">
                    <h3 class:warning={plan.failed>0} class:success={plan.complete}>{running?'Copying files…':plan.complete?'Export complete':plan.failed?'Export incomplete':'Export stopped'}</h3>
                    <p>{plan.saved} of {plan.rows.length} copied · {plan.failed} failed · {plan.ready} remaining</p>
                    <p>{plan.destination}</p>
                    {#if running}
                        <p role="status">Copying {plan.rows.find(r=>r.status==='ready')?.destination.split('/').at(-1)??'file'}</p>
                        <progress value={plan.saved+plan.failed} max={plan.rows.length}></progress>
                        <button onclick={()=>stopping=true} disabled={stopping}>{stopping?'Stopping after current file…':'Stop after current file'}</button>
                    {:else}
                        <div class="actions">
                            {#if !plan.complete}<button class="primary" onclick={()=>execute(true)}>Retry failed / remaining</button>{/if}
                            <button onclick={()=>plan&&reveal(plan.id)}>Show in Finder</button>
                            <button onclick={()=>{plan=null;attempted=false;details=false}}>New export</button>
                        </div>
                    {/if}
                    {#if plan.receipt_error}<p class="warning">{plan.receipt_error}</p>{/if}
                    <div class="receipt-list">{#each plan.rows as row}
                        <div class="path-row"><span>{row.destination||row.source||row.image_id}{#if row.error}<small class="warning">{row.error}</small>{/if}</span><strong class:success={row.status==='saved'} class:warning={row.status==='failed'}>{row.status}</strong></div>
                    {/each}</div>
                </section>
            {:else if latest}
                <details><summary>Last export · {latest.saved} copied · {latest.failed} failed</summary>
                    <p>{latest.destination}</p><p class="hint">Last saved receipt only. Retry requires the live export plan and an unexpired destination grant; it cannot resume after restarting Cull.</p><p class="hint">Use the destination path above to open this saved folder in Finder.</p>
                    {#each latest.rows as row}<div class="path-row"><span>{row.destination||row.source||row.image_id}{#if row.error}<small>{row.error}</small>{/if}</span><strong>{row.status}</strong></div>{/each}
                </details>
            {/if}
        </main>
        <aside aria-label="Export settings">
            <fieldset disabled={busy||running||attempted}>
                <h3>Output</h3>
                <label>Export as<select aria-label="Export as"><option>Original files</option><option disabled>Edited copies (use Develop)</option></select></label>
                <p class="hint">Exact copies. No Cull edits; EXIF and GPS retained. One file per selected record; select RAW and JPEG separately.</p>
                <h3>Save to</h3>
                <p class="hint">Folder</p>
                <div class="destination"><span>{destination?.path??'No folder chosen'}</span><button onclick={selectDestination}>Choose…</button></div>
                <label>Subfolders <select aria-label="Subfolder preset" value={["","{source_session}","{source_session}/{recipe}","{collection}/{recipe}","{capture_date:yyyyMMdd}","{export_date:yyyyMMdd}"].includes(template)?template:"custom"} onchange={e=>{const val=e.currentTarget.value;if(val!=='custom'){template=val;invalidate()}}}>
                    <option value="">Same folder</option><option value={'{source_session}'}>Original session</option><option value={'{source_session}/{recipe}'}>Original session / recipe</option>
                    <option value={'{collection}/{recipe}'}>Collection / recipe</option><option value={'{capture_date:yyyyMMdd}'}>Capture date</option><option value={'{export_date:yyyyMMdd}'}>Export date</option><option value="custom">Custom</option>
                </select>
                <input aria-label="Subfolder template" bind:value={template} oninput={invalidate} placeholder="Optional · literal folders or tokens" /></label>
                <label class="token-row"><span>Insert variable</span><select aria-label="Insert folder variable" onchange={e=>{if(e.currentTarget.value)insertToken(e.currentTarget.value);e.currentTarget.value=''}}>
                    <option value="">Choose variable…</option>{#each tokens as [label,value]}<option {value}>{label}</option>{/each}
                </select></label>
                <p class="hint">Use / for folder levels. Source session needs verified import provenance; capture date needs camera-local EXIF. Missing values block copying. Use Job for an explicit label.</p>
                {#if (template+naming).includes('{job}')}<label>Job name<input bind:value={job} oninput={invalidate} placeholder="Enter shoot or client name"/></label>{/if}
                <label>File names <input aria-label="Filename template" bind:value={naming} oninput={invalidate}/></label>
                <p class="hint">Keep both when a filename exists. Preview resolves the exact names; no overwriting originals or exports.</p>
            </fieldset>
            <p class="hint">Destination authorization expires after 30 minutes idle; live copying renews it between files.</p>
        </aside>
    </div>
    <footer><span>{plan?attempted?`${plan.saved} copied · ${plan.failed} failed`:`${plan.ready} ready · ${displayBytes(plan.bytes)}`:`${ids.length} selected`}</span>
        {#if !attempted}
            {#if plan}<button class="primary" disabled={!canExport} onclick={()=>execute()}>Copy {plan.ready} files</button>
            {:else}<button class="primary" disabled={!destination||!ids.length||busy||running} onclick={preview}>{busy?'Preparing…':'Preview destinations'}</button>{/if}
        {/if}
    </footer>
</div>
<style>
    .file-export{grid-area:main;min-height:0;min-width:0;display:flex;flex-direction:column;background:var(--bg);color:var(--text);font:13px/1.5 var(--font);overflow:hidden}
    .workspace{display:grid;grid-template-columns:minmax(0,1fr) minmax(290px,350px);flex:1;min-height:0;overflow:auto}
    .content,aside{min-width:0;padding:16px;overflow:auto}aside{background:var(--surface);border-left:1px solid var(--border)}
    header{display:flex;align-items:flex-start;justify-content:space-between;gap:12px;margin-bottom:18px}h2,h3,p{margin:0}h2{font-size:20px}h3{font-size:14px;margin:12px 0}
    p,small,figcaption,.hint{color:var(--text-caption)}small{display:block;font-size:12px}.hint{font-size:12px;margin:4px 0 12px}
    fieldset{margin:0;padding:0;border:0;min-width:0}label{display:flex;flex-direction:column;gap:6px;margin:10px 0;color:var(--text-caption)}
    button,input,select{background:var(--bg);border:1px solid var(--border);border-radius:var(--radius);color:var(--text);font:inherit;min-height:34px;padding:6px 10px;box-sizing:border-box;min-width:0}
    input,select{width:100%}button{cursor:pointer}button:disabled{opacity:.5;cursor:default}button:hover:not(:disabled){border-color:var(--blue)}.primary{background:var(--blue);color:var(--bg);border-color:var(--blue);font-weight:600}.quiet{background:transparent}
    .thumbs{display:grid;grid-template-columns:repeat(auto-fit,minmax(120px,1fr));gap:10px;margin-bottom:18px}.thumbs figure{min-width:0;margin:0}.thumbs img{width:100%;height:100px;object-fit:contain;background:var(--surface);display:block}.thumbs figcaption{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:12px}
    .destination{display:flex;gap:8px;align-items:center}.destination span{overflow-wrap:anywhere;flex:1;border:1px solid var(--border);background:var(--bg);border-radius:var(--radius);padding:8px}
    .summary,details{margin-top:16px;border-top:1px solid var(--border);padding-top:12px}.path-row{display:flex;justify-content:space-between;gap:10px;padding:8px 0;border-bottom:1px solid var(--border);overflow-wrap:anywhere}.path-row span{min-width:0}.path-row strong{flex-shrink:0}.receipt-list{max-height:360px;overflow:auto;overflow-wrap:anywhere}
    .warning{color:var(--orange)}.success{color:var(--green)}.actions{display:flex;flex-wrap:wrap;gap:8px;margin:12px 0}progress{width:100%;margin:12px 0}
    footer{border-top:1px solid var(--border);background:var(--surface);display:flex;align-items:center;justify-content:space-between;padding:12px 16px;gap:12px;flex-shrink:0}
    .modal{min-height:0;max-height:80vh;width:min(960px,92vw)}.modal .workspace{min-height:0}
    @media(max-width:850px){.workspace{grid-template-columns:1fr}.content,aside{overflow:visible}aside{border-left:0;border-top:1px solid var(--border)}.thumbs{grid-template-columns:repeat(4,minmax(0,1fr))}.thumbs img{height:66px}}
</style>
