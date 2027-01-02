<script lang="ts">
    import { clampFocusIndex, loupeStep, LOUPE_REGENERATE_KEY, LOUPE_TOGGLE_KEY } from '../keys-utils';
    import { onDestroy, onMount, tick } from 'svelte';
    import { convertFileSrc, invoke } from '@tauri-apps/api/core';
    import { collectionNameError, copyName, keepBoth } from '../picks-conflict';
    import { recoverPicks } from '../picks-recovery';
    import { getCurrentWindow } from '@tauri-apps/api/window';
    import { listen, type UnlistenFn } from '@tauri-apps/api/event';
    import { openPath, revealItemInDir } from '@tauri-apps/plugin-opener';
    import { todayContext,todayCopyFiles,todayDuration,todayScan,todayPreview,todayPlayback,todayDownload,todayPrepare,todayShare,todayChat,todayFolder,startDictation,stopDictation,
        type TodayFeed,type TodayDraft,todayRelated,type RelatedChat } from '../api';
    import { resolvePicks,clipDuration,changeSet,dayKey,reviewDay,visible,parseAction,type MediaScope } from '../today';
    import type { TodayItem } from '../api';
    import { cloudViewIds, downloadCloudView, type DownloadBatchResult } from '../today-download';
    import CaptionedVideo from './CaptionedVideo.svelte';
    import ReviewDatePicker from './ReviewDatePicker.svelte';
    import ActionMenu,{type ActionMenuItem} from './ActionMenu.svelte';

    let dialog: HTMLDialogElement;
    let feed=$state<TodayFeed>({items:[],folders:[],skipped:0});
    let day=$state(dayKey(new Date())), rangeEnd=$state(''), search=$state('');
    let scope=$state<MediaScope>('all');
    let menu=$state<{x:number;y:number;item:TodayItem;opener:HTMLElement}>();
    let status=$state(''), input=$state(''), busy=$state(false), limit=$state(48);
    let scanning=$state(false), related=$state<RelatedChat[]>([]);
    let checkingChats=$state(false), chatCheckFailed=$state(false);
    const evidenceText={verified:'Checksum matches',reply:'File linked in reply',reference:'Exact path mentioned',folder:''};
    let hasFileMatch=$derived(related.some(chat=>chat.evidence!=='folder'));
    let cardFocus=$state(''), selectionAnchor=$state('');
    let selection=$state<string[]>([]);
    let gridElement=$state<HTMLDivElement>();
    let sourcesDisclosure=$state<HTMLDetailsElement>();
    let playlistFromGrid=$state(false);
    let active=$state(''), source=$state(''), player=$state<HTMLVideoElement>();
    let playlist=$state<{id:string;name:string}[]>();
    let playlistPosition=$state(0), playlistSrc=$state('');
    let playlistPlayer=$state<HTMLVideoElement>();
    let playlistPending=$state(false), playlistFinished=$state(false);
    let playlistError=$state(''), playlistHint=$state('');
    let playlistRun=0;
    let draft=$state<TodayDraft>(), name=$state('Picks'), newName=$state('');
    let sets=$state<Record<string,string[]>>({Picks:[]});
    let pickPaths=$state<Record<string,string>>({});
    let history=$state<{set:string;at:string;path:string}[]>([]);
    let notes=$state<Record<string,{at:number;text:string}[]>>({});
    // Marks use versioned IDs only. Never transfer deletion intent to a replacement file.
    let marked=$state<string[]>([]);
    let markedSet=$derived(new Set(marked));
    let deletionPanel=$state(false);
    let fromDeletion=$state(false);
    let undo=$state<{kind:'picks'|'marks';ids:string[]}[]>([]);
    let picksOpen=$state(false), previewIssue=$state<'changed'|'cloud'|'space'|'other'>();
    let previewPending=$state(false);
    let fromPicks=$state(false);
    let cloudJob=$state<{id:string;polling:boolean;message:string}>();
    let cloudGeneration=0;
    let bulkDownload=$state<{state:DownloadBatchResult; stop:boolean}>();
    const trackedCloud=new Set<string>();
    let cloudWatch:ReturnType<typeof setTimeout>|undefined;
    let previewLoad=0;
    let cloudReadyRevision=0;
    const cloudReadyAfter=new Map<string,number>();
    let sharePending=$state(false), shareIssue=$state(''), shareProgress=$state('');
    let request=0;
    let contextThread=$state<string|null>(), contextText=$state(''), regeneration=$state('');
    let chatLookup:Promise<void>|undefined;
    let draftMessage=$state('');
    let chosenChat=$state('');
    let chatPicker=$state<HTMLSelectElement>();
    let matches=$derived(related.filter(chat=>chat.evidence!=='folder'));
    function resetContext(){
        contextThread=undefined;contextText='';regeneration='';
    }
    async function showContext(thread:string|null){
        if(!current)return;
        if(contextThread===thread){resetContext();return}
        const item=current, token=request;
        const text=await todayContext(item.id,thread);
        if(token!==request||!dialog.open)return;
        contextThread=thread;
        contextText=text??'';
        regeneration='Regenerate '+JSON.stringify(item.path)+' using the original brief in this conversation. Save a new version alongside it and leave the original intact.'+(text?'\n\nOriginal prompt or request:\n'+text:'');
    }
    async function openDraft(thread:string|null, fullScreen=false){
        const id=active, token=request;
        const stillHere=()=>dialog.open && token===request && id===active && (!fullScreen||expanded);
        if(contextThread!==thread)await showContext(thread);
        if(!stillHere() || contextThread!==thread || !regeneration.trim())return;
        const text=regeneration;
        const copied=await navigator.clipboard?.writeText(text).then(()=>true,()=>false);
        if(!stillHere())return;
        await todayChat(id,thread,text);
        if(stillHere())status=copied?'Review in Codex. If the composer is empty, press ⌘V.':'Review the draft in Codex.';
    }
    function regeneratePreview(){
        if(!expanded || busy || sharePending || !current)return;
        const token=request;
        player?.pause();
        draftMessage='';
        void run(async()=>{
            try{
                if(checkingChats)await chatLookup;
                if(token!==request || !expanded || !current)return;
                if(!current.thread && !matches.length){
                    draftMessage=chatCheckFailed?'Couldn’t check Codex chats.':'No linked Codex chat.';
                    return;
                }
                const thread=current.thread?null:matches.length===1?matches[0].id:chosenChat;
                if(thread===''){
                    chatPicker?.focus();
                    return;
                }
                if(contextThread===thread && !regeneration.trim()){
                    draftMessage='Draft is empty. Edit it in the inspector.';
                    return;
                }
                await openDraft(thread,true);
            }catch(error){
                if(token===request && expanded)draftMessage=String(error);
            }
        });
    }
    async function copyFiles(ids:string[]){
        await todayCopyFiles(ids);
        status='In Finder, press ⌥⌘V to move or ⌘V to copy.';
    }
    let scanJob:Promise<void>|undefined;
    let openGeneration=0;
    let historyLoaded=$state(false), scanFailed=$state(false);
    let recording=$state(false), finishing=$state(false), locale=$state('en-US');
    let timer:ReturnType<typeof setInterval>,timeout:ReturnType<typeof setTimeout>;
    let listeners:UnlistenFn[]=[];
    let micVersion=0;
    const key='cull.today.v1';
    const base=(s:string)=>s.split('/').pop();
    function fileSize(bytes:number){
        let size=bytes, unit=0;
        const units=['B','KiB','MiB','GiB','TiB'];
        while(size>=1024&&unit<units.length-1){size/=1024;unit++}
        return new Intl.NumberFormat(undefined,{maximumFractionDigits:unit?1:0}).format(size)+' '+units[unit];
    }
    let pathFeedback=$state('');
    async function copyPreviewPath(path:string){
        try{
            await navigator.clipboard.writeText(path);
            if(current?.path===path)pathFeedback='Path copied';
        }catch{
            if(current?.path===path)pathFeedback='Couldn’t copy the path. Select it to copy manually.';
        }
    }
    const url=(s:string)=>convertFileSrc(s);
    const time=(ts:number)=>new Date(ts).toLocaleTimeString('en-GB',{hour:'2-digit',minute:'2-digit'});
    let items=$derived(visible(feed.items,day,search,scope,rangeEnd));
    let index=$derived(new Map(feed.items.map(i=>[i.id,i])));
    let current=$derived(index.get(active));
    let picks=$derived(sets[name]??[]);
    let panelRows=$derived((deletionPanel?marked:picks).map((id,n)=>({id,n})).filter(row=>deletionPanel||index.has(row.id)));
    let unavailablePicks=$derived(picks.map((id,n)=>({id,n})).filter(row=>!index.has(row.id)));
    let missingPicks=$derived(unavailablePicks.length);
    let unavailableConfirmed=$derived(historyLoaded&&!scanning&&!scanFailed);
    let cleanupUndoCount=$state(0);
    let pickedVideos=$derived(picks.flatMap(id=>{
        const item=index.get(id);
        return item?.video?[{id,name:base(item.path)??'Video'}]:[];
    }));
    let detail=$state<'compact'|'preview'|'details'>('compact');
    let minimal=$derived(detail==='preview');
    const cardDate=new Intl.DateTimeFormat('en-GB',{day:'numeric',month:'short',year:'numeric'});
    let grid=$derived(items.slice(0,limit));
    const cloudCards=new Map<HTMLElement,string>();
    let visibleCloudCards=$state(new Set<string>());
    let cardVisibility:IntersectionObserver|undefined;
    let offlineIds=$derived(cloudViewIds(grid.filter(item=>visibleCloudCards.has(item.id))));
    function trackCloudCard(node:HTMLElement,id:string|undefined){
        function unregister(){
            const previous=cloudCards.get(node);
            if(!previous)return;
            cloudCards.delete(node);
            cardVisibility?.unobserve(node);
            if(visibleCloudCards.has(previous))visibleCloudCards=new Set([...visibleCloudCards].filter(id=>id!==previous));
            if(!cloudCards.size){cardVisibility?.disconnect();cardVisibility=undefined;}
        }
        function register(next:string|undefined){
            if(cloudCards.get(node)===next)return;
            unregister();
            if(!next)return;
            cloudCards.set(node,next);
            cardVisibility??=new IntersectionObserver(entries=>{
                const visible=new Set(visibleCloudCards);
                for(const entry of entries){
                    const itemId=cloudCards.get(entry.target as HTMLElement);
                    if(!itemId)continue;
                    if(entry.isIntersecting&&entry.intersectionRect.width>0&&entry.intersectionRect.height>0)visible.add(itemId);
                    else visible.delete(itemId);
                }
                visibleCloudCards=visible;
            },{threshold:[0,0.001]});
            cardVisibility.observe(node);
        }
        register(id);
        return {update:register,destroy:unregister};
    }
    function visibleDownloadSnapshot(){
        // Recheck the live bounds in case scrolling outran the observer callback.
        const area=gridElement?.parentElement?.getBoundingClientRect();
        if(!area)return [];
        const visible=new Set<string>();
        for(const [node,id] of cloudCards){
            const rect=node.getBoundingClientRect();
            if(Math.min(rect.bottom,area.bottom,window.innerHeight)>Math.max(rect.top,area.top,0)
                &&Math.min(rect.right,area.right,window.innerWidth)>Math.max(rect.left,area.left,0))visible.add(id);
        }
        // Never start work for a card that wasn't in the button's count.
        return offlineIds.filter(id=>visible.has(id));
    }
    let selectionSet=$derived(new Set(selection));
    let selectedItems=$derived(items.filter(item=>selectionSet.has(item.id)));
    let selectedIds=$derived(selectedItems.map(item=>item.id));
    let selectedVideos=$derived(selectedItems.filter(item=>item.video));
    let focusableCard=$derived(grid.some(item=>item.id===cardFocus)?cardFocus:grid[0]?.id);
    $effect(()=>{
        const ids=new Set(items.map(item=>item.id));
        if(selection.some(id=>!ids.has(id)))selection=selection.filter(id=>ids.has(id));
        if(selectionAnchor&&!ids.has(selectionAnchor))selectionAnchor='';
    });
    let showPreview=$derived(!picksOpen && !!current && (fromPicks || items.some(item=>item.id===active)));
    let feedMessage=$derived(picksOpen&&deletionPanel&&
        (status==='Review copy'||status==='Muted review copy'||status.startsWith('In Finder,'))?'':status);
    let frozen:string[]=[];
    let commandIds=$derived(grid.map(a=>a.id));

    // Resolve typed numbers against the view at the first keystroke. A later
    // filter or background scan must never redirect an unfinished command.
    let typed=$state<string[]|undefined>();
    let dictationChanged=$state(false);
    function clearBinding(){
        typed=undefined;
        dictationChanged=false;
    }
    let action=$derived(parseAction(input,typed??commandIds));
    let stale=$derived.by(()=>{
        const original=typed;
        if(!original || !action || !('ids' in action))return false;
        return action.ids.some(id=>commandIds[original.indexOf(id)]!==id);
    });
    let editing=$derived(!!input.trim() || recording || finishing);
    let targets=$derived(!dictationChanged && !stale && action && 'ids' in action?action.ids:[]);
    let suggested=$derived(grid.length>1?'Try “Keep 1 and 2”':grid.length?'Try “Keep 1”':'Try “Today” or “Yesterday”');
    function cancelInput(){
        if(recording||finishing){holding=false;resetMic()}
        input='';clearBinding();confirmSet='';status='Cancelled';
    }
    function bindCommand(value:string){
        if(!value.trim())clearBinding();
        else if(!typed)typed=commandIds.slice()
    }
    let dense=$state(true);
    onMount(()=>{try{dense=localStorage.getItem('cull.today.compact')!=='false'}catch{}});
    function flipDensity(){dense=!dense;try{localStorage.setItem('cull.today.compact',String(dense))}catch{}}
    function focusDock(selector:string){void tick().then(()=>dialog.querySelector<HTMLElement>(selector)?.focus({preventScroll:true}))}

    let cloudPosters=$state<Record<string,boolean>>({});
    function needsDownload(id:string){return !!(index.get(id)?.cloud || cloudPosters[id])}
    let cloudPicks=$derived(picks.filter(id=>index.has(id)&&needsDownload(id)));
    let confirmSet=$state('');
    let shareSignature=$derived(JSON.stringify([name,picks,cloudPicks]));
    let unknownBytes=$derived(cloudPicks.some(id=>index.get(id)?.size_bytes===undefined));
    function beforeEdit(e:InputEvent){
        const field=e.currentTarget as HTMLInputElement;
        if(field.selectionStart===0 && field.selectionEnd===field.value.length)clearBinding();
    }
    $effect(()=>{if(confirmSet && (!picksOpen||deletionPanel||confirmSet!==shareSignature))confirmSet=''});

    let bytesNeeded=$derived(cloudPicks.reduce((sum,id)=>sum+(index.get(id)?.size_bytes??0),0));
    let localPicks=$derived(picks.filter(id=>index.has(id)&&!needsDownload(id)));
    let localDraft=$state(false);

    let savedContext='';
    let holding=false;
    const context=()=>JSON.stringify([grid.map(i=>i.id),active,name,picks]);

    let unsaved=$state(false);
    let retryFailures=$state(0);
    let recovered=$state(false);
    $effect(()=>{
        if(!recovered)return;
        const timer=setTimeout(()=>{recovered=false},3000);
        return ()=>clearTimeout(timer);
    });
    let loaded:string|null=null;
    let conflict=$state<string|null|undefined>();
    let bothName=$derived.by(()=>{
        if(!conflict)return '';
        try{
            const saved=JSON.parse(conflict).sets;
            if(!Array.isArray(saved[name]) || JSON.stringify(saved[name])===JSON.stringify(picks))return '';
            return copyName(name,saved,sets);
        }catch{return ''}
    });
    let copyDraft=$state<string>();
    const copyValue=$derived(copyDraft??bothName);
    const copyError=$derived(bothName && conflict ? collectionNameError(copyValue,sets,JSON.parse(conflict).sets) : '');
    function editCopyName(value?:string){
        copyDraft=value;
        bothError='';
        quitError='';
    }
    function saveInline(){
        if(bothName && !copyError && !quitDialog.open)save(true,true,copyValue);
    }
    let savedCopy=$state('');
    let bothError=$state('');
    let recovery:Promise<void>;
    function checkConflict(){
        try{
            const current=localStorage.getItem(key);
            conflict=current!==loaded?current:undefined;
        }catch{conflict=undefined}
    }
    let quitDialog:HTMLDialogElement;
    let cancelQuit:HTMLButtonElement;
    $effect(()=>{
        if(conflict!==undefined && quitDialog?.open && !quitting)cancelQuit.focus();
    });
    let quitError=$state('');
    let quitting=$state(false);
    onMount(()=>{
        recovery=recoverPicks(key).catch(error=>console.error('Picks recovery unavailable',error));
        const label=getCurrentWindow().label;
        const subscription=listen<string>('picks-quit-requested',({payload})=>{
            if(payload!==label || quitDialog.open || quitting)return;
            if(!unsaved){void finishQuit(true);return}
            quitError='';
            checkConflict();
            quitDialog.showModal();
            if(conflict!==undefined)cancelQuit.focus();
        },{target:label});
        return ()=>{void subscription.then(unlisten=>unlisten())};
    });
    async function finishQuit(quit:boolean){
        if(quitting)return;
        if(!quit)quitDialog.close();
        quitting=quit;
        try{
            await invoke('finish_picks_quit',{quit});
            if(quit)quitDialog.close();
            quitting=false;
        }catch{
            quitting=false;
            if(quit){
                quitError='Could not quit. Cancel and try again.';
                if(!quitDialog.open)quitDialog.showModal();
            }
        }
    }
    async function retryAndQuit(both=false){
        if(quitting || (both && copyError))return;
        const previous=conflict===undefined?loaded:conflict;
        save(true,both,both?copyValue:undefined);
        if(unsaved){
            if(conflict!==undefined){quitError=bothError;return}
            quitError=`Retry ${retryFailures} failed. Your changes are still unsaved.`;
            return;
        }
        const saved=loaded;
        if(saved===null)return;
        quitting=true;
        try{
            await recoverPicks(key,{previous,saved});
            if(localStorage.getItem(key)!==saved)throw new Error('Picks changed');
        }catch{
            quitting=false;
            recovered=false;
            unsaved=true;
            checkConflict();
            quitError='Could not confirm the save. Try again before quitting.';
            void invoke('set_picks_unsaved',{unsaved:true});
            return;
        }
        quitting=false;
        await finishQuit(true);
    }
    function save(retry=false,both=false,requested?:string){
        bothError='';savedCopy='';
        const wasUnsaved=unsaved;
        const paths:Record<string,string>={};
        for(const id of [...Object.values(sets).flat(),...Object.keys(notes),...undo.flatMap(entry=>entry.kind==='picks'?entry.ids:[])]){
            const path=index.get(id)?.path??pickPaths[id];
            if(path)paths[id]=path;
        }
        pickPaths=paths;
        try{
            const current=localStorage.getItem(key);
            const local={name,sets,history,notes,locale,pickPaths,marked};
            if(both && (!current || current!==conflict || !bothName)){
                conflict=current;
                bothError='The saved version changed. Review it and try again.';
                throw new Error('Stale conflict');
            }
            const combined=both?keepBoth(JSON.parse(loaded??'null'),JSON.parse(current!),local,requested):undefined;
            const next=JSON.stringify(combined??local);
            if(current!==loaded && current!==next && !(retry && conflict===current)){
                conflict=current;
                throw new Error('Picks changed in another window');
            }
            localStorage.setItem(key,next);
            copyDraft=undefined;
            conflict=undefined;
            if(combined){
                cleanupUndoCount=0;
                ({name,sets,history,notes,locale,pickPaths,marked}=combined);
                savedCopy=name;
                undo=[];draft=undefined;shareIssue='';status='';
            }
            loaded=next;
            recovered=unsaved;
            unsaved=false;
            retryFailures=0;
        }catch{
            recovered=false;
            unsaved=true;
            if(retry && conflict!==undefined && !bothError)bothError='Could not save. Your changes are still here.';
            retryFailures=retry?retryFailures+1:0;
        }
        if(unsaved || wasUnsaved){
            void invoke('set_picks_unsaved',{unsaved}).catch(error=>console.error('Picks quit protection unavailable',error));
        }
    }
    function reconnectPicks(items:TodayItem[]){
        const byPath=new Map(items.map(item=>[item.path,item.id]));
        const resolve=(ids:string[])=>resolvePicks(ids,pickPaths,byPath);
        let changed=false;
        for(const [set,ids] of Object.entries(sets)){
            const next=resolve(ids);
            if(next.some((id,i)=>id!==ids[i])||next.length!==ids.length){
                sets[set]=next;
                if(set===name){draft=undefined;shareIssue=''}
                changed=true;
            }
        }
        for(const id of Object.keys(notes)){
            const next=byPath.get(pickPaths[id]);
            if(next && next!==id){
                notes[next]=[...(notes[next]??[]),...notes[id]];
                delete notes[id];
                changed=true;
            }
        }
        for(const entry of undo)if(entry.kind==='picks')entry.ids=resolve(entry.ids);
        if(changed || Object.values(sets).some(ids=>ids.some(id=>!pickPaths[id]&&index.has(id))))save();
    }
    function selectSet(next:string){
        if(!next || Object.hasOwn(Object.prototype,next))return;
        if(!Object.hasOwn(sets,next)) sets[next]=[];
        if(name!==next)copyDraft=undefined;
        name=next; newName=''; undo=[]; cleanupUndoCount=0; draft=undefined; shareIssue=''; save();
    }
    function change(next:string[]){
        cleanupUndoCount=0;
        undo=[...undo.slice(-29),{kind:'picks',ids:[...picks]}];
        sets[name]=next; draft=undefined; shareIssue=''; status=next.length+' in '+name;save();
    }
    function previousAvailablePick(n:number){
        for(let i=n-1;i>=0;i--)if(index.has(picks[i]))return i;
        return -1;
    }
    function moveAvailablePick(n:number){
        const previous=previousAvailablePick(n);
        if(previous<0||sharePending)return;
        const next=[...picks];
        [next[n],next[previous]]=[next[previous],next[n]];
        change(next);
    }
    function clearUnavailablePicks(){
        if(!unavailableConfirmed||busy||sharePending||!missingPicks)return;
        const ids=new Set(unavailablePicks.map(row=>row.id));
        change(picks.filter(id=>!ids.has(id)));
        cleanupUndoCount=ids.size;
        status='Removed unavailable picks from '+name+'. Undo with ⌘Z.';
        focusDock('.undo-unavailable');
    }
    function setMarks(next:string[]){
        if(next.length===marked.length && next.every((id,n)=>marked[n]===id))return;
        cleanupUndoCount=0;
        undo=[...undo.slice(-29),{kind:'marks',ids:[...marked]}];
        marked=next;
        status=marked.length+' marked for deletion';
        save();
    }
    let markedList=$state<HTMLDivElement>();
    let markedHeading=$state<HTMLElement>();
    async function unmarkFromPanel(id:string){
        const position=marked.indexOf(id);
        if(position<0)return;
        toggleMarks([id]);
        await tick();
        const actions=markedList?.querySelectorAll<HTMLButtonElement>('.unmark-file');
        const next=actions?.item(Math.min(position,actions.length-1));
        (next??markedHeading)?.focus({preventScroll:true});
    }
    async function clearMarkedPanel(){
        setMarks([]);
        await tick();
        markedHeading?.focus({preventScroll:true});
    }
    function toggleMarks(ids:string[]){
        if(ids.length)setMarks(changeSet(marked,ids.every(id=>markedSet.has(id))?'drop':'keep',ids));
    }
    function markKey(e:KeyboardEvent,ids:string[]){
        if(e.isComposing||e.altKey||e.metaKey||e.ctrlKey||e.shiftKey||(e.key!=='x'&&e.code!=='KeyX'))return false;
        e.preventDefault();e.stopPropagation();
        if(!e.repeat)toggleMarks(ids);
        return true;
    }
    function togglePick(id:string){
        change(changeSet(picks,picks.includes(id)?'drop':'keep',[id]));
    }
    async function run(task:()=>Promise<void>){
        if(busy)return;
        busy=true;
        try{await task()}catch(e){status=String(e)}finally{busy=false}
    }
    function refresh(quick=false){
        if(scanJob)return scanJob;
        scanJob=scan(quick).finally(()=>{scanJob=undefined});
        return scanJob;
    }
    async function scan(quick=false){
        if(scanning)return;
        const generation=openGeneration;
        const downloadRevision=cloudReadyRevision;
        scanning=true;scanFailed=false;
        try{
            const next=await todayScan(quick);
            if(dialog.open && generation===openGeneration){
                const nowLocal=next.items.filter(item=>index.get(item.id)?.cloud && !item.cloud).map(item=>item.id);
                // A scan started before a completed download can carry an older cloud flag.
                feed={...next,items:next.items.map(item=>(cloudReadyAfter.get(item.id)??0)>downloadRevision?{...item,cloud:false}:item)};
                for(const id of nowLocal) refreshDownloaded(id);
                reconnectPicks(next.items);
                if(!quick)historyLoaded=true;
                if(active&&!index.has(active)){active='';source='';related=[]}
            }
        }catch{
            if(dialog.open && generation===openGeneration)scanFailed=true;
        }finally{scanning=false}
    }
    function background(){
        if(!expanded&&!recording&&!finishing&&!busy&&!draft&&!document.hidden&&dialog.open)
            void refresh();
    }
    let recentScan:Promise<TodayFeed>|undefined;
    export async function recentItems(){
        if(dialog.open){
            if(scanJob)await scanJob;
            return feed.items.slice(0,6);
        }
        // Keep the native review index in sync: don't run this scan alongside Today.
        recentScan??=todayScan(true).finally(()=>{recentScan=undefined});
        return (await recentScan).items.slice(0,6);
    }
    export async function show(item?:TodayItem){
        if(dialog.open)return;
        await recovery;
        if(dialog.open)return;
        try{
            if(!unsaved)loaded=localStorage.getItem(key);
            const previous=!unsaved && JSON.parse(loaded??'null');
            if(previous)({name,sets,history,notes,locale,pickPaths={},marked=[]}=previous);
        }catch{ /* The review can still open without saved preferences. */ }
        const generation=++openGeneration;
        day=dayKey(item?new Date(item.modified):new Date());rangeEnd=''; search='';scope='all'; active='';source='';draft=undefined;clearSelection();cardFocus='';
        detail='compact';picksOpen=false;fromPicks=false;deletionPanel=false;fromDeletion=false;shareIssue='';limit=48;status='';historyLoaded=false;scanFailed=false;
        cleanupUndoCount=0;confirmSet='';clearBinding();input='';feed={items:[],folders:[],skipped:0};
        dialog.showModal();
        if(recentScan)await recentScan.catch(()=>{});
        if(scanJob)await scanJob;
        if(dialog.open && generation===openGeneration)await refresh(true);
        if(item && dialog.open && generation===openGeneration){
            if(!index.has(item.id))await refresh();
            if(dialog.open && generation===openGeneration){
                if(index.has(item.id))void inspect(item.id);
                else status='This recent item is no longer available.';
            }
        }
        if(dialog.open && generation===openGeneration){
            if(!historyLoaded)background();
            timer=setInterval(background,30000);
        }
    }
    // Serialize native commands, including a key release while the mic starts.
    let micQueue=Promise.resolve();
    let switchingLanguage=$state(false);
    function queueMic(task:()=>Promise<void>){
        const result=micQueue.then(task);
        micQueue=result.catch(()=>{});
        return result;
    }
    async function switchLanguage(){
        if(!recording || switchingLanguage)return;
        switchingLanguage=true;
        const old=micVersion++;
        const version=micVersion;
        const next=locale==='ru-RU'?'en-US':'ru-RU';
        input='';
        try{
            await queueMic(async()=>{
                await stopDictation(old,true);
                if(version===micVersion)await startDictation(next,true,version);
            });
            if(version===micVersion){locale=next;save()}
        }catch(e){
            if(version===micVersion){resetMic();status=String(e)}
        }finally{
            if(version===micVersion)switchingLanguage=false;
        }
    }
    function resetMic(){
        const previous=micVersion++;
        clearTimeout(timeout);
        if(recording)void queueMic(()=>stopDictation(previous,true)).catch(()=>{});
        recording=false;finishing=false;switchingLanguage=false;
        for(const unlisten of listeners)unlisten();
        listeners=[];
    }
    function close(){
        resetContext();collapsePreview();stopPlaylist();request++;openGeneration++;cloudGeneration++;cloudJob=undefined;bulkDownload=undefined;trackedCloud.clear();cloudReadyAfter.clear();clearTimeout(cloudWatch);cloudWatch=undefined;clearInterval(timer);menu=undefined;resetMic();player?.pause(); source='';active='';draft=undefined;
    }
    onDestroy(close);
    async function mic(){
        if(recording){
            const version=micVersion;
            recording=false;finishing=true;
            try{
                await queueMic(()=>stopDictation(version));
                if(version===micVersion && finishing){
                    timeout=setTimeout(()=>{resetMic();status='No final transcript. Check the command and press Run.'},3500);
                }
            }catch(e){if(version===micVersion){resetMic();status=String(e)}}
            return;
        }
        if(finishing||busy)return;
        const version=++micVersion;
        player?.pause(); clearBinding();frozen=commandIds.slice();savedContext=context();input='';
        const pending:UnlistenFn[]=[];
        try{
            pending.push(await listen<{session:number;message:string}>('today-dictation-error',e=>{
                if(e.payload.session!==micVersion)return;
                resetMic();status=e.payload.message;
            }));
            pending.push(await listen<{session:number;text:string;is_final:boolean}>('today-dictation-result',e=>{
                if(e.payload.session!==micVersion||(!recording&&!finishing))return;
                typed=frozen;input=e.payload.text;
                if(!e.payload.is_final)return;
                resetMic();
                if(savedContext!==context()){dictationChanged=true;status='View changed. Clear the command and re-enter it.';return}
                void run(()=>execute(frozen));
            }));
            if(!dialog.open||version!==micVersion)return;
            listeners=pending.splice(0);
            recording=true;
            await queueMic(()=>startDictation(locale,true,version));
        }catch(e){
            if(version===micVersion){recording=false;resetMic();status=String(e)}
        }finally{for(const unlisten of pending)unlisten()}
    }
    function issueFor(error:unknown){
        const reason=String(error);
        if(/File changed|Source changed|no longer matches|Missing source/.test(reason))return 'changed';
        return reason.includes('File is in the cloud')?'cloud':
            /Not enough (?:free )?space/i.test(reason)?'space':'other';
    }
    async function inspect(id:string,play=false,fromCollection=false){
        const item=index.get(id);
        if(!item){status='This file is no longer in the list. Refresh and try again.';return}
        const token=++request;
        resetContext();
        chosenChat='';draftMessage='';pathFeedback='';
        fromDeletion=fromCollection && (picksOpen?deletionPanel:fromDeletion);
        active=id;fromPicks=fromCollection;picksOpen=false;source='';related=[];previewPending=true;previewIssue=undefined;
        checkingChats=!item.generated;chatCheckFailed=false;
        chatLookup=item.generated?undefined:todayRelated(id)
            .then(rows=>{if(token===request)related=rows})
            .catch(()=>{if(token===request)chatCheckFailed=true})
            .finally(()=>{if(token===request)checkingChats=false});
        status='';
        await loadInspectorPreview(id,token,play);
    }
    async function loadInspectorPreview(id:string,token=request,play=false){
        const revision=++previewLoad;
        previewPending=true;previewIssue=undefined;
        const currentRequest=()=>dialog.open && token===request && revision===previewLoad && active===id;
        try{
            const path=await todayPreview(id,false);
            if(!currentRequest())return;
            if(failedPosters.has(id))refreshPoster(id);
            source=url(path);status=index.get(id)?.video?'Muted review copy':'Review copy';
            await tick();
            if(play&&currentRequest())await player?.play();
        }catch(e){
            if(currentRequest())previewIssue=issueFor(e);
        }finally{
            if(currentRequest())previewPending=false;
        }
    }
    function refreshDownloaded(id:string){
        trackedCloud.delete(id);
        const item=index.get(id);
        if(!item)return;
        if(item.cloud){
            cloudReadyAfter.set(id,++cloudReadyRevision);
            feed={...feed,items:feed.items.map(row=>row.id===id?{...row,cloud:false}:row)};
        }
        refreshPoster(id);
        if(active===id && showPreview){
            if(expanded && document.activeElement?.closest('.stage-download'))stage?.focus({preventScroll:true});
            void loadInspectorPreview(id);
        }
    }
    function watchCloud(generation=openGeneration){
        if(cloudWatch || !trackedCloud.size || !dialog.open)return;
        cloudWatch=setTimeout(async()=>{
            cloudWatch=undefined;
            if(!dialog.open || generation!==openGeneration)return;
            if(!cloudJob?.polling&&!bulkDownload&&!sharePending){
                for(const id of [...trackedCloud]){
                    if(!dialog.open||generation!==openGeneration)break;
                    try{
                        const state=await todayDownload(id,false);
                        if(dialog.open && generation===openGeneration && state==='ready')refreshDownloaded(id);
                    }catch{if(generation===openGeneration)trackedCloud.delete(id)}
                }
            }
            if(dialog.open&&generation===openGeneration)watchCloud(generation);
        },4000);
    }
    async function ensureLocal(id:string,start:boolean,current:()=>boolean,waiting:()=>void){
        const deadline=Date.now()+90_000;
        // The native command rechecks the file and only requests missing originals.
        let state=await todayDownload(id,start);
        if(!current())return false;
        const requested=state==='waiting';
        if(requested){trackedCloud.add(id);watchCloud();waiting()}
        while(state==='waiting' && Date.now()<deadline){
            await new Promise<void>(resolve=>setTimeout(resolve,1500));
            if(!current())return false;
            state=await todayDownload(id,false);
            if(!current())return false;
        }
        if(state!=='ready')return false;
        if(requested||index.get(id)?.cloud)refreshDownloaded(id);
        return true;
    }
    async function downloadFile(id:string, start=true) {
        if(cloudJob?.polling||bulkDownload||sharePending)return;
        const token=++cloudGeneration;
        cloudJob={id,polling:true,message:start?'Requesting download…':'Checking iCloud…'};
        const stillHere=()=>dialog.open && token===cloudGeneration;
        try{
            const ready=await ensureLocal(id,start,stillHere,()=>{
                cloudJob={id,polling:true,message:'Waiting for iCloud…'};
            });
            if(!stillHere())return;
            if(ready){
                cloudJob=undefined;
                if(active!==id || !showPreview)status='The downloaded file is ready to preview.';
                else if(previewIssue==='cloud')refreshDownloaded(id);
            }else{
                cloudJob={id,polling:false,message:'Still waiting for iCloud. The download may continue in the background.'};
            }
        }catch(e){
            if(!stillHere())return;
            if(issueFor(e)==='changed'&&active===id){cloudJob=undefined;previewIssue='changed';return}
            cloudJob={id,polling:false,message:String(e)};
        }
    }
    async function downloadOfflineView(){
        if(bulkDownload||cloudJob?.polling||busy||sharePending||scanning)return;
        const ids=visibleDownloadSnapshot();
        if(!ids.length)return;
        const generation=openGeneration;
        const current=()=>dialog.open&&generation===openGeneration;
        bulkDownload={state:{total:ids.length,ready:0,failed:0,stopped:false,waiting:false,reason:''},stop:false};
        const result=await downloadCloudView(ids,{
            ensure:id=>ensureLocal(id,true,current,()=>{}),
            current,stop:()=>bulkDownload?.stop??true,
            progress:state=>{if(bulkDownload&&current())bulkDownload.state=state},
        });
        if(!current())return;
        bulkDownload=undefined;
        status=`${result.ready} of ${result.total} ready.`
            +(result.failed?` ${result.failed} couldn’t download.`:'')
            +(result.waiting?' iCloud is still downloading one file. Remaining downloads weren’t started.':
                result.stopped?' Queue stopped.':'')
            +(result.reason?` ${result.reason}`:'');
    }
    const filters = [
        {key:'videos', label:'Videos', icon:'M2.5 4h8.5v8H2.5zM11 7l3-2v6l-3-2'},
        {key:'codex-images', label:'Codex images', icon:'M2 3h12v10H2zM3 11l3-3 2 2 2-2 3 3M5.25 6h.5'},
        {key:'generated', label:'Codex-generated only', icon:'M8 2c.4 3.5 2.5 5.6 6 6-3.5.4-5.6 2.5-6 6-.4-3.5-2.5-5.6-6-6 3.5-.4 5.6-2.5 6-6z'},
    ] as const;
    function toggleFilter(next:MediaScope){scope=scope===next?'all':next;limit=48;}
    function clearSelection(){selection=[];selectionAnchor='';}
    function chooseSingle(id:string){selection=[id];selectionAnchor=id;}
    function toggleSelection(id:string){
        selection=selectionSet.has(id)?selection.filter(other=>other!==id):[...selection,id];
        selectionAnchor=id;
    }
    function chooseRange(id:string,fallback:string,add=false){
        const ids=items.map(item=>item.id);
        const anchor=ids.includes(selectionAnchor)?selectionAnchor:fallback;
        const start=ids.indexOf(anchor), end=ids.indexOf(id);
        if(start<0||end<0){chooseSingle(id);return}
        selectionAnchor=anchor;
        const range=ids.slice(Math.min(start,end),Math.max(start,end)+1);
        selection=add?[...new Set([...selection,...range])]:range;
    }
    function cardClick(e:MouseEvent,item:TodayItem){
        const fallback=cardFocus||active||item.id;
        cardFocus=item.id;
        if(e.shiftKey){chooseRange(item.id,fallback,e.metaKey||e.ctrlKey);return}
        if(e.metaKey||e.ctrlKey){toggleSelection(item.id);return}
        if(e.detail!==0||!selectionSet.has(item.id))chooseSingle(item.id);
        void inspect(item.id);
    }
    function keepSelection(){
        const ids=selectedItems.map(item=>item.id);
        if(ids.length)change(changeSet(picks,'keep',ids));
    }
    async function moveGridFocus(id:string){
        cardFocus=id;
        await tick();
        // A later click or shortcut into the dock wins over queued grid navigation.
        if(!dialog.open || dialog.querySelector('.dock :focus'))return;
        const card=gridElement?.querySelector<HTMLButtonElement>('[data-item-id="'+CSS.escape(id)+'"]');
        card?.focus({preventScroll:true});
        card?.scrollIntoView({block:'nearest',inline:'nearest'});
    }
    async function cardKey(e:KeyboardEvent,item:TodayItem,n:number){
        if(markKey(e,selectionSet.has(item.id)?selectedIds:[item.id])||e.altKey)return;
        if(e.key==='ContextMenu'||(e.shiftKey&&e.key==='F10')){openMenu(e,item);return}
        const command=e.metaKey||e.ctrlKey;
        if(command&&!e.shiftKey&&e.key.toLowerCase()==='c'){
            e.preventDefault();e.stopPropagation();
            if(!e.repeat)void run(()=>copyFiles(selectionSet.has(item.id)?selectedItems.map(i=>i.id):[item.id]));
            return;
        }
        if(command&&e.key.toLowerCase()==='a'){
            e.preventDefault();e.stopPropagation();selection=items.map(row=>row.id);selectionAnchor=item.id;return;
        }
        if(e.key==='Escape'&&!expanded&&!menu&&selection.length){
            e.preventDefault();e.stopPropagation();clearSelection();return;
        }
        if(e.code==='Space'&&e.ctrlKey&&!e.metaKey){
            e.preventDefault();e.stopPropagation();toggleSelection(item.id);return;
        }
        if((e.code==='Space'||e.key==='f')&&!command){
            e.preventDefault();e.stopPropagation();
            if(e.repeat)return;
            if(active!==item.id||!showPreview||!source)void inspect(item.id);
            await tick();
            if(item.id===active&&showPreview&&!dialog.querySelector('.dock :focus'))expandPreview();
            return;
        }
        const lengths=gridElement?getComputedStyle(gridElement).gridTemplateColumns.split(' ').length:1;
        const cols=Math.max(1,lengths);
        let target=n;
        switch(e.key){
            case 'ArrowLeft':target=n-1;break;
            case 'ArrowRight':target=n+1;break;
            case 'ArrowUp':target=n-cols;break;
            case 'ArrowDown':target=n+cols<grid.length?n+cols:(n<Math.floor((grid.length-1)/cols)*cols?grid.length-1:n);break;
            case 'Home':target=0;break;
            case 'End':target=grid.length-1;break;
            default:return;
        }
        e.preventDefault();e.stopPropagation();
        const next=grid[target];
        if(!next)return;
        if(e.shiftKey)chooseRange(next.id,item.id,command);
        else if(!command)chooseSingle(next.id);
        await moveGridFocus(next.id);
    }
    function openMenu(event:MouseEvent|KeyboardEvent,item:TodayItem){
        event.preventDefault();
        event.stopPropagation();
        if(!selectionSet.has(item.id))chooseSingle(item.id);
        cardFocus=item.id;
        const opener=event.currentTarget as HTMLElement;
        const rect=opener.getBoundingClientRect();
        const mouse=event instanceof MouseEvent && (event.clientX!==0||event.clientY!==0);
        menu={item,opener,x:mouse?event.clientX:rect.left,y:mouse?event.clientY:rect.bottom};
    }
    function mediaActions(item:TodayItem):ActionMenuItem[]{
        const kept=picks.includes(item.id);
        const copy=(value:string,message:string)=>run(async()=>{await navigator.clipboard.writeText(value);status=message});
        return [
            {id:'preview',label:'Preview in Cull',action:()=>inspect(item.id)},
            {id:'finder',label:'Reveal in Finder',action:()=>run(()=>revealItemInDir(item.path))},
            {id:'open',label:'Open with Default App',action:()=>run(()=>openPath(item.path))},
            {id:'files',label:'Copy for Finder',separatorBefore:true,action:()=>run(()=>copyFiles(selectionSet.has(item.id)?selectedItems.map(i=>i.id):[item.id]))},
            {id:'path',label:'Copy Path',action:()=>copy(item.path,'Path copied')},
            {id:'filename',label:'Copy Filename',action:()=>copy(base(item.path)??item.path,'Filename copied')},
            {id:'chat',label:'Open Codex Chat',hidden:!item.thread,action:()=>run(()=>todayChat(item.id))},
            {id:'keep-selected',label:'Add '+selectedItems.length+' to Picks',hidden:selectedItems.length<2,separatorBefore:true,action:keepSelection},
            {id:'keep',label:kept?'Remove from Picks':'Keep in Collection',separatorBefore:true,
                action:()=>togglePick(item.id)},
        ];
    }
    function stopPlaylist(){
        playlistRun++;playlistPlayer?.pause();
        playlist=undefined;playlistSrc='';playlistError='';playlistHint='';
    }
    function returnToPicks(){
        const backToGrid=playlistFromGrid;
        stopPlaylist();picksOpen=!backToGrid;
        if(backToGrid&&focusableCard)void moveGridFocus(focusableCard);
    }
    function togglePicks(deletion=false){
        if(deletionPanel!==deletion)picksOpen=false;
        deletionPanel=deletion;
        if(deletion && playlist)stopPlaylist();
        if(playlist){returnToPicks();return}
        picksOpen=!picksOpen;if(picksOpen)player?.pause();
    }
    async function playPickedVideos(){
        if(playlistPending)return;
        if(!pickedVideos.length){status='Keep a video before playing Picks.';return}
        await playQueue(pickedVideos,false,missingPicks?'Unavailable picks aren’t in this playlist.':'');
    }
    async function playSelectedVideos(){
        await playQueue(selectedVideos.map(item=>({id:item.id,name:base(item.path)??'Video'})),true,'');
    }
    async function playQueue(queue:{id:string;name:string}[],fromGrid:boolean,hint:string){
        if(playlistPending||!queue.length)return;
        player?.pause();
        deletionPanel=false;playlist=queue.map(clip=>({...clip}));playlistFromGrid=fromGrid;picksOpen=false;
        playlistHint=hint;
        await loadPlaylistClip(0);
    }
    async function loadPlaylistClip(position:number){
        if(!playlist || playlistPending || position<0 || position>=playlist.length)return;
        const clip=playlist[position];
        const token=++playlistRun;
        playlistPlayer?.pause();
        playlistSrc='';playlistError='';playlistFinished=false;playlistPosition=position;playlistPending=true;
        const stillHere=()=>dialog.open && token===playlistRun && !!playlist;
        try{
            const path=await todayPlayback(clip.id);
            if(!stillHere())return;
            playlistSrc=url(path);
            await tick();
            if(stillHere()&&playlistPlayer){
                try{await playlistPlayer.play()}
                catch(e){
                    if(stillHere() && e instanceof DOMException && e.name!=='NotAllowedError' && e.name!=='AbortError')
                        playlistError='Couldn’t play this clip. Try again or move to the next clip.';
                }
            }
        }catch(e){
            if(stillHere()){
                const issue=issueFor(e);
                playlistError=issue==='cloud'?'This clip is in iCloud. Open it from Picks to download it.':
                    issue==='space'?'There’s not enough free space to prepare this clip.':String(e);
            }
        }finally{playlistPending=false}
    }
    function playlistEnded(){
        if(!playlist || playlistPending || !playlistPlayer?.ended)return;
        if(playlistPosition+1<playlist.length)void loadPlaylistClip(playlistPosition+1);
        else playlistFinished=true;
    }
    async function prepare(localOnly=false){
        confirmSet='';
        stopPlaylist();deletionPanel=false;picksOpen=true;player?.pause();draft=undefined;shareIssue='';
        if(!picks.length){shareIssue='Keep at least one file before preparing a share.';return}
        if(missingPicks){
            shareIssue=historyLoaded
                ? 'Remove unavailable picks or restore their source files before sharing.'
                : 'Still checking sources. Try again when the scan finishes.';
            return;
        }
        sharePending=true;
        localDraft=localOnly;
        const sourceIds=[...picks];
        const ids=localOnly?[...localPicks]:sourceIds, set=name, generation=openGeneration;
        // Downloads are authorized only for originals disclosed in this view.
        const allowed=new Set(localOnly?[]:cloudPicks);
        const sameCollection=()=>dialog.open&&generation===openGeneration&&set===name&&JSON.stringify(sourceIds)===JSON.stringify(picks);
        let file='';
        try{
            if(ids.length>100)throw new Error('Select up to 100 files.');
            for(const [n,id] of ids.entries()){
                if(!sameCollection())return;
                file=base(index.get(id)?.path??'')||('Pick '+(n+1));
                shareProgress='Checking files…';
                if(!allowed.has(id)){
                    if(await todayDownload(id,false)!=='ready'){
                        throw new Error('Original is no longer local. Refresh files and check Picks.');
                    }
                    continue;
                }
                const ready=await ensureLocal(id,true,sameCollection,()=>{
                    shareProgress=`Downloading ${file} from iCloud (${n+1}/${ids.length})…`;
                });
                if(!sameCollection())return;
                if(!ready)throw new Error('Still waiting for iCloud. Try again when the download finishes.');
            }
            file='';
            shareProgress='Creating review copies…';
            const result=await todayPrepare(ids);
            if(sameCollection()){draft=result;player?.pause()}
        }catch(e){
            if(sameCollection()){
                shareIssue=file ? file+' — '+String(e) : String(e);
            }
        }finally{sharePending=false}

    }
    function returnToDay(kind:'today'|'yesterday'='today'){
        day=reviewDay(kind);rangeEnd='';search='';scope='all';limit=48;status='';
        void refresh();
    }
    async function execute(ids:string[]){
        if(stale||dictationChanged){status='View changed. Re-enter the command.';return}
        const a=parseAction(input,typed??ids);
        if(!a){status='Unrecognized command or hidden number. Nothing changed.';return}
        input='';clearBinding();
        switch(a.kind){
            case 'today':
            case 'yesterday':
                returnToDay(a.kind);
                break;
            case 'keep':case 'drop':case 'first':change(changeSet(picks,a.kind,a.ids));break;
            case 'mark':case 'unmark':setMarks(changeSet(marked,a.kind==='mark'?'keep':'drop',a.ids));break;
            case 'undo': undoPick();break;
            case 'playlist':await playPickedVideos();break;
            case 'play':case 'open':stopPlaylist();await inspect(a.ids[0],a.kind==='play');break;
            case 'chat': {
                if(!showPreview || !current){status='Select a file first.';break}
                if(current.thread){await todayChat(active);break}
                const [first,second]=related;
                if(first && (first.evidence!=='folder'||!second) && first.evidence!==second?.evidence){
                    await todayChat(active,first.id);break;
                }
                status=checkingChats?'Finding chats…':first?'Choose a chat in the preview.':'No linked chat for this file.';
                break;
            }
            case 'prepare':
                if(cloudJob?.polling||bulkDownload||sharePending){status='Wait for the current download to finish.';break}
                if(cloudPicks.length && confirmSet!==shareSignature){
                    stopPlaylist();player?.pause();draft=undefined;picksOpen=true;deletionPanel=false;
                    confirmSet=shareSignature;
                    status='Check the iCloud download in Picks.';
                }else await prepare();
                break;
            case 'pause':(playlistPlayer??player)?.pause();break;
            case 'resume':await (playlistPlayer??player)?.play();break;
            case 'back':{const media=playlistPlayer??player;if(media)media.currentTime=Math.max(0,media.currentTime-2);break}
            case 'note':
                if(!current){status='Open an item first';return}
                (notes[active]??=[]).push({text:a.text,at:player?.currentTime??0});
                save();status=unsaved?'':'Private note saved';break;
        }
    }
    function undoPick(){
        cleanupUndoCount=0;
        const previous=undo.pop();
        if(!previous){status='Nothing to undo';return}
        if(previous.kind==='marks'){
            marked=previous.ids;status='Deletion marks restored';save();return;
        }
        sets[name]=previous.ids;draft=undefined;shareIssue='';save();
        status='Undid last change to '+name;
    }
    let expanded=$state(false);
    let stage=$state<HTMLDivElement>();
    // Keep the current clip and its neighbors reachable after removing a pick.
    let reviewOrder=$state<string[]>([]);
    let sequence=$derived(fromPicks ? reviewOrder : items.map(item=>item.id));
    let position=$derived(sequence.indexOf(active));
    function expandPreview(){
        if(!stage || expanded)return;
        if(fromPicks){
            reviewOrder=(fromDeletion?marked:picks).filter(id=>index.has(id));
            if(!reviewOrder.includes(active))reviewOrder.unshift(active);
        }
        chosenChat=contextThread??'';
        draftMessage='';
        expanded=true;
        stage.focus({preventScroll:true});
        if(!document.fullscreenElement)void stage.requestFullscreen?.().catch(()=>{});
    }
    function finishPreview(){
        expanded=false;
        if(!fromPicks && dialog?.open && active)void moveGridFocus(active);
    }
    function collapsePreview(){
        if(!expanded)return;
        if(stage && document.fullscreenElement===stage){
            void document.exitFullscreen().catch(finishPreview);
        }else finishPreview();
    }
    function previewKey(e:KeyboardEvent){
        if(quitDialog?.open){
            // Consume Escape before WebKit can forward it to the restored Picks input.
            if(e.key==='Escape' && !e.isComposing){
                e.preventDefault();
                e.stopPropagation();
                if(!e.repeat)void finishQuit(false);
            }
            return;
        }
        if(dialog?.open && !menu && !playlist && !e.isComposing && !e.metaKey && !e.ctrlKey && !e.altKey &&
            (e.key==='>' || (e.shiftKey && (e.key==='.' || e.code==='Period'))) &&
            !(e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.matches('input,textarea,select')))){
            e.preventDefault();e.stopPropagation();
            if(!e.repeat){
                // Full screen has only two overlay states. The grid also has a file details level.
                detail=minimal?(expanded?'compact':'details'):detail==='details'?'compact':'preview';
                if(expanded)stage?.focus({preventScroll:true});
                else if(e.target instanceof HTMLElement){
                    const card=e.target.closest('article')?.querySelector<HTMLButtonElement>('.card');
                    if(card?.dataset.itemId)void moveGridFocus(card.dataset.itemId);
                }
            }
            return;
        }
        if(!expanded || e.altKey || e.ctrlKey || e.metaKey)return;
        if(e.isComposing || e.target instanceof HTMLSelectElement)return;
        if(!e.shiftKey && (e.code==='KeyD'||e.key.toLowerCase()==='d') && current && previewIssue!=='changed' && (current.cloud||previewIssue==='cloud')){
            e.preventDefault();e.stopPropagation();
            if(!e.repeat&&!busy)void downloadFile(active);
            return;
        }
        if(current && markKey(e,[active]))return;
        if(!e.shiftKey && (e.key===LOUPE_REGENERATE_KEY || e.code==='KeyR')){
            e.preventDefault();e.stopPropagation();
            if(!e.repeat)regeneratePreview();
            return;
        }
        if(e.key===LOUPE_TOGGLE_KEY && !e.shiftKey){
            if(e.target instanceof HTMLButtonElement)return;
            e.preventDefault();e.stopPropagation();
            if(!e.repeat && current && !busy && !sharePending)togglePick(active);
            return;
        }
        const step=loupeStep(e.key);
        if(!step)return;
        // Handle before native video controls can seek or change volume.
        e.preventDefault();e.stopPropagation();
        const next=clampFocusIndex(position,step,sequence.length);
        if(position<0 || next===position)return;
        if(!fromPicks && next>=limit)limit+=48;
        player?.pause();
        stage?.focus({preventScroll:true});
        void inspect(sequence[next],false,fromPicks);
    }
    async function refreshSelection(){
        const path=current?.path;
        await refresh();
        const next=feed.items.find(item=>item.path===path);
        if(next)await inspect(next.id,false,fromPicks);
        else status='This file is no longer available.';
    }
    function shortcut(e:KeyboardEvent){
        if(quitDialog?.open)return;
        if(dialog?.open&&!expanded&&!menu&&!e.isComposing&&!e.altKey){
            const edit=e.target instanceof HTMLElement&&(e.target.isContentEditable||e.target.matches('input,textarea,select'));
            if(!e.shiftKey&&(e.metaKey||e.ctrlKey)&&(e.code==='KeyF'||e.key.toLowerCase()==='f')){e.preventDefault();e.stopPropagation();dialog.querySelector<HTMLInputElement>('.media-search')?.focus({preventScroll:true});return}
            if(!edit&&!e.metaKey&&!e.ctrlKey&&(e.key==='/'||(!e.shiftKey&&e.code==='Slash'))){e.preventDefault();e.stopPropagation();dialog.querySelector<HTMLInputElement>('.command')?.focus({preventScroll:true});return}
        }
        if(e.key==='Escape'&&sourcesDisclosure?.open&&sourcesDisclosure.contains(document.activeElement)){
            e.preventDefault();sourcesDisclosure.open=false;sourcesDisclosure.querySelector('summary')?.focus();return;
        }
        if(!dialog?.open)return;
        if((e.metaKey||e.ctrlKey)&&!e.altKey&&!e.shiftKey&&(e.code==='KeyZ'||e.key.toLowerCase()==='z')){
            const target=e.target;
            if(target instanceof HTMLElement && (target.isContentEditable || target.matches('textarea,input:not(.command)') ||
                (target instanceof HTMLInputElement && target.value)))return;
            e.preventDefault();
            if(!busy&&!sharePending&&!e.repeat)undoPick();
            return;
        }
        if(expanded){
            if(e.key==='Escape'||e.key==='f'){e.preventDefault();collapsePreview()}
            return;
        }
        if(e.key==='Escape'&&playlist&&!recording&&!finishing){e.preventDefault();returnToPicks();return}
        if(e.key==='Escape'&&(recording||finishing)){e.preventDefault();cancelInput()}
        if(e.altKey&&e.code==='Space'){e.preventDefault();if(!e.repeat&&!recording&&!busy&&!finishing){holding=true;void mic()}}
    }
    // Render only cards near the viewport. Bound parallel native decodes.
    const failedPosters=new Set<string>();
    let revisions=$state<Record<string,number>>({});
    let posters=$state<Record<string,string>>({});
    let durations=$state<Record<string,string>>({});
    let durationQueue=Promise.resolve();
    function refreshPoster(id:string){
        failedPosters.delete(id);
        delete cloudPosters[id];
        revisions[id]=(revisions[id]??0)+1;
    }
    let pending=Promise.resolve();
    function poster(node:HTMLDivElement,id:string){
        let alive=true;
        const img=node.querySelector('img')!;
        const label=node.querySelector('span')!;
        const observer=new IntersectionObserver(entries=>{
            if(!entries.some(e=>e.isIntersecting))return;
            observer.disconnect();
            if(index.get(id)?.video && !durations[id]){
                durationQueue=durationQueue.then(async()=>{
                    if(!alive||!dialog.open||durations[id])return;
                    const length=clipDuration(await todayDuration(id).catch(()=>null));
                    if(alive&&length)durations[id]=length;
                });
            }
            pending=pending.then(async()=>{
                if(!alive||!dialog.open)return;
                try{
                    const p=await todayPreview(id,true);
                    if(!alive)return;
                    img.onload=()=>{
                        // Show the top of long page captures without cropping portrait videos.
                        img.toggleAttribute('data-tall', !index.get(id)?.video && img.naturalHeight > 3 * img.naturalWidth);
                        delete cloudPosters[id];
                        failedPosters.delete(id);
                        img.hidden=false;
                        label.hidden=true;
                    };
                    img.onerror=()=>{failedPosters.add(id);img.hidden=true;label.hidden=false;label.textContent='No preview'};
                    img.src=url(p);
                    posters[id]=img.src;
                }catch(e){
                    if(!alive)return;
                    failedPosters.add(id);
                    const reason=issueFor(e);
                    if(reason==='cloud')cloudPosters[id]=true;
                    label.textContent=reason==='cloud'?'In iCloud':reason==='space'?'Low disk space':'No preview';
                }
            });
        });
        observer.observe(node);
        return {destroy(){alive=false;observer.disconnect();img.onload=null;img.onerror=null}};
    }

</script>

<svelte:window onkeydowncapture={previewKey} onkeydown={shortcut} onkeyup={e=>{if(e.code==='Space'&&holding){holding=false;if(recording)void mic();else resetMic()}}} />
{#snippet saveFeedback()}
    {#if unsaved}
        <div class="save-warning" class:conflicted={conflict!==undefined}>
            {#if conflict!==undefined}
                <span role="alert" id="inline-copy-feedback">{copyError||bothError||(bothName?'Another window saved changes.':'Another window saved changes. Replacing will overwrite them.')}</span>
                {#if bothName}
                    <label class="copy-field">
                        New collection name
                        <input value={copyValue} autocomplete="off" spellcheck="false"
                            aria-invalid={!!copyError} aria-describedby="inline-copy-feedback"
                            oninput={e=>{editCopyName(e.currentTarget.value)}}
                            onkeydown={e=>{
                                if(e.isComposing)return;
                                if(e.key==='Enter'){
                                    e.preventDefault();
                                    if(!e.repeat)saveInline();
                                }else if(e.key==='Escape'){
                                    e.preventDefault();
                                    editCopyName();
                                    e.currentTarget.blur();
                                }
                            }}/>
                    </label>
                {/if}
                <div class="save-actions">
                    {#if bothName}<button type="button" class="both" disabled={!!copyError} onclick={saveInline}>Save Both</button>{/if}
                    <button type="button" onclick={()=>save(true)}>Replace saved</button>
                </div>
            {:else}
            <span role="alert">{retryFailures ? `Retry ${retryFailures} failed. Changes not saved.` : 'Changes not saved.'} Quitting will lose them.</span>
            <button type="button" onclick={()=>save(true)}>Retry save</button>
            {/if}
        </div>
    {:else if recovered}
        <div class="save-success" role="status">{savedCopy?`Saved both. Now viewing “${savedCopy}”.`:'Changes saved'}</div>
    {/if}
{/snippet}
<dialog bind:this={dialog} data-today aria-label="Today media review" onclose={close}>
    <header>
        <h2><button class="today-heading" type="button" aria-label="Show today" title="Return to today" onclick={()=>returnToDay()}>Today</button></h2>
        <div class="browse-tools">
        <ReviewDatePicker value={day} end={rangeEnd} onchange={(next,last)=>{day=next;rangeEnd=last;limit=48}}/>
        <div class="media-filters" role="group" aria-label="Media filters">
            {#each filters as filter (filter.key)}
                <button class="icon filter-icon" type="button" aria-label={filter.label} title={filter.label} aria-pressed={scope===filter.key} onclick={()=>toggleFilter(filter.key)}>
                    <svg aria-hidden="true" width="17" height="17" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d={filter.icon}/></svg><span>{filter.key==='generated'?'Generated':filter.label}</span>
                </button>
            {/each}
        </div>
        </div>
        <div class="window-tools">
        <button title="Compact grid" aria-label="Compact grid" aria-pressed={dense} onclick={flipDensity}><svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor">{#each [1,6,11] as x}{#each [1,6,11] as y}<rect {x} {y} width="3.5" height="3.5" rx=".5"/>{/each}{/each}</svg></button>
        <button class="icon" type="button" aria-label="Refresh files" title="Refresh files" disabled={busy||scanning} onclick={()=>void refresh()}>
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 6A5.7 5.7 0 1 0 14 9"/><path d="M13.5 2.4V6H9.9"/></svg>
        </button>
        <button class="picks-toggle" type="button" aria-expanded={picksOpen&&!deletionPanel} onclick={()=>togglePicks()}>Picks {picks.length}</button>
        {#if marked.length || (picksOpen && deletionPanel)}
            <button type="button" class="mark" aria-expanded={picksOpen&&deletionPanel} onclick={()=>togglePicks(true)}>For deletion {marked.length}</button>
        {/if}
        <button class="end icon" type="button" aria-label="Close Today" title="Close Today (Esc)" onclick={()=>dialog.close()}>
            <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
                <path d="m4 4 8 8m0-8-8 8"/>
            </svg>
        </button>
        </div>
    </header>
    <div class="activity-strip">
    {#if selectedItems.length && !playlist}
        <div class="selection-actions" role="group" aria-label="Selection actions">
            <strong role="status">{selectedItems.length} selected</strong>
            <button type="button" onclick={keepSelection}>Add to Picks</button>
            <button type="button" class="mark" title="Toggle deletion marks (X)" onclick={()=>toggleMarks(selectedIds)}>{selectedIds.every(id=>markedSet.has(id))?'Unmark':'Mark for deletion'}</button>
            {#if selectedVideos.length}<button type="button" onclick={()=>void playSelectedVideos()}>Play selected</button>{/if}
            <button type="button" disabled={busy} title="Copy files (⌘C), then move in Finder with ⌥⌘V" onclick={()=>run(()=>copyFiles(selectedItems.map(i=>i.id)))}>Copy for Finder</button>
            <button type="button" class="quiet-action" onclick={clearSelection}>Clear</button>
        </div>
    {/if}
    {#if !picksOpen}{@render saveFeedback()}{/if}
    <div class="feed-status" role="status">
        {#if historyLoaded || feed.items.length}<strong>{items.length} {items.length===1?'file':'files'}</strong>{/if}
        {#if scanning}<span>{historyLoaded?'Refreshing files…':feed.items.length?'Showing recent files · checking other dates…':'Scanning files… Check for a macOS Documents prompt.'}</span>
        {:else if feed.projects_unavailable}<span>Can’t read Documents/Codex. Check Documents access in System Settings → Privacy &amp; Security → Files and Folders.</span>
        {:else if scanFailed}<span>Couldn’t scan all sources. Try Refresh.</span>
        {:else if feedMessage && (input.trim()||recording||finishing)}<span>{feedMessage}</span>{/if}
    </div>
    {#if bulkDownload || !playlist}
        <div class="cloud-download-actions" role="group" aria-label="iCloud downloads for this view">
            {#if bulkDownload}
                <span role="status">{bulkDownload.state.ready} of {bulkDownload.state.total} ready{bulkDownload.state.failed?` · ${bulkDownload.state.failed} failed`:''}</span>
                <button type="button" disabled={bulkDownload.stop} onclick={()=>{if(bulkDownload)bulkDownload.stop=true}}>{bulkDownload.stop?'Stopping after this file…':'Stop after this file'}</button>
            {:else}
                <button class="quiet-action" class:empty-download={!offlineIds.length} type="button" title="Download only the cloud files visible in the grid"
                    disabled={!offlineIds.length||!!cloudJob?.polling||busy||sharePending||scanning} onclick={()=>void downloadOfflineView()}>Download visible offline media ({offlineIds.length})</button>
            {/if}
        </div>
    {/if}
    <details class="sources" bind:this={sourcesDisclosure}>
        <summary>Sources</summary>
        <div class="source-panel">
        {#if feed.skipped}<p>{feed.skipped} unavailable</p>{/if}
        <p><strong>Codex images</strong> ~/.codex/generated_images</p>
        <p><strong>Codex projects</strong> ~/Documents/Codex</p>
        {#each feed.folders as path}
            <p>{path} <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(path);await refresh()})}>Stop watching</button></p>
        {/each}
        <button disabled={busy||scanning} onclick={()=>run(async()=>{await todayFolder(null);await refresh()})}>Add folder</button>
        </div>
    </details>
    </div>
    <div class="columns" class:with-inspector={!playlist&&(showPreview||picksOpen)}>
        {#if playlist}
            <section class="playlist" aria-label="Selected videos">
                <div class="playlist-head">
                    <button type="button" class="playlist-back" onclick={returnToPicks}>‹ {playlistFromGrid?'Back to grid':'Back to Picks'}</button>
                    <span role="status">Clip {playlistPosition+1} of {playlist.length} · {playlist[playlistPosition]?.name}</span>
                </div>
                <div class="playlist-stage">
                    <!-- Keep the player mounted across the queue so browser playback permissions and volume stay with it. -->
                    <CaptionedVideo bind:player={playlistPlayer} src={playlistSrc} onended={playlistEnded} label="Selected video player" />
                    {#if playlistPending && !playlistSrc}<p role="status">Preparing this clip…</p>
                    {:else if playlistError}<p role="alert">{playlistError}</p>{/if}
                </div>
                <div class="playlist-controls">
                    <button type="button" disabled={playlistPosition===0||playlistPending} onclick={()=>void loadPlaylistClip(playlistPosition-1)}>Previous clip</button>
                    {#if playlistFinished}<button type="button" class="playlist-back" onclick={()=>void loadPlaylistClip(0)}>Replay all</button>{/if}
                    {#if playlistError}<button type="button" class="playlist-back" onclick={()=>void loadPlaylistClip(playlistPosition)}>Retry clip</button>{/if}
                    <button type="button" disabled={playlistPosition+1>=playlist.length||playlistPending} onclick={()=>void loadPlaylistClip(playlistPosition+1)}>Next clip</button>
                </div>
                {#if playlistFinished}<p role="status">End of selected videos.</p>{/if}
                {#if playlistHint}<p>{playlistHint}</p>{/if}
            </section>
        {:else}
        <section aria-label="Numbered media">
            <div class="grid" class:dense class:minimal class:detailed={detail==='details'} bind:this={gridElement}>
                {#each grid as item,n (item.id)}
                    <article class:target={targets.includes(item.id)} class:danger={action?.kind==="mark"} class:selected={selectionSet.has(item.id)} use:trackCloudCard={item.cloud?item.id:undefined}>
                        <button class="card" data-item-id={item.id} tabindex={focusableCard===item.id?0:-1}
                            aria-pressed={selectionSet.has(item.id)} aria-describedby={[
                                item.cloud||cloudPosters[item.id]?'cloud-'+item.id:'',
                                !minimal&&durations[item.id]?'duration-'+item.id:'',
                            ].filter(Boolean).join(' ')||undefined}
                            aria-current={active===item.id?true:undefined} title={item.path} aria-label={'Open '+(n+1)+' '+base(item.path)}
                            onclick={e=>cardClick(e,item)} oncontextmenu={e=>openMenu(e,item)} onkeydown={e=>void cardKey(e,item,n)}>
                            {#key revisions[item.id]}
                                <div class="poster" use:poster={item.id}>
                                    <img alt="" hidden/><span class="preview-message">Waiting for preview…</span>
                                    {#if !minimal}<span class="number">{n+1}</span>{/if}
                                    {#if item.cloud || cloudPosters[item.id]}
                                        <span class="cloud-mark" id={'cloud-'+item.id} title="Original in iCloud" aria-label="Original in iCloud">
                                            <svg width="15" height="12" viewBox="0 0 18 14" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M5 12a4 4 0 0 1-.7-8A5 5 0 0 1 14 5a3.5 3.5 0 0 1 0 7Z"/></svg>
                                        </span>
                                    {:else if minimal}
                                        <svg class="missing-preview" aria-hidden="true" width="21" height="21" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="2" y="3" width="16" height="14" rx="2"/><path d="m3 15 5-6 4 4 2-2 3 4"/></svg>
                                    {/if}
                                    {#if !minimal && item.video && durations[item.id]}<span class="duration" id={'duration-'+item.id}>{durations[item.id]}</span>{/if}
                                </div>
                            {/key}
                            {#if !minimal}
                                <span class="file-line">
                                    <span class="filename">{base(item.path)}</span>
                                    {#if detail==='details'}
                                        <span class="file-info">
                                            <span>{item.generated?'Codex image':item.codex_project?'Codex project':'Folder'}</span>
                                            {#if item.size_bytes!==undefined}<span>{fileSize(item.size_bytes)}</span>{/if}
                                        </span>
                                    {/if}
                                    <time title="Last modified" datetime={new Date(item.modified).toISOString()}>{detail==='details'?cardDate.format(item.modified)+' · ':''}{time(item.modified)}</time>
                                </span>
                            {/if}
                        </button>
                        <div class="card-tools">
                            <button class="keep" tabindex={focusableCard===item.id?0:-1} aria-pressed={picks.includes(item.id)}
                                aria-label={'Keep '+(n+1)} title={picks.includes(item.id)?'Remove from '+name:'Keep in '+name} onclick={()=>togglePick(item.id)}>
                                <svg aria-hidden="true" width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m3 10 5 5 9-10"/></svg>
                            </button>
                            <button class="mark" tabindex={focusableCard===item.id?0:-1} aria-pressed={markedSet.has(item.id)}
                                aria-label={'Mark for deletion '+(n+1)} aria-keyshortcuts="X" title={markedSet.has(item.id)?'Unmark (X)':'Mark for deletion (X)'} onclick={()=>toggleMarks([item.id])}>
                                <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" fill="none">
                                    <path d="M3 15V2M3 2h10l-2 3.5L13 9H3" fill={markedSet.has(item.id)?'currentColor':'none'}/>
                                </svg>
                            </button>
                            {#if item.thread}
                                <button class="chat" tabindex={focusableCard===item.id?0:-1} title={item.title||'Open in Codex'} aria-label={'Open chat for '+(n+1)+' '+item.title} onclick={()=>run(()=>todayChat(item.id))}>
                                    <svg aria-hidden="true" width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M2 2h12v9H7l-4 3v-3H2z"/></svg>
                                </button>
                            {/if}
                        </div>
                    </article>
                {/each}
            </div>
            {#if !items.length&&!scanning&&(historyLoaded||scanFailed)}
                <p>{scope==='generated'?'No Codex-generated images match.':scope==='codex-images'?'No Codex images match.':scope==='videos'?'No videos match.':'No media matches.'}</p>
                {#if day}<button onclick={()=>{day='';rangeEnd='';limit=48}}>Show all dates</button>{/if}
                {#if scope!=='all'}<button onclick={()=>{scope='all';limit=48}}>Show all media</button>{/if}
                {#if search}<button onclick={()=>{search='';limit=48}}>Clear search</button>{/if}
            {/if}
            {#if limit<items.length}<button onclick={()=>limit+=48}>Show more</button>{/if}
        </section>
        {#if showPreview && current}
        <section class="inspector" class:reviewing={expanded} aria-label="File preview" aria-busy={previewPending}>
            <h3 class="preview-title" title={base(current.path)}>{base(current.path)}</h3>
            <div class="media-stage" class:expanded bind:this={stage} tabindex="-1"
                onfullscreenchange={()=>{if(expanded && !document.fullscreenElement)finishPreview()}}>
            {#if source && current.video}
                <video controls controlslist="nofullscreen" muted playsinline bind:this={player} src={source} aria-label="Review clip"></video>
            {:else if source && expanded}
                <img class="full-image" src={source} alt={base(current.path)}/>
            {:else if source}
                <button class="image-preview" aria-label="View full screen" onclick={expandPreview}>
                    <img src={source} alt={base(current.path)}/>
                    <span aria-hidden="true">⤢</span>
                </button>
            {:else if previewPending}<p role="status">Preparing preview…</p>
            {:else if previewIssue==='changed'}
                <p role="status">This file has changed.</p>
            {:else if previewIssue==='cloud'}
                {@const job=cloudJob?.id===active?cloudJob:undefined}
                {#if posters[active]}<img src={posters[active]} alt="Cached thumbnail"/>{/if}
                <p class="cloud-note" role="status"><strong>In iCloud</strong><span>{job?.message||'Download this file to preview it on this Mac.'}</span></p>
            {:else if previewIssue==='space'}<p role="status">There isn’t enough disk space to make a preview. Free some space, then retry.</p>
            {:else if previewIssue}<p role="status">Couldn’t preview this file. You can try again or open it in Finder.</p>{/if}
            {#if expanded && previewIssue!=='changed' && (current.cloud||previewIssue==='cloud')}
                <div class="stage-download">
                    <button class="download-button" type="button" aria-keyshortcuts="D" title="Download from iCloud (D)"
                        disabled={!!cloudJob?.polling||!!bulkDownload||busy||sharePending} onclick={()=>void downloadFile(active)}>
                        {cloudJob?.id===active&&cloudJob.polling?'Waiting for iCloud…':'Download from iCloud'} <kbd>D</kbd>
                    </button>
                    {#if source && cloudJob?.id===active}<span role="status">{cloudJob.message}</span>{/if}
                </div>
            {/if}
            {#if !expanded && current.video && source}
                <button class="stage-toggle" aria-label="View full screen" onclick={expandPreview}>⤢</button>
            {/if}
            {#if expanded}
                <div class="stage-caption" class:quiet={minimal && !draftMessage && matches.length<2}>
                    <div class="stage-identity" aria-live="polite">
                        <span class="stage-position">{position+1} / {sequence.length}</span> <span class="stage-name" title={base(current.path)}>{base(current.path)}</span>
                    </div>
                    <div class="stage-actions" role="group" aria-label="Full-screen actions">
                    <button class="keep" aria-pressed={picks.includes(active)} aria-keyshortcuts="Space"
                        aria-label={'Keep in '+name} title={(picks.includes(active)?'Remove from ':'Add to ')+name+' (Space)'}
                        disabled={busy||sharePending} onclick={()=>togglePick(active)}>
                        {picks.includes(active)?'Kept':'Keep'} <kbd>Space</kbd>
                    </button>
                    <button class="mark" aria-pressed={markedSet.has(active)} aria-keyshortcuts="X"
                        aria-label="Mark for deletion" title="Toggle deletion mark (X)" onclick={()=>toggleMarks([active])}>
                        {markedSet.has(active)?'Marked':'Mark for deletion'} <kbd>X</kbd>
                    </button>
                    {#if !current.thread && matches.length>1}
                        <select aria-label="Codex chat for regeneration" bind:this={chatPicker} bind:value={chosenChat}
                            onchange={()=>stage?.focus({preventScroll:true})}>
                            <option value="">Choose chat</option>
                            {#each matches as chat (chat.id)}
                                <option value={chat.id}>{chat.title||chat.id}</option>
                            {/each}
                        </select>
                    {/if}
                    {#if current.thread || matches.length || checkingChats}
                        <button class="chat" type="button" aria-label="Regenerate in Codex"
                            aria-keyshortcuts={LOUPE_REGENERATE_KEY} title="Open an unsent draft in Codex (R)"
                            disabled={busy||sharePending} onclick={regeneratePreview}>
                            Regenerate ↗ <kbd>R</kbd>
                        </button>
                    {/if}
                    </div>
                    <button class="stage-close" type="button" aria-label="Exit full screen" title="Exit full screen (Esc)" onclick={collapsePreview}>
                        <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M5 5l8 8m0-8-8 8"/></svg>
                    </button>
                    {#if draftMessage}<span class="stage-message" role="status">{draftMessage}</span>{/if}
                </div>
            {/if}
            </div>
            {#if source && current.cloud}<p class="related-context" role="status">{cloudJob?.id===active?cloudJob.message:'Cached preview · Original in iCloud'}</p>{/if}
            <div class="row file-actions">
                {#if previewIssue==='changed'}
                    <button class="download-button" disabled={scanning} onclick={()=>void refreshSelection()}>Refresh file</button>
                {:else if previewIssue==='cloud'||current.cloud}
                    {@const job=cloudJob?.id===active?cloudJob:undefined}
                    <button class="download-button" type="button" disabled={!!cloudJob?.polling||!!bulkDownload||busy||sharePending} onclick={()=>void downloadFile(active)}>{job?.polling?'Waiting for iCloud…':'Download'}</button>
                    {#if job?.message.startsWith('Still waiting')}<button type="button" onclick={()=>void downloadFile(active,false)}>Check status</button>{/if}
                {:else if previewIssue}<button onclick={()=>void inspect(active,false,fromPicks)}>Retry preview</button>{/if}
                <button onclick={()=>run(()=>revealItemInDir(current!.path))}>Reveal in Finder</button>
                {#if fromPicks}<button type="button" onclick={()=>{deletionPanel=fromDeletion;picksOpen=true;player?.pause()}}>{fromDeletion?'Back to deletion list':'Back to Picks'}</button>{/if}
            </div>
            {#snippet contextAction(thread:string|null)}
                <button class="chat" disabled={busy} aria-expanded={contextThread===thread}
                    onclick={()=>run(()=>showContext(thread))}>Context &amp; regenerate</button>
                {#if contextThread===thread}
                    <div class="session-context">
                        {#if contextText}<strong>Prompt or request from this turn</strong><p data-native-text-menu>{contextText}</p>
                        {:else}<p>No request matched this file in the local session.</p>{/if}
                        <label>Regeneration draft
                            <textarea rows="4" bind:value={regeneration}></textarea>
                        </label>
                        <button class="chat" disabled={busy||!regeneration.trim()} onclick={()=>run(()=>openDraft(thread))}>Open draft in Codex ↗</button>
                    </div>
                {/if}
            {/snippet}
            {#snippet chatProvider(provider:string)}
                {#if provider==='codex'}
                    <span class="chat-provider" data-provider="codex" title="Codex" aria-label="Codex" role="img">Cx</span>
                {/if}
            {/snippet}
            {#if current.thread}
                {#if current.title}<div class="chat-title-row">{@render chatProvider('codex')}<div class="related-title">{current.title}</div></div>{/if}
                <button class="chat" onclick={()=>run(()=>todayChat(active))}>Open in Codex ↗</button>
                {@render contextAction(null)}
            {/if}
            {#if checkingChats}
                <p class="related-context" role="status">Finding chats…</p>
            {:else if chatCheckFailed}
                <p class="related-context" role="status">Couldn’t check local chats.</p>
            {:else if hasFileMatch && related.length===1}
                {@const match = related[0]}
                <div class="match">
                    <div class="chat-title-row">{@render chatProvider(match.provider)}<span class="related-title" title={match.title??''}>{match.title || 'Untitled chat'}</span></div>
                    <span class="related-evidence">{evidenceText[match.evidence]}</span>
                    <button class="chat" disabled={busy} onclick={()=>run(()=>todayChat(active,match.id))}>Open in Codex ↗</button>
                    {@render contextAction(match.id)}
                </div>
            {:else if related.length}
                <details class="related-chats" open={hasFileMatch}>
                    <summary>{hasFileMatch?'File matches':'Related chats'}{related.length>1?' · '+related.length:''}</summary>
                    {#if !hasFileMatch}<p class="related-context">These chats share the project folder. None links to this file.</p>{/if}
                    <ul class="related-list" role="list">
                        {#each related as chat (chat.id)}
                            {@const title = chat.title || 'Untitled chat'}
                            <li>
                                <button class="related-link" type="button" title={title} aria-label={title} disabled={busy} onclick={()=>run(()=>todayChat(active,chat.id))}>
                                    <span class="related-copy">
                                        <span class="chat-title-row">{@render chatProvider(chat.provider)}<span class="related-title">{title}</span></span>
                                        {#if evidenceText[chat.evidence]}<span class="related-evidence">{evidenceText[chat.evidence]}</span>{/if}
                                    </span>
                                    <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"><path d="M3 9 9 3M4 3h5v5"/></svg>
                                </button>
                                {#if chat.evidence!=='folder'}{@render contextAction(chat.id)}{/if}
                            </li>
                        {/each}
                    </ul>
                </details>
            {/if}
            <details>
                <summary>File details</summary>
                <div class="file-path-row">
                    <p class="file-path" data-native-text-menu title={current.path}>{current.path}</p>
                    <button type="button" class="icon copy-path" aria-label="Copy file path" title="Copy file path" onclick={()=>void copyPreviewPath(current!.path)}>
                        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1"/><path d="M10.5 3.5v-1h-8v8h1"/></svg>
                    </button>
                </div>
                {#if pathFeedback}<p class="path-feedback" role="status">{pathFeedback}</p>{/if}
                <dl class="file-metadata">
                    {#if current.size_bytes!==undefined}<dt>File size</dt><dd title={current.size_bytes.toLocaleString()+' bytes'}>{fileSize(current.size_bytes)}</dd>{/if}
                    <dt>Format</dt><dd>{current.path.split('.').pop()?.toUpperCase()}</dd>
                    <dt>Modified</dt><dd>{new Date(current.modified).toLocaleString()}</dd>
                    <dt>Availability</dt><dd>{current.cloud?'In iCloud':'On this Mac'}</dd>
                    {#if durations[active]}<dt>Duration</dt><dd>{durations[active]}</dd>{/if}
                    {#if current.thread && current.title}<dt>Codex session</dt><dd>{current.title}</dd>{/if}
                </dl>
            </details>
            {#each notes[active]??[] as note}
                <p><button onclick={()=>{if(player)player.currentTime=note.at}}>{note.at.toFixed(1)} s</button> {note.text}</p>
            {/each}
        </section>
        {:else if picksOpen}
        <section class="inspector picks-panel" class:deletion-review={deletionPanel} aria-label={deletionPanel?'For deletion':'Picks and sharing'}>
            <div class="picks-header">
            {#if deletionPanel}
                <h3 class="marked-heading" tabindex="-1" bind:this={markedHeading}>For deletion <span>{marked.length}</span></h3>
                <button disabled={!marked.length} title="Clear marks only. Undo with ⌘Z." onclick={clearMarkedPanel}>Clear marks</button>
            {:else}
            <select disabled={sharePending} aria-label="Active collection" value={name} onchange={e=>selectSet(e.currentTarget.value)}>
                {#each Object.keys(sets) as set}<option>{set}</option>{/each}
            </select>
            <span class="picks-count">{#if missingPicks}{picks.length-missingPicks} found · {missingPicks} {unavailableConfirmed?'unavailable':scanFailed?'unchecked':'checking'}{:else}{picks.length} {picks.length===1?'file':'files'}{/if}</span>
            {/if}
            </div>
            {@render saveFeedback()}
            <div class="picks-list" bind:this={markedList}>
            {#if deletionPanel}
                {#if marked.length}<p class="marked-hint">Marking and copying leave files in place.</p>
                {:else}<p class="marked-hint" role="status">No files marked. Press X on a file to add it here.</p>{/if}
            {:else}
            {#if cleanupUndoCount}
                <div class="cleanup-feedback" role="status"><span>Removed {cleanupUndoCount} from this collection.</span><button class="undo-unavailable" type="button" disabled={busy||sharePending} onclick={()=>{undoPick();focusDock('.clear-unavailable')}}>Undo</button></div>
            {/if}
            {#if !picks.length}<p>Use Keep on a file to add it here.</p>{/if}
            {/if}
            {#each panelRows as {id,n} (id)}
                {@const item=index.get(id)}
                {@const pickLabel=item?base(item.path):scanning&&!historyLoaded?'Looking for file…':'Unavailable'}
                <div class="pick-row">
                    <button class="pick-open" disabled={!item||busy} aria-label={`${n+1}. ${pickLabel}${item?.cloud?' · In iCloud':''}`}
                        title={item?.cloud?pickLabel+' · In iCloud':pickLabel} onclick={()=>run(()=>inspect(id,false,true))}>
                        {#if item}
                            {#key revisions[id]}<div class="poster pick-poster" class:cloud-only={item.cloud} use:poster={id}>
                                <img alt="" hidden/><span class="pick-preview-message" aria-hidden="true">Preview</span>
                                {#if item.cloud}<svg class="pick-cloud" width="18" height="14" viewBox="0 0 18 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 12a4 4 0 0 1-.7-8A5 5 0 0 1 14 5a3.5 3.5 0 0 1 0 7Z"/></svg>{/if}
                            </div>{/key}
                        {:else}<span class="pick-missing" aria-hidden="true">—</span>{/if}
                        <span class="pick-name">{n+1}. {pickLabel}</span>
                        {#if durations[id]}<span>{durations[id]}</span>{/if}
                    </button>
                    {#if deletionPanel}
                        {#if item}<button class="icon" title="Reveal in Finder" aria-label={'Reveal '+pickLabel+' in Finder'} onclick={()=>run(()=>revealItemInDir(item.path))}>↗</button>{/if}
                        <button class="unmark-file" aria-label={'Unmark '+pickLabel} title="Remove mark only" onclick={()=>void unmarkFromPanel(id)}>×</button>
                    {:else}
                    <button disabled={previousAvailablePick(n)<0||sharePending} aria-label={'Move pick '+(n+1)+' up'} title="Move up" onclick={()=>moveAvailablePick(n)}>↑</button>
                    <button disabled={sharePending} aria-label={'Remove pick '+(n+1)} title="Remove from Picks" onclick={()=>change(picks.filter(i=>i!==id))}>×</button>

                    {/if}
                </div>
            {/each}
            {#if !deletionPanel}
            {#if missingPicks}
                <section class="unavailable-picks" aria-label="Unavailable picks">
                    <div class="unavailable-heading"><h3>{unavailableConfirmed?'Unavailable':scanFailed?'Source check incomplete':'Checking sources'} <span>{missingPicks}</span></h3>
                    {#if unavailableConfirmed}
                        <button class="clear-unavailable" type="button" disabled={busy||sharePending} title="Remove unavailable entries from this collection only. Undo with ⌘Z." onclick={clearUnavailablePicks}>Remove unavailable</button>
                    {/if}</div>
                    <p>{unavailableConfirmed?'These files weren’t found in the scanned sources. Removing a pick does not delete a file.':scanFailed?'Some sources could not be checked. Refresh to try again.':'Checking for saved files. Picks are kept until you remove them.'}</p>
                    {#each unavailablePicks as {id,n} (id)}
                        {@const savedPath=pickPaths[id]}
                        {@const label=savedPath?base(savedPath)||'Filename not recorded':'Filename not recorded'}
                        <div class="unavailable-row">
                            <span class="unavailable-file" title={savedPath||label}><span class="unavailable-position">{n+1}.</span> {label}</span>
                            <button type="button" disabled={sharePending} aria-label={'Remove pick '+(n+1)} title="Remove from Picks" onclick={()=>change(picks.filter(i=>i!==id))}>×</button>
                            {#if unavailableConfirmed && selectedItems.length===1 && !picks.includes(selectedItems[0].id)}
                                {@const replacement=selectedItems[0]}
                                <button class="relink" disabled={busy||sharePending} onclick={()=>change(picks.map(old=>old===id?replacement.id:old))}>Relink pick {n+1} to {base(replacement.path)}</button>
                            {/if}
                        </div>
                    {/each}
                </section>
            {/if}
            {#if pickedVideos.length}<button class="play-picks" type="button" disabled={busy||playlistPending} onclick={()=>void playPickedVideos()}>▶ Play all videos · {pickedVideos.length}</button>{/if}
            <details>
                <summary>New collection</summary>
                <input aria-label="Collection name" placeholder="Collection name" bind:value={newName}/>
                <button disabled={!newName.trim()} onclick={()=>selectSet(newName.trim())}>Create</button>
            </details>
            {#if history.length}
                <details>
                    <summary>Share history</summary>
                    {#each history as h}
                        <p>{h.at} · {h.set} · Picker opened <button onclick={()=>run(()=>revealItemInDir(h.path))}>Show copies</button></p>
                    {/each}
                </details>
            {/if}
            {#if draft}
                <details>
                    <summary>Preview copies</summary>
                    <p>Notes and chat links stay private.</p>
                    {#each draft.paths as path}
                        {#if path.endsWith('.mp4')}<CaptionedVideo src={url(path)} label={base(path) || "Video preview"} />
                        {:else}<img src={url(path)} alt={base(path)}/>{/if}
                    {/each}
                </details>
            {/if}
            {/if}
            </div>
            {#if deletionPanel}
                {#if marked.length}<footer class="share-actions">
                    {#if historyLoaded && marked.some(id=>!index.has(id))}<p>Unmark changed or missing files before copying.</p>{/if}
                    <button disabled={busy||marked.some(id=>!index.has(id))} onclick={()=>run(()=>copyFiles([...marked]))}>Copy marked files for Finder</button>
                    {#if status.startsWith('In Finder,')}<p role="status">{status}</p>{/if}
                </footer>{/if}
            {:else if picks.length && (missingPicks<picks.length || draft || shareIssue || sharePending)}
            <footer class="share-actions">
                {#if shareIssue}<p role="alert">{shareIssue}</p>
                {:else if sharePending}<p role="status">{shareProgress}</p>
                {:else if missingPicks}<p>Restore or remove unavailable picks before preparing a share.</p>
                {:else if draft && localDraft}<p>Only {draft.paths.length} local · Cloud originals skipped</p><button disabled={busy} onclick={()=>{draft=undefined;focusDock('.share-actions .share')}}>Back to all picks</button>{:else if draft}<p>{#if pickedVideos.length}{pickedVideos.length} {pickedVideos.length===1?'video':'videos'} · Audio kept when available{/if}{#if picks.length>pickedVideos.length}{pickedVideos.length?' · ':''}{picks.length-pickedVideos.length} {picks.length-pickedVideos.length===1?'image':'images'}{/if}</p>{/if}
                {#if !draft}
                    {#if cloudPicks.length}<p>{cloudPicks.length} in iCloud · {unknownBytes?"Size unavailable":fileSize(bytesNeeded)+" to download"}</p>{/if}
                    {#if confirmSet===shareSignature && cloudPicks.length}
                    <p role="status">Repeat “Prepare share” to download and prepare.</p>
                    <button onclick={()=>{confirmSet='';status='Cancelled';focusDock(dialog.querySelector('.share-actions .share:not(:disabled)')?'.share-actions .share':'.picks-toggle')}}>Cancel preparation</button>
                    {/if}
                    <button class="share" disabled={busy||!!cloudJob?.polling||!!bulkDownload||missingPicks>0} onclick={()=>run(()=>prepare())}>
                        {sharePending?'Preparing…':cloudPicks.length?'Download and prepare share':'Prepare share'}
                    </button>
                    {#if cloudPicks.length && localPicks.length && !sharePending}
                        <button disabled={busy||!!cloudJob?.polling||!!bulkDownload||missingPicks>0} onclick={()=>run(()=>prepare(true))}>Prepare local copies only ({localPicks.length})</button>
                    {/if}
                {:else}
                <button class="share" disabled={busy} onclick={()=>run(async()=>{
                    const copy=draft!, set=name;
                    await todayShare(copy.key);
                    history=[{set,at:new Date().toLocaleString('en-GB'),path:copy.paths[0]},...history];save();
                })}>Open share sheet · {draft.paths.length}</button>
                {/if}
            </footer>
            {/if}
        </section>
        {/if}
        {/if}
    </div>
    <div class="dock">
        <div class="command-strip">
            <input class="media-search" type="search" aria-label="Search folders or chat titles" title="Search folders or chats (⌘F)" aria-keyshortcuts="Meta+f Control+f" placeholder="Folder or chat  ⌘F" bind:value={search}/>

        </div>

        <form onsubmit={e=>{e.preventDefault();void run(()=>execute(commandIds))}}>
                <div class="command-field">
                    <input class="command" aria-label="Media command" title="Command (/)" aria-keyshortcuts="/" bind:value={input} placeholder={suggested} onbeforeinput={beforeEdit} oninput={e=>bindCommand(e.currentTarget.value)} onkeydown={e=>{if(e.key==='Escape'&&(input||recording||finishing)){e.preventDefault();e.stopPropagation();cancelInput()}}} />
                    <button type="button" class="icon mic" class:live={recording} disabled={finishing||busy}
                        aria-label={recording?'Stop listening':finishing?'Finishing dictation':'Speak'} aria-keyshortcuts="Alt+Space"
                        title={recording?'Stop listening':finishing?'Finishing…':'Speak · Hold ⌥ Space'} onclick={mic}>
                        <svg aria-hidden="true" width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round">
                            {#if recording}
                                <rect x="4" y="4" width="12" height="12" rx="2" fill="currentColor" stroke="none"/>
                            {:else}
                                <rect x="7" y="1.5" width="6" height="11" rx="3"/>
                                <path d="M4 9a6 6 0 0 0 12 0M10 15v3.5M7 18.5h6"/>
                            {/if}
                        </svg>
                    </button>
                </div>
                {#if recording}
                    <button class="language" type="button" disabled={switchingLanguage}
                        aria-label={'Speech language '+(locale==='ru-RU'?'RU':'EN')}
                        title={locale==='ru-RU'?'Switch to English':'Switch to Russian'} onclick={switchLanguage}>
                        {locale==='ru-RU'?'RU':'EN'}
                    </button>
                {/if}
                <button class="icon" type="submit" aria-label="Run command" title="Run command (Enter)" disabled={busy||recording||finishing||stale||dictationChanged||!action||!input.trim()}>
                    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><path d="M5 2.5a.7.7 0 0 0-1 .6v9.8a.7.7 0 0 0 1 .6l7.2-4.9a.7.7 0 0 0 0-1.2L5 2.5Z"/></svg>
                </button>
            </form>
        <span class="dock-result" class:intent={editing} role="status" aria-atomic="true">
            {#if recording}Listening…
            {:else if finishing}Finishing…
            {:else if dictationChanged}View changed. Clear and re-enter.
            {:else if stale}File numbers changed. Clear and re-enter.
            {:else if editing && action}
                {action.kind}{targets.length?' · '+targets.map(id=>'#'+(commandIds.indexOf(id)+1)).join(', '):''}
            {:else if !editing}{feedMessage}{/if}
        </span>
        {#if editing}
            {#if !action && !recording && !finishing && !dictationChanged}<span class="intent">Check the command and visible file numbers.</span>{/if}
            <button onclick={()=>{cancelInput();focusDock('.command')}}>Cancel</button>
        {:else if !feedMessage && !playlist && grid.length > 0}
            <span class="hint">/ Command　 ·　 On a tile　 Space preview　 X mark　 &gt; cycle details</span>
        {/if}
    </div>
    {#if menu}
        {#key menu}
            <ActionMenu x={menu.x} y={menu.y} opener={menu.opener} title={base(menu.item.path)}
                items={mediaActions(menu.item)} onclose={()=>menu=undefined}/>
        {/key}
    {/if}
</dialog>
<dialog class="quit-picks" data-today bind:this={quitDialog} aria-labelledby="quit-title" aria-describedby="quit-description"
    oncancel={e=>{e.preventDefault();void finishQuit(false)}}>
    <h2 id="quit-title">Save changes before quitting Cull?</h2>
    <p id="quit-description">Your changes to {name} haven’t been saved. If you quit without saving, you’ll lose them.</p>
    {#if conflict!==undefined}<p class="quit-error" role="alert">Another window saved changes. {bothName?'':'Replacing will overwrite that version.'}</p>{/if}
    {#if bothName}
        <label class="copy-field">
            New collection name
            <input value={copyValue} disabled={quitting} autocomplete="off" spellcheck="false"
                aria-invalid={!!copyError} aria-describedby="copy-feedback"
                oninput={e=>{editCopyName(e.currentTarget.value)}}
                onkeydown={e=>{
                    if(e.key==='Enter' && !e.isComposing){
                        e.preventDefault();
                        if(!e.repeat && !copyError)void retryAndQuit(true);
                    }
                }}/>
        </label>
        <p id="copy-feedback" role="status" class:quit-error={!!(copyError||quitError)}>
            {copyError||quitError||`Save Both keeps “${name}” and adds your new collection.`}
        </p>
    {:else if quitError}
        <p class="quit-error" role="alert">{quitError}</p>
    {/if}
    <div class="quit-actions">
        {#if bothName}<button disabled={quitting || !!copyError} class="retry-quit both" onclick={()=>retryAndQuit(true)}>Save Both and Quit</button>{/if}
        <button disabled={quitting} class="retry-quit" class:replace={conflict!==undefined} onclick={()=>retryAndQuit()}>{conflict!==undefined?'Replace Saved Version and Quit':'Retry Save and Quit'}</button>
        <button class="cancel-quit" bind:this={cancelQuit} disabled={quitting} onclick={()=>finishQuit(false)}>Cancel</button>
        <button disabled={quitting} class="discard" onclick={()=>finishQuit(true)}>Quit Without Saving</button>
    </div>
</dialog>

<style>
    dialog.quit-picks {margin:auto;width:min(380px,94vw);height:fit-content;padding:22px;border:1px solid var(--border);border-radius:14px;background:var(--surface);box-shadow:0 12px 48px #0006}
    .quit-picks::backdrop {background:#0007}
    .quit-picks h2 {font-size:16px;margin:0}
    .quit-picks p {margin:0;line-height:1.5}
    #copy-feedback {min-height:3em;margin-top:-5px;color:var(--text-secondary)}
    #copy-feedback.quit-error {color:var(--orange)}
    .copy-field {display:grid;gap:6px;min-width:0}
    .copy-field input {box-sizing:border-box;width:100%;min-height:34px;background:var(--bg);border-radius:6px}
    .copy-field input[aria-invalid=true] {border-color:var(--orange)}
    .quit-actions {display:grid;gap:8px;margin-top:4px}
    .quit-actions button {background:var(--bg);border-radius:7px;min-height:34px}
    .quit-actions .retry-quit {background:var(--blue);color:var(--bg);font-weight:600}
    .quit-actions .retry-quit:hover:not(:disabled) {background:var(--blue);filter:brightness(1.1)}
    .quit-actions .replace {background:var(--bg);color:var(--orange)}
    .quit-actions .replace:hover:not(:disabled) {background:var(--bg);color:var(--orange)}
    .quit-actions .discard {color:var(--red)}
    .quit-error {color:var(--orange)}
    dialog {color:var(--text);background:var(--bg);font:inherit}
    dialog {box-sizing:border-box;inset:0;margin:0;width:100%;max-width:none;height:100vh;max-height:none;border:none;border-radius:0;padding:16px}
    dialog[open] {display:flex;flex-direction:column;gap:12px}
    header,form,.row {display:flex;align-items:center;gap:var(--spacing);flex-wrap:wrap}
    h2,h3 {font-weight:600;margin:8px 0}
    h2 {margin-right:4px}
    .today-heading {padding:0;font:inherit;letter-spacing:inherit;text-align:left;border-radius:3px}
    .today-heading:hover:not(:disabled) {background:transparent;color:var(--blue)}
    header {gap:8px 12px}
    .browse-tools,.window-tools {display:flex;align-items:center;gap:4px;flex-shrink:0}
    .window-tools {margin-left:auto}
    .command-strip {display:flex;align-items:center;flex:0 1 232px;min-width:110px}
    .media-search {flex:1 1 0;min-width:0}

    .dock .icon,.dock .language {flex:none}
    .command-field {position:relative;flex:1;min-width:0}
    .command-field .command {box-sizing:border-box;width:100%;padding-right:36px}
    .command-field .mic {position:absolute;right:2px;top:50%;transform:translateY(-50%);width:30px;height:28px}
    .language {color:var(--blue)}
    .sources {position:relative;overflow:visible}
    .sources summary {padding:5px 2px}
    .source-panel {position:absolute;right:0;top:calc(100% + 6px);width:min(360px,calc(100vw - 32px));max-height:42vh;overflow:auto;z-index:5;background:var(--surface);padding:10px 12px;border-radius:6px;box-shadow:0 9px 24px #0007}
    .activity-strip,.selection-actions {display:flex;align-items:center;gap:6px 12px;flex-wrap:wrap}
    .activity-strip {justify-content:space-between;min-height:28px}
    .activity-strip .feed-status {margin-right:auto;min-width:0}
    .selection-actions button {color:var(--blue)}
    .activity-strip .quiet-action {color:var(--text-secondary)}
    .card:focus-visible {outline-offset:-1px}
    .media-filters {display:flex;align-items:center;gap:2px;flex-shrink:0}
    .filter-icon {color:var(--text-secondary)}
    .filter-icon[aria-pressed=true],.download-button {color:var(--blue);background:color-mix(in srgb,var(--blue) 15%,var(--surface));border-radius:3px}
    .cloud-download-actions {display:flex;align-items:center;gap:8px;flex-wrap:wrap}
    .empty-download {visibility:hidden}
    .stage-download {position:absolute;bottom:24px;left:50%;transform:translateX(-50%);z-index:2;display:grid;justify-items:center;gap:6px;max-width:90%;text-align:center}
    .stage-download button {background:var(--surface);padding:10px 14px;border:1px solid var(--border)}
    .stage-download span {background:var(--bg);padding:4px 8px}
    .stage-download kbd {font:inherit;margin-left:6px}
    .cloud-note {display:grid;gap:3px;margin:12px 0 6px}
    .cloud-note strong {color:var(--text);font-weight:600}
    .play-picks,.playlist-back {color:var(--blue)}
    .play-picks {margin-top:12px}
    .playlist {display:flex;flex-direction:column;gap:12px;min-height:0}
    .playlist-head,.playlist-controls {display:flex;align-items:center;gap:12px;flex-wrap:wrap}
    .playlist-head span {color:var(--text-secondary)}
    .playlist-stage {display:grid;grid-template-rows:minmax(0,1fr) auto;grid-template-columns:minmax(0,1fr);place-items:center;min-height:0;flex:1;background:var(--surface);border-radius:3px}
    .relink {grid-column:1/-1;color:var(--blue);overflow-wrap:anywhere;text-align:left}
    .pick-row {display:grid;grid-template-columns:minmax(0,1fr) auto auto;align-items:center;gap:2px;margin:4px 0}
    .pick-open {display:grid;grid-template-columns:52px minmax(0,1fr) auto;align-items:center;gap:7px;min-width:0;text-align:left;padding:4px 2px}
    .pick-name {min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
    .pick-poster span,.pick-missing {font-size:9px;text-align:center;line-height:1.15}
    .pick-missing {display:grid;place-items:center;height:40px}
    .end {margin-left:auto}
    .icon {display:grid;place-items:center;width:34px;height:34px;padding:0}
    .icon:where([type=submit]) {background:var(--surface);color:var(--blue)}
    button,input,select {background:transparent;color:var(--text);border:0;border-radius:var(--radius);font:inherit;padding:6px 8px;max-width:100%}
    button,select,summary {cursor:pointer}
    button:hover:not(:disabled),select:hover:not(:disabled) {background:color-mix(in srgb,var(--text) 10%,var(--surface))}
    input:not([type=checkbox]) {background:var(--surface);border:1px solid var(--text-secondary);border-radius:3px}
    input::placeholder {color:var(--text-secondary);opacity:1}
    :focus-visible {outline:2px solid var(--blue);outline-offset:1px}
    button:disabled {opacity:.55;cursor:default}
    .live {color:var(--red)}
    .command {flex:1;min-width:0}
    .columns {display:grid;grid-template-columns:minmax(0,1fr);gap:20px;min-height:0;flex:1}
    .columns.with-inspector {grid-template-columns:minmax(0,1fr) minmax(250px,32%)}
    section,details {overflow:auto}
    .inspector {background:var(--surface);border-radius:8px;padding:16px;line-height:1.45}
    .inspector .preview-title {margin:0 0 12px;font-size:14px}
    .inspector .file-actions {margin:10px 0 14px;padding-bottom:12px;border-bottom:1px solid var(--border);gap:8px}
    .file-actions button:not(.download-button),.inspector .chat {padding-inline:0}
    .inspector .chat {max-width:100%;margin-top:4px;text-align:left}
    .session-context {margin:8px 0;padding:12px;background:var(--bg);border-radius:var(--radius)}
    .session-context p {white-space:pre-wrap;overflow-wrap:anywhere;max-height:10rem;overflow:auto;user-select:text}
    .session-context textarea {display:block;box-sizing:border-box;width:100%;margin-top:6px;padding:8px;resize:vertical;font:inherit;color:var(--text);background:var(--surface);border:1px solid var(--border);border-radius:var(--radius)}
    .inspector .chat+.chat {margin-left:10px}
    .match {font-size:13px}
    .inspector details:last-of-type {border-top:1px solid var(--border);padding-top:12px;font-size:12px}
    .file-path-row {display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:start;gap:8px;margin-top:8px}
    .file-path {margin:3px 0;font-size:11px;user-select:text;line-height:1.6;overflow-wrap:anywhere}
    .copy-path {width:28px;height:28px;color:var(--text-caption)}
    .path-feedback {margin:4px 0}
    .file-metadata {display:grid;grid-template-columns:max-content minmax(0,1fr);gap:4px 12px;margin:10px 0 0}
    .file-metadata dt {color:var(--text-caption)}
    .file-metadata dd {margin:0;overflow-wrap:anywhere}
    .image-preview {display:block;position:relative;width:100%;padding:0;cursor:zoom-in}
    .image-preview span {position:absolute;top:6px;right:6px;background:var(--bg);color:var(--text);border-radius:var(--radius);padding:4px 6px;display:grid;place-items:center}
    /* A transformed or scrolling inspector can trap the fixed preview in WebKit. */
    .inspector.reviewing {overflow:visible}
    .media-stage {position:relative;outline:none}
    .media-stage.expanded {--stage-bar:48px;position:fixed;inset:0;z-index:10;height:100%;width:100%;box-sizing:border-box;padding-top:var(--stage-bar);background:var(--bg);display:flex;flex-direction:column;align-items:center;justify-content:center}
    .expanded img,.expanded video {height:100%;max-height:100%;object-fit:contain;min-height:0}
    .media-stage video::-webkit-media-controls-fullscreen-button {display:none}
    .stage-toggle {position:absolute;top:6px;right:6px;background:var(--bg);color:var(--text);padding:4px 6px}
    .stage-caption {position:absolute;inset:0 0 auto;min-height:var(--stage-bar);box-sizing:border-box;display:grid;grid-template-columns:minmax(0,1fr) auto 34px;align-items:center;gap:8px 14px;padding:4px 16px 4px 76px;background:var(--bg);color:var(--text-caption);font-size:12px}
    .stage-identity,.stage-actions {display:flex;align-items:center;gap:8px;min-width:0}
    .stage-position {font-variant-numeric:tabular-nums;white-space:nowrap;flex:none}
    .stage-name {white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0;color:var(--text)}
    .stage-actions button,.stage-actions select {height:30px;box-sizing:border-box;line-height:18px;margin:0;padding:5px 7px;white-space:nowrap}
    .stage-actions select {max-width:22vw;min-width:0}
    .stage-caption .stage-close {display:grid;place-items:center;justify-self:end;width:34px;height:34px;padding:0;background:transparent;color:var(--text-caption)}
    .stage-caption .stage-close:hover {background:transparent;color:var(--text);transform:scale(1.12)}
    .stage-caption .stage-close:focus-visible {outline:2px solid var(--blue);outline-offset:1px}
    .stage-message {position:absolute;top:100%;right:16px;background:var(--bg);color:var(--text);padding:5px 8px;max-width:75vw;overflow-wrap:anywhere}
    .stage-caption kbd {font:inherit;font-size:11px;color:var(--text-caption);margin-left:4px}
    @media (max-width:800px) {
        .media-stage.expanded {--stage-bar:80px}
        .stage-caption {grid-template-columns:minmax(0,1fr) 34px;gap:0 6px;padding-left:16px}
        .stage-identity {grid-column:1;grid-row:1;padding-left:60px}
        .stage-caption .stage-close {grid-column:2;grid-row:1}
        .stage-actions {grid-column:1/-1;grid-row:2;gap:2px;overflow-x:auto}
        .stage-actions kbd {display:none}
    }
    @media (prefers-reduced-motion:reduce) {.stage-caption .stage-close:hover {transform:none}}
    .inspector input {background:var(--bg)}
    .grid {display:grid;padding:5px;-webkit-user-select:none;user-select:none}
    .stage-caption.quiet:not(:focus-within):not(:hover) {opacity:0}
    article {min-width:0;position:relative}
    .card {display:block;width:100%;text-align:left;padding:0}
    .grid .card:hover {background:transparent}
    .card .poster {height:var(--poster-height);margin:0;padding:0;overflow:hidden;border-radius:var(--radius)}
    .card .poster img:global([data-tall]) {object-fit:cover;object-position:center top;mask-image:linear-gradient(to bottom,var(--bg) 83%,transparent)}
    .card .poster img {width:100%;max-height:var(--poster-height);min-width:0}
    .card .poster {isolation:isolate}
    /* A fixed backing keeps the digit edges independent of the image below. */
    .card .poster .number,.card .poster .cloud-mark {position:absolute;top:7px;color:white;pointer-events:none}
    .card .poster .number {left:7px;min-width:20px;padding:2px 5px;text-align:center;border-radius:4px;background:var(--bg);color:var(--text);font:500 12px/16px 'JetBrains Mono',monospace;font-variant-numeric:tabular-nums}
    .card .poster .cloud-mark {right:8px;display:grid;place-items:center;pointer-events:auto;mix-blend-mode:difference}
    @media(forced-colors:active){
        .card .poster .number,.card .poster .cloud-mark {color:CanvasText;mix-blend-mode:normal}
    }
    .card[aria-current=true] .poster,article.selected .poster {outline:2px solid var(--blue);outline-offset:2px}
    .minimal .preview-message,.card img:not([hidden]) ~ .missing-preview,.card .preview-message:has(~ .cloud-mark) {display:none}
    .card img[hidden] ~ .cloud-mark {inset:0;margin:auto;width:24px;height:20px;background:none;color:var(--text-caption)}
    .card img[hidden] ~ .cloud-mark svg {width:100%;height:100%}
    .missing-preview {position:absolute;color:var(--text-caption)}
    .detailed .file-line {flex-direction:column;align-items:stretch;gap:4px}
    .detailed .filename {flex:none;white-space:normal;overflow-wrap:anywhere}
    .file-info {display:flex;justify-content:space-between;flex-wrap:wrap;gap:4px;color:var(--text-caption)}
    .card-tools {position:absolute;left:6px;top:calc(var(--poster-height) - 36px);display:flex;gap:2px;pointer-events:none}
    .card-tools button {display:grid;place-items:center;opacity:0;background:var(--bg);width:30px;height:30px;padding:0;margin:0;color:var(--text-caption)}
    .card-tools button[aria-pressed=true] {opacity:1;background:var(--bg)}
    .card-tools .keep[aria-pressed=true] {color:var(--purple)}
    .card-tools .mark[aria-pressed=true] {color:var(--red)}
    article:hover .card-tools button,.card-tools:focus-within button {opacity:1;pointer-events:auto}
    .card-tools button:hover:not(:disabled) {background:var(--border);color:var(--text)}
    @media (hover:none){.card-tools button {opacity:1;pointer-events:auto}}
    img,video {display:block;width:100%;object-fit:contain;max-height:36vh}
    .poster {position:relative;height:140px;margin-bottom:8px;background:var(--surface);border-radius:3px;display:grid;place-items:center;padding:0 6px}
    .poster img {height:100%;max-height:140px}
    .poster [hidden] {display:none}
    .poster span {color:var(--text-caption);font-size:12px}
    .preview-title {overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
    .poster .duration {position:absolute;bottom:6px;right:6px;padding:2px 5px;border-radius:var(--radius);background:color-mix(in srgb,var(--bg) 88%,transparent);color:var(--text);font-variant-numeric:tabular-nums;font-weight:600}
    .sources p {display:flex;gap:12px;flex-wrap:wrap;align-items:center}
    .sources strong {color:var(--text);font-weight:500}
    .sources p,.inspector details {margin:8px 0}
    .related-chats {overflow:visible}
    .related-context {font-size:12px;margin:4px 0 6px}
    .related-list {list-style:none;padding:0;margin:0;display:grid;gap:2px}
    .related-link {display:grid;grid-template-columns:minmax(0,1fr) 12px;align-items:start;gap:8px;min-height:32px;text-align:left;padding:6px 4px;margin-inline:-4px;max-width:none;width:calc(100% + 8px);border-radius:3px;line-height:1.4}
    .related-evidence {display:block;color:var(--text-secondary);font-size:11px;margin-top:3px}
    .chat-title-row {display:flex;align-items:flex-start;gap:6px;min-width:0}
    .chat-provider {flex:0 0 18px;font-size:10px;font-weight:600;line-height:16px;text-align:center;border:1px solid var(--border);border-radius:3px;color:var(--text-secondary);box-sizing:border-box}
    .related-title {line-clamp:2;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden;overflow-wrap:anywhere;min-width:0}
    .related-link svg {margin-top:3px;color:var(--text-secondary)}
    .related-link:hover:not(:disabled),.related-link:focus-visible {background:color-mix(in srgb,var(--text) 7%,var(--surface))}
    .related-link:focus-visible {outline-offset:-2px}
    .save-success {flex:none;padding:8px;color:var(--text)}
    .save-warning {display:flex;flex:none;align-items:center;gap:8px;padding:8px;color:var(--orange);border:1px solid currentColor;border-radius:4px}
    .save-warning.conflicted {flex-wrap:wrap;overflow-wrap:anywhere}
    .save-warning .copy-field {flex:1 1 206px;color:var(--text)}
    .save-warning .copy-field input {color:var(--text)}
    .picks-panel #inline-copy-feedback {flex-basis:100%;min-height:2lh}
    .save-actions {display:flex;gap:6px;flex-wrap:wrap}
    .save-actions button:not(.both) {background:transparent;color:var(--text);border:1px solid var(--border)}
    .save-actions button:not(.both):hover:not(:disabled) {background:var(--surface)}
    .save-actions .both,.save-actions .both:hover:not(:disabled) {background:var(--blue)}
    .save-success,.quit-picks p {overflow-wrap:anywhere}
    .save-warning button:hover:not(:disabled) {background:var(--orange);filter:brightness(1.12)}
    .save-warning button {flex:none;background:var(--orange);color:var(--bg)}
    .picks-panel {display:flex;flex-direction:column;min-height:0;gap:12px}
    .picks-header {display:flex;align-items:center;justify-content:space-between;gap:8px}
    .picks-header select {min-width:0;font-weight:600;padding-inline:0}
    .picks-header span {white-space:nowrap;color:var(--text-caption)}
    .picks-header .picks-count {white-space:normal;text-align:right;font-size:12px}
    .unavailable-picks {margin:10px 0;padding:8px 0;border-top:1px solid var(--border)}
    .unavailable-heading {display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:4px}
    .unavailable-heading h3 {margin:0;font:inherit;font-weight:600;color:var(--text-secondary)}
    .unavailable-heading h3 span {font-weight:400;margin-inline-start:3px}
    .unavailable-heading button,.cleanup-feedback button {padding:4px 6px;color:var(--blue);font-size:12px;min-height:28px}
    .unavailable-picks p {margin:4px 0 6px;font-size:12px}
    .unavailable-row {display:grid;grid-template-columns:minmax(0,1fr) auto;align-items:center;gap:2px 6px;min-height:30px}
    .unavailable-file {white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:var(--text-secondary);font-size:13px}
    .unavailable-position {color:var(--text-caption)}
    .unavailable-row button:not(.relink) {min-height:28px}
    .cleanup-feedback {display:flex;justify-content:space-between;align-items:center;gap:4px;flex-wrap:wrap;font-size:12px;color:var(--text-secondary)}
    .picks-list {overflow:auto;min-height:0;flex:1}
    .deletion-review .picks-list {flex:0 1 auto}
    .marked-heading {margin:0;font:inherit;font-weight:600}
    .marked-heading span {margin-inline-start:4px;font-weight:400}
    .marked-hint {margin:0 0 12px}
    .picks-list details {padding:8px 0}
    .picks-list details img {margin-top:8px}
    .poster.pick-poster {height:40px;padding:0;margin:0;background:var(--bg)}
    .poster.pick-poster img {height:40px;object-fit:contain}
    .pick-poster.cloud-only .pick-preview-message {display:none}
    .pick-cloud {position:absolute;inset:0;margin:auto;color:var(--text-caption)}
    .pick-poster:has(img:not([hidden])) .pick-cloud {inset:auto 2px 2px auto;margin:0;width:17px;height:13px;padding:2px;background:var(--bg);color:var(--text);border-radius:var(--radius)}
    .share-actions {border-top:1px solid var(--border);padding-top:12px}
    .share-actions p {margin:0 0 8px;overflow-wrap:anywhere}
    .share-actions .share {width:100%;padding:9px;background:var(--blue);color:var(--bg);font-weight:600}
    .share-actions .share:hover:not(:disabled) {background:color-mix(in srgb,var(--blue) 85%,var(--text))}
    .file-line {display:flex;align-items:baseline;gap:8px;margin-top:8px;font-size:12px}
    .filename {flex:1;color:var(--text);font-weight:600}
    .file-line time {color:var(--text-caption);font-variant-numeric:tabular-nums;flex:none}
    .feed-status span {font-size:12px}
    .mark {font-size:12px;color:var(--text-secondary)}
    .mark[aria-pressed=true],.mark[aria-expanded=true] {color:var(--red);background:color-mix(in srgb,var(--red) 12%,var(--surface))}
    .keep {font-size:12px;margin:2px 0}
    .keep[aria-pressed=true] {color:var(--purple);background:color-mix(in srgb,var(--purple) 12%,var(--surface))}
    .picks-toggle[aria-expanded=true] {color:var(--purple);background:color-mix(in srgb,var(--purple) 12%,var(--surface))}
    .stage-caption .keep[aria-pressed=true]::before {content:'✓';margin-right:5px}
    .chat,.filename {overflow:hidden;white-space:nowrap;text-overflow:ellipsis;vertical-align:middle}
    .filename {display:block}
    .chat {max-width:64%;color:var(--blue)}
    .row {margin-top:6px}
    p,summary,details,.feed-status span {color:var(--text-secondary);overflow-wrap:anywhere;line-height:1.55}
    .feed-status {display:flex;gap:12px;align-items:baseline}
    @media(max-width:680px){
        .columns {gap:12px}
        .columns.with-inspector {grid-template-columns:minmax(0,1fr) minmax(0,40%)}
        .inspector {padding-inline:8px}
    }
    dialog[data-today]:not(.quit-picks){--text-secondary:var(--text-caption);--radius:6px;gap:7px;padding:0 16px;font:14px -apple-system,BlinkMacSystemFont,Arial,sans-serif}
    header{min-height:56px;border-bottom:1px solid var(--border)}
    header h2{margin-inline-start:calc(var(--macos-window-controls-width, 78px) - 16px);font-size:21px;letter-spacing:-.6px}
    .media-search,.dock .command {background:var(--surface);border:1px solid var(--text-secondary);border-radius:3px}
    .dock{display:flex;align-items:center;gap:14px;border-top:1px solid var(--border);min-height:55px;font-size:13px;color:var(--text-secondary)}
    .dock form{display:flex;flex:0 1 354px;flex-wrap:nowrap;min-width:210px}
    .intent{color:var(--blue);overflow:auto;max-height:46px}
    .activity-strip{font-size:13px;gap:6px 10px}
    .picks-toggle{background:color-mix(in srgb,var(--purple) 15%,var(--surface));color:var(--purple)}
    .grid{grid-template-columns:repeat(auto-fill,minmax(min(272px,100%),1fr));gap:16px 12px;--poster-height:clamp(146px,12vw,190px)}
    .with-inspector .grid{grid-template-columns:repeat(auto-fill,minmax(min(202px,100%),1fr))}
    .grid .file-line,.dock .command{font:12px 'JetBrains Mono',monospace}
    .grid article.target .poster{outline:2px dashed var(--purple);outline-offset:2px}
    .grid article.target.danger .poster{outline-color:var(--red)}
    .dock .hint{white-space:nowrap;margin-left:auto}
    @media(max-width:1050px){.dock .hint{font-size:12px}.selection-actions{gap:4px}.activity-strip{gap:4px}.selection-actions button{padding-inline:4px}}

    .grid.dense, .with-inspector .grid.dense {grid-template-columns:repeat(auto-fill,minmax(min(172px,100%),1fr));--poster-height:126px}
    .window-tools button[aria-pressed=true]{color:var(--blue);background:var(--surface)}
    .dock .intent{font-weight:500}

    .dock .media-search{width:100%;height:31px;font-size:13px}
    .dock .hint{font:12px -apple-system,BlinkMacSystemFont,Arial,sans-serif}
    .media-filters .filter-icon{width:auto;display:flex;gap:6px;align-items:center;padding:0 10px;font:13px -apple-system,BlinkMacSystemFont,Arial,sans-serif}
    .grid.minimal{--poster-height:clamp(162px,13.4vw,210px)}
    .grid.dense.minimal,.with-inspector .grid.dense.minimal{--poster-height:142px}
    .window-tools .picks-toggle{font-weight:600}
    .dock .intent{min-width:0;overflow-wrap:anywhere}
    @media(max-width:1150px){.dock .hint{display:none}.media-filters .filter-icon{padding:0 6px}}
    @media(max-width:890px){.media-filters .filter-icon span{display:none}.dock{gap:6px}.dock .command-strip{flex-basis:152px}.dock form{flex-basis:240px}.dock .intent{font-size:11px}.media-filters .filter-icon{width:28px}}

    .dock-result:empty{position:absolute;width:1px;height:1px;overflow:hidden}
    .dock-result{min-width:0;max-height:46px;line-height:1.35;overflow:auto;overflow-wrap:anywhere;color:var(--text)}
    .grid article.selected.target .poster::after{
        content:'';position:absolute;inset:0;border:2px solid var(--blue);
        border-radius:inherit;pointer-events:none
    }
    .grid article.selected.target .filename{color:var(--blue)}
    @media(max-width:1150px){.dock .dock-result{font-size:12px}}
</style>
