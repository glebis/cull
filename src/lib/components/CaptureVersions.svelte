<script lang="ts">
    import { onDestroy, tick } from 'svelte';
    import { CaptureHistory } from '$lib/capture-history';
    import { paintAtFit } from '$lib/capture-fit';
    import {
        captureReference, captureSensor, captureVersions, exportCaptureDraft, saveCaptureDraft,
        type CaptureOutput, type CaptureReceipt as Receipt, type CaptureVersionInfo as Info,
    } from '$lib/api';
    import RetouchEditor from './RetouchEditor.svelte';
    import { emptyWork, hasWork, paintedSource, projection, unit, type LocalEdits } from '$lib/retouch';
    import { afterExposure, decodePreview, exposedCanvas, paintedHighlights, type PreviewSource } from '$lib/capture-highlights';
    import { checkedMasks, inspectionWindow, paintRetouch, type LocalMasks } from '$lib/capture-retouch';
    import { activeCrop, detailArea, detailPair, type Area } from '$lib/capture-detail';
    import { paintColor } from '$lib/capture-color';
    import { fromCos } from '$lib/capture-draft';
    import {
        checkFraming, guardLight, matchCaptureExposure, MATCH_SIZE, preferredReference, restoreCapture, setCaptureWork,
        type CaptureDraft, type Reference
    } from '$lib/capture-match';
    import { fresh, grade } from '$lib/develop';
    import { vignette, type Point } from '$lib/adjustments';

    let { collection, imageId, name }: { collection: string; imageId: string; name: string } = $props();
    let modal: HTMLDialogElement, original: HTMLCanvasElement, result: HTMLCanvasElement;
    let closeup:HTMLCanvasElement, start:HTMLCanvasElement, proof:HTMLCanvasElement;
    let matchButton = $state<HTMLButtonElement>(), beforeButton = $state<HTMLButtonElement>();
    let session = 0, request = 0, raf = 0, args = {collection: '', imageId: ''};
    let title = $state(''), info = $state<Info>(), problem = $state('');
    let index = $state(-1), ref = $state(''), refError = $state('');
    let jpeg = $state.raw<HTMLImageElement>();
    let ready = $state(false), saving = $state(false), discard = $state(false);
    let masks = $state.raw<LocalMasks>(), maskError = $state('');
    let width = $state(0), height = $state(0);
    let publishing = $state(false), exporting = $state(false), filenameStem=$state('');
    let format=$state<CaptureOutput['format']>('tif'), quality=$state(95);
    let destination=$state<CaptureOutput['destination']>('choose');
    let receipt=$state<Receipt>(), exportError=$state(''), overlay=$state(false);
    let switching = $state(false);
    let busy=$derived(saving||exporting||switching);
    let source: PreviewSource | undefined;
    const sources = new Map<boolean, PreviewSource>();
    let editingLocal=$state(false), renderError=$state('');
    let exposed: { ev:number; image:HTMLCanvasElement; work?:string } | undefined;
    let baseSkin: { key:string; data:Uint8ClampedArray } | undefined;
    let baseLight: typeof baseSkin;
    let legacy=$state(false);
    let initial = $state<CaptureDraft>(fresh()), recipe = $state<CaptureDraft>(fresh()), baseline = $state('');
    let proposal = $state.raw<CaptureDraft>(), showBefore = $state(false), matchError = $state('');
    let outputWidth = $derived(Math.round(width * (1-(recipe.crop[0]+recipe.crop[2])/100)));
    let outputHeight = $derived(Math.round(height * (1-(recipe.crop[1]+recipe.crop[3])/100)));
    let history: CaptureHistory | undefined;
    let canUndo=$state(false), canRedo=$state(false);
    let dirty = $derived(JSON.stringify(recipe) !== baseline);
    let selected = $derived(info?.exports[index]);
    let matched = $derived(info?.exports.find(x => x.id === recipe.captureReferenceId));
    let detail=$state(false);
    let focus=$derived.by(()=>{
        const box=masks?.teeth??masks?.skin;
        return box ? inspectionWindow(box.rect,recipe.crop,initial.crop) : null;
    });
    let fittedCurve=$state.raw<Point[]|null>(null);
    const isFitted=(r:CaptureDraft) => !!r.captureReferenceId && !!r.adjust.points[0] &&
        JSON.stringify(r.adjust.points[0])!==JSON.stringify(initial.adjust.points[0]);
    function rememberCurve(r:CaptureDraft) {
        fittedCurve=isFitted(r) ? r.adjust.points[0] : null;
    }
    function chooseCurve(mode:string) {
        recipe.adjust.points[0]=mode==='matched' ? fittedCurve : mode==='import' ? initial.adjust.points[0] : null;
        edited();
    }
    let visible = $derived(proposal && !showBefore ? proposal : recipe);
    const filename = (item: Reference) => item.label.split('/').pop() || item.label;

    function frame(draft:CaptureDraft=recipe) {
        const [l, t, r, b] = draft.crop.map(n => n / 100);
        return {
            x: l * original.width, y: t * original.height,
            w: Math.round(original.width * (1-l-r)), h: Math.round(original.height * (1-t-b))
        };
    }

    let actual=$state.raw<{area:Area;ratio:number;pixels:ReturnType<typeof detailPair>}>();
    let pendingDetail=$state(false), stopped=$state(false), detailError=$state('');
    let detailRequest=0;
    let staticFit='', layoutFrame=0;

    function clearActual(){
        detailRequest++;
        if(pendingDetail) stopped=true;
        if(actual) staticFit='';
        actual=undefined;
        detailError='';
        for(const c of [start,proof,closeup]) if(c) {
            c.style.removeProperty('width');
            c.style.removeProperty('height');
        }
    }

    async function readActual() {
        if (actual || (pendingDetail && !stopped)) { clearActual();magnify();return; }
        if (!detail || !focus || !ready || !start.parentElement || pendingDetail ||
            busy || discard || overlay || renderingBlocked()) return;
        const id=++detailRequest, generation=session;
        const ratio=window.devicePixelRatio || 1;
        const parent=start.parentElement;
        detailError='';
        pendingDetail=true;
        stopped=false;
        try {
            const area=detailArea(width,height,recipe.crop,initial.crop,focus,
                [parent.clientWidth*ratio,parent.clientHeight*ratio]);
            const data=await captureSensor(args,recipe.captureBase==='srgb16-highlight-v2',
                {recipe:JSON.stringify(recipe),area});
            if(id!==detailRequest || session!==generation) return;
            actual={area,ratio,pixels:detailPair(data,area)};
            magnify();
        } catch(e) {
            if(id===detailRequest && session===generation){
                clearActual();detailError=String(e);magnify();
            }
        } finally {
            if(session===generation)pendingDetail=false;
        }
    }
    function renderingBlocked(){return !!(maskError||renderError||proposal||publishing||editingLocal);}
    function drawActual(view:NonNullable<typeof actual>) {
        const {area:[x,y,w,h],ratio,pixels}=view;
        function canvas(c:HTMLCanvasElement) {
            c.width=w;c.height=h;
            c.style.width=(w/ratio)+'px';c.style.height=(h/ratio)+'px';
            return c.getContext('2d',{colorSpace:'srgb'})!;
        }
        canvas(start).putImageData(new ImageData(pixels.original,w,h),0,0);
        canvas(closeup).putImageData(new ImageData(pixels.edited,w,h),0,0);
        if(jpeg){
            const [l,t,cw,ch]=activeCrop(width,height,initial.crop);
            const sx=jpeg.naturalWidth/cw,sy=jpeg.naturalHeight/ch;
            const ctx=canvas(proof);
            ctx.imageSmoothingQuality='high';
            ctx.drawImage(jpeg,(x-l)*sx,(y-t)*sy,w*sx,h*sy,0,0,w,h);
        }
    }
    function resizeDetail(){
        if(actual || (pendingDetail&&!stopped)) clearActual();
        cancelAnimationFrame(layoutFrame);
        layoutFrame=requestAnimationFrame(magnify);
    }

    // WebKit may decode a different JPEG mip after 1:1 inspection. Keep
    // previously compared display samples stable until the reference changes.
    const samples=new Map<string, ImageData>();
    function drawReference(image:HTMLImageElement,area:Area,slot:[number,number],ratio:number) {
        const key=JSON.stringify([area,slot,ratio]);
        const cached=samples.get(key);
        if(cached) {
            proof.width=cached.width;
            proof.height=cached.height;
            proof.getContext('2d',{colorSpace:'srgb'})!.putImageData(cached,0,0);
            return;
        }
        paintAtFit(proof,image,area,slot,ratio);
        const frame=proof.getContext('2d')!.getImageData(0,0,proof.width,proof.height);
        let bytes=frame.data.byteLength;
        for (const value of samples.values()) bytes+=value.data.byteLength;
        for (const [key,value] of samples) {
            if (bytes<=16*1024*1024 && samples.size<4) break;
            bytes-=value.data.byteLength;
            samples.delete(key);
        }
        if (bytes<=16*1024*1024) samples.set(key,frame);
    }

    function magnify(){
        if(!closeup || !start.parentElement || !modal.open)return;
        if(actual) {drawActual(actual);return;}
        const holder=start.parentElement, ratio=window.devicePixelRatio||1;
        const slot:[number,number]=[holder.clientWidth,holder.clientHeight];
        if (!ready) {
            if (jpeg) drawReference(jpeg,[0,0,jpeg.naturalWidth,jpeg.naturalHeight],slot,ratio);
            return;
        }
        const area=detail && focus ? focus : null;
        const key=JSON.stringify([slot,ratio,area,!!jpeg]);
        const x=(area?.x??0)*original.width,y=(area?.y??0)*original.height;
        const k=(area?.scale??1)*original.width;
        if (staticFit!==key) {
            paintAtFit(start,original,area?[x,y,k,k*.75]:[0,0,original.width,original.height],slot,ratio);
            if (jpeg) {
                const base=frame(initial);
                const {naturalWidth:w,naturalHeight:h}=jpeg;
                const sx=w/base.w,sy=h/base.h;
                drawReference(jpeg,area?[(x-base.x)*sx,(y-base.y)*sy,k*sx,k*.75*sy]:[0,0,w,h],slot,ratio);
            }
            staticFit=key;
        }
        const f=frame();
        paintAtFit(closeup,result,area?[x-f.x,y-f.y,k,k*.75]:[0,0,result.width,result.height],slot,ratio);
    }

    function gradedCrop(canvas:HTMLCanvasElement,draft:CaptureDraft,pass:'all'|'plain'|'heals'='all') {
        const {x,y,w,h}=frame(draft);
        const ev=draft.adjust.basic[2];
        const work=pass==='plain'?undefined:pass==='heals' && draft.retouch?{...draft.retouch,strokes:[]}:draft.retouch;
        let input=original;
        if(source?.pixels) {
            if(pass!=='all') input=paintedHighlights(source,ev,work);
            else {
                const key=JSON.stringify(work);
                if(exposed?.ev!==ev || exposed.work!==key)
                    exposed={ev,work:key,image:paintedHighlights(source,ev,work)};
                input=exposed.image;
            }
        } else input=paintedSource(original,work);
        canvas.width=w;canvas.height=h;
        const ctx=canvas.getContext('2d',{willReadFrequently:true})!;
        ctx.drawImage(input,x,y,w,h,0,0,w,h);
        const pixels=ctx.getImageData(0,0,w,h);
        grade(pixels.data,source?.pixels?afterExposure(draft):draft,null);
        vignette(pixels.data,w,h,draft.adjust);
        paintColor(pixels.data,draft.captureColor);
        return pixels;
    }

    function paintPreview(canvas:HTMLCanvasElement,draft:CaptureDraft,showMask:boolean) {
        const {x,y,w,h}=frame(draft);
        const pixels=gradedCrop(canvas,draft);
        const work=draft.retouch;
        if (draft.captureBrushGuard && work?.ev && work.strokes.length && draft.captureColor?.mix) {
            const key=JSON.stringify([draft.crop,draft.adjust,draft.captureColor,work.heals]);
            if (baseLight?.key!==key) {
                const data=gradedCrop(document.createElement('canvas'),draft,'heals').data;
                baseLight={key,data};
            }
            guardLight(pixels.data,baseLight.data,work.ev);
        }
        let lighting:Uint8ClampedArray|undefined;
        // Freeze skin lighting at the global grade. A spot must never change
        // its sample, or any of the unpainted skin around it.
        if(!showMask && masks?.skin && draft.captureRetouch?.amounts[2] &&
            !draft.captureRetouch.disabled && hasWork(draft.retouch)) {
            const key=JSON.stringify([draft.crop,draft.adjust,draft.captureColor]);
            if (baseSkin?.key!==key) {
                const data=gradedCrop(document.createElement('canvas'),draft,'plain').data;
                baseSkin={key,data};
            }
            lighting=baseSkin.data;
        }
        if(!maskError) paintRetouch(pixels.data,w,h,draft,masks,showMask,lighting);
        canvas.getContext('2d')!.putImageData(pixels,0,0);
        return projection(original.width,original.height,original.width/2-x,original.height/2-y);
    }

    function render() {
        if (!ready) return;
        clearActual();
        cancelAnimationFrame(raf);
        raf = requestAnimationFrame(() => {
            try {
                paintPreview(result,visible,overlay&&!proposal&&!publishing);
                renderError='';
                magnify();
            } catch(e) { renderError=String(e); }
        });
    }

    function withLocal(edits: LocalEdits) {
        const draft:CaptureDraft=$state.snapshot(recipe);
        setCaptureWork(draft,edits.work);
        if(draft.captureRetouch && !draft.captureRetouch.disabled) {
            if(edits.cuts.length) draft.captureRetouch.cuts=edits.cuts;
            else delete draft.captureRetouch.cuts;
        }
        return draft;
    }
    function applyRetouch(edits:LocalEdits) {
        recipe=withLocal(edits);
        editingLocal=false;
        overlay=false;
        edited();
    }

    function previewMatch() {
        if (!ready || !jpeg || !selected || busy || proposal || publishing || maskError) return;
        overlay=false;
        receipt=undefined;
        try {
            const { x, y, w, h } = frame();
            checkFraming(w, h, jpeg.naturalWidth, jpeg.naturalHeight);
            const canvas = document.createElement('canvas');
            const thisSource = source;
            const scale = Math.min(1, MATCH_SIZE / Math.max(w, h));
            const width = canvas.width = Math.round(w * scale);
            const height = canvas.height = Math.round(h * scale);
            const ctx = canvas.getContext('2d', { willReadFrequently: true, colorSpace: 'srgb' })!;
            ctx.imageSmoothingQuality = 'high';
            // Sample the ungraded crop, never the already clipped result canvas.
            ctx.drawImage(thisSource?.pixels ? exposedCanvas(thisSource, null) : original, x, y, w, h, 0, 0, width, height);
            const sample = ctx.getImageData(0, 0, width, height);
            ctx.clearRect(0, 0, width, height);
            ctx.drawImage(jpeg, 0, 0, width, height);
            proposal = matchCaptureExposure(sample, ctx.getImageData(0, 0, width, height),
                recipe, initial.adjust.basic[2], selected.id, thisSource?.gain);
            showBefore = false;
            void tick().then(() => beforeButton?.focus({preventScroll:true}));
            matchError = '';
            render();
        } catch (e) {
            matchError = e instanceof Error ? e.message : String(e);
        }
    }

    function finishMatch(apply: boolean) {
        if (!proposal) return;
        if (apply) {
            recipe = proposal;
            rememberCurve(recipe);
        }
        proposal = undefined;
        showBefore = false;
        void tick().then(() => matchButton?.focus({preventScroll:true}));
        if (apply) edited();
        else render();
    }

    function updateButtons() {
        canUndo=!!history?.canUndo;
        canRedo=!!history?.canRedo;
    }

    async function step(redo:boolean) {
        if (!history || proposal || busy || discard || publishing || editingLocal) return;
        try { await history.step(redo, text=>rollBack(text,true)); }
        catch(e) { problem=String(e); }
        finally { updateButtons(); }
    }

    function nativeHistory(e:Event) {
        if (editingLocal) return;
        const action=(e as CustomEvent).detail;
        if (action!=='undo' && action!=='redo') return;
        if (document.activeElement?.matches('input[type=text]')) document.execCommand(action);
        else void step(action==='redo');
    }

    function setMix(n:number) {
        if (proposal?.captureColor) {
            proposal={...proposal,captureColor:{...proposal.captureColor,mix:n}};
            showBefore=false;
            render();
        } else if (recipe.captureColor) {
            recipe.captureColor.mix=n;
            edited();
        }
    }

    function setTexture(value:number) {
        const layer=recipe.captureRetouch;
        if(!masks?.teeth || !layer || layer.disabled) return;
        if(value) layer.enamelDetail=value;
        else delete layer.enamelDetail;
        overlay=false;
    }

    // Handle ranges after their bound value or custom oninput has run.
    // Checkboxes and selects instead commit once in their change handlers.
    function rangeInput(e:Event) {
        if (e.target instanceof HTMLInputElement && e.target.type==='range') edited(e.target);
    }

    function toggleRetouch(enabled:boolean) {
        if (maskError) delete recipe.captureRetouch;
        else if (recipe.captureRetouch) {
            if (enabled) delete recipe.captureRetouch.disabled;
            else recipe.captureRetouch.disabled=true;
        } else if (enabled && masks) recipe.captureRetouch={
            source:masks.source,amounts:[...masks.amounts],...(masks.teeth ? {protectLips:true} : {})
        };
        maskError='';
        overlay=false;
        edited();
    }

    function edited(slider?:EventTarget) {
        if (!focus) detail=false;
        receipt=undefined;
        discard = false;
        history?.record(JSON.stringify(recipe),slider);
        updateButtons();
        matchError = '';
        render();
    }

    function clearReference() {
        clearActual();
        jpeg = undefined;
        samples.clear();
        staticFit='';
        if (proof) proof.width=1;
        if (ref) URL.revokeObjectURL(ref);
        ref = refError = matchError = '';
    }

    async function reference(i: number) {
        const item = info?.exports[i];
        if (!item || proposal || publishing || busy) return;
        const id = ++request;
        index = i;
        clearReference();
        magnify();
        try {
            const data = await captureReference(args,item.id);
            if (id !== request) return;
            const image = new Image();
            ref = URL.createObjectURL(new Blob([data], {type:'image/jpeg'}));
            image.src=ref;
            try { await image.decode(); }
            catch { throw Error('Cannot decode JPEG'); }
            if (id !== request) return;
            jpeg=image;
            await tick();
            if (id === request) magnify();
        } catch (e) {
            if (id === request) { clearReference(); refError = String(e); }
        }
    }

    function keys(e: KeyboardEvent) {
        if(editingLocal)return;
        if (e.key === 'Escape') {
            e.preventDefault();
            if (!e.repeat) {
                if (actual || (pendingDetail&&!stopped)) resizeDetail();
                else closeView();
            }
        } else if (!publishing && !(e.target instanceof HTMLInputElement && e.target.type==='text') &&
            !e.isComposing && !e.altKey && (e.metaKey || e.ctrlKey) && (e.code==='KeyZ' || e.key.toLowerCase() === 'z')) {
            e.preventDefault();
            void step(e.shiftKey);
        }
        e.stopPropagation();
    }

    function release() {
        session++;
        request++;
        cancelAnimationFrame(raf);
        cancelAnimationFrame(layoutFrame);
        window.removeEventListener('keydown', keys, true);
        window.removeEventListener('develop-history', nativeHistory);
        clearReference();
        ready = pendingDetail = false;
        proposal = history = undefined;
        updateButtons();
        masks=undefined;
        sources.clear();
        switching=editingLocal=false;
        renderError='';
        source=exposed=baseSkin=baseLight=undefined;
        if(original) original.width=result.width=1;
        if(start) start.width=proof.width=closeup.width=1;
    }
    onDestroy(release);

    function closeView() {
        if (busy || editingLocal) return;
        if (publishing){ publishing=false;exportError='';return; }
        if (proposal) { finishMatch(false); return; }
        if (ready && dirty) { discard = !discard; return; }
        closeDialog();
    }

    function closeDialog() {
        release();
        modal.close();
    }

    // Never show a preview from one render version while saving/exporting the other.
    async function loadSource(protect: boolean, id: number) {
        const image = sources.get(protect) ?? await decodePreview(await captureSensor(args, protect), protect);
        if (id !== session) return false;
        if (width && (width !== image.activeWidth || height !== image.activeHeight))
            throw Error('Active frame changed. Reopen this photo.');
        sources.set(protect, image);
        source = image;
        staticFit='';
        exposed = baseSkin = baseLight = undefined;
        width = image.activeWidth;
        height = image.activeHeight;
        original.width = image.image.width;
        original.height = image.image.height;
        original.getContext('2d')!.drawImage(image.image, 0, 0);
        return true;
    }

    async function open() {
        const id = ++session;
        args = {collection, imageId};
        title = name;
        filenameStem=name.replace(/\.raf$/i,'')+'-Cull';
        publishing=exporting=overlay=detail=legacy=false;
        receipt=masks=undefined;
        maskError=exportError='';
        width=height=0;
        info = undefined;
        index = -1;
        problem = '';
        discard = false;
        modal.showModal();
        window.addEventListener('keydown', keys, true);
        window.addEventListener('develop-history', nativeHistory);
        try {
            const data = await captureVersions(args);
            if (session !== id) return;
            info = {...data,masks:null};
            const draft = fromCos(data.edits);
            if (draft.skipped.length) info.issues.push('Skipped · ' + draft.skipped.join(', '));
            initial = {...draft.recipe,captureBase:'srgb16-highlight-v2'};
            const previous=restoreCapture(data.saved??JSON.stringify(initial));
            legacy=previous.captureBase===undefined;
            previous.captureBase??='srgb16-v1';
            recipe=previous;
            rememberCurve(recipe);
            baseline=JSON.stringify(previous);
            history=new CaptureHistory(baseline);
            updateButtons();
            const preferred = preferredReference(recipe, data.exports);
            if (preferred >= 0) void reference(preferred);
            else if (recipe.captureReferenceId) refError = 'Saved reference unavailable';
            if (!await loadSource(recipe.captureBase === 'srgb16-highlight-v2', id)) return;
            try { masks=checkedMasks(data.masks,width,height); checkedMasks(data.masks,width,height,recipe.captureRetouch); }
            catch(err) {
                if(recipe.captureRetouch) maskError=String(err);
                else info.issues.push('Local mask unavailable for the current render');
            }
            ready = true;
            render();
        } catch (e) {
            if (session === id) problem = String(e);
        }
    }

    async function rollBack(text:string, keepView=false){
        if (busy) return false;
        const next=restoreCapture(text);
        if (recipe.captureBase !== next.captureBase) {
            const id = session;
            switching = true;
            try {
                if (!await loadSource(next.captureBase === 'srgb16-highlight-v2', id)) return false;
                problem = '';
            } catch (e) {
                if (session === id) problem = String(e);
                return false;
            } finally { if (session === id) switching=false; }
        }
        recipe=next;
        rememberCurve(recipe);
        if (!keepView) overlay=detail=false;
        try { checkedMasks(masks??null,width,height,recipe.captureRetouch);maskError=''; }
        catch(err) {maskError=recipe.captureRetouch?String(err):'';}
        edited();
        return true;
    }
    function startExport(){
        overlay=detail=false;
        receipt=undefined; exportError='';
        publishing=true; render();
    }

    async function publish(){
        if(!ready||busy||discard||proposal||maskError||renderError||!publishing)return;
        exporting=true;
        const id=session;
        receipt=undefined;exportError='';
        try{
            const written=await exportCaptureDraft(args,JSON.stringify(recipe),{
                name:filenameStem,format,quality,destination,
            });
            if (id!==session || !written) return;
            if(written.width!==outputWidth||written.height!==outputHeight)
                throw Error('Export size mismatch. Check '+written.path);
            receipt=written;
            publishing=false;
        }catch(e){if(id===session)exportError=String(e);}
        finally{if(id===session)exporting=false;}
    }

    async function save() {
        if (!info || !ready || busy || proposal || discard || maskError || renderError) return;
        const value = JSON.stringify(recipe);
        saving = true;
        try {
            await saveCaptureDraft(args,info.saved,value);
            info.saved = baseline = value;
            legacy=false;
            problem = '';
        } catch (e) { problem = String(e); }
        finally { saving = false; }
    }
</script>

<svelte:window onresize={resizeDetail}/>
{#if /\.raf$/i.test(name)}
    <div class="entry"><span>{name}</span><button onclick={open}>Compare versions</button></div>
{/if}
<dialog bind:this={modal} data-develop oncancel={e => { e.preventDefault(); closeView(); }} aria-label="Compare versions">
    <header>
        <strong>{title}</strong>
        <span role="status">{!ready ? problem ? '' : 'Loading previews…' : proposal ? (showBefore ? 'Before match' : 'Match preview') :
            switching ? 'Reprocessing highlights…' : exporting ? 'Rendering full resolution…' : publishing ? 'Export a copy' : saving ? 'Saving…' : dirty ? 'Unsaved changes' : info?.saved ? 'Saved in Cull' : 'Imported starting point'}</span>
        {#if discard}
            <button onclick={() => discard=false}>Keep editing</button>
            <button class="danger" onclick={closeDialog}>Discard changes</button>
        {:else if !proposal && !publishing}
            {#if ready}
                <div class="history" role="group" aria-label="Draft history">
                    <button disabled={busy||!canUndo} aria-label="Undo edit" title="Undo edit · ⌘Z" onclick={()=>step(false)}>
                        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 8h8a5 5 0 0 1 0 10H9M8 3 3 8l5 5"/></svg>
                    </button>
                    <button disabled={busy||!canRedo} aria-label="Redo edit" title="Redo edit · ⇧⌘Z" onclick={()=>step(true)}>
                        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M16 8H8a5 5 0 0 0 0 10h3M12 3l5 5-5 5"/></svg>
                    </button>
                </div>
                <button disabled={busy||!!maskError} onclick={()=>{overlay=false;editingLocal=true;render()}}
                    title="Edit the mask or repair a spot">Retouch{hasWork(recipe.retouch)||recipe.captureRetouch?.cuts?.length?' · Edited':''}</button>
            {/if}
            <button disabled={busy} onclick={closeView}>Close</button>
        {/if}
    </header>
    <main>
        <section>
            <strong>Original</strong>
            <div class="photo">
                <canvas bind:this={original} hidden></canvas>
                <canvas bind:this={start} hidden={!ready} aria-label={detail?'RAF detail':'Unedited RAF'}></canvas>
                {#if !ready}<span>{problem ? 'RAF unavailable' : 'Decoding RAF…'}</span>{/if}
            </div>
            {#if ready && detail && focus}
                <div class="detail-zoom">
                    <span>{actual ? '1:1' : 'Preview · '+(1/focus.scale).toFixed(1)+'×'}</span>
                    {#if !overlay && !proposal && !publishing}
                        <button aria-pressed={!!actual} disabled={busy || discard || !!maskError || !!renderError || (pendingDetail && stopped)}
                            title="Compare the same crop through the full-resolution export renderer"
                            onclick={readActual}>{actual?'Back to area':pendingDetail&&!stopped?'Cancel view':'Actual pixels'}</button>
                    {/if}
                </div>
            {:else}
                {ready ? width+' × '+height+' · LibRaw' : 'RAF'}
            {/if}
        </section>
        <section>
            <strong>Capture One</strong>
            {#if actual && jpeg}
                {@const common=activeCrop(width,height,initial.crop)}
                {#if jpeg.naturalWidth!==common[2] || jpeg.naturalHeight!==common[3]}
                    <span class="scaled"> · Scaled JPEG</span>
                {/if}
            {/if}
            <div class="photo">
                {#if !jpeg}
                    <span>{refError || (info && !info.exports.length ? 'No linked export' : 'Loading…')}</span>
                {/if}
                <canvas bind:this={proof} hidden={!jpeg} aria-label={detail?'Reference detail':'Capture One export'}></canvas>
            </div>
            {#if info?.exports.length}
                <select aria-label="Capture One export" title={selected?.label} value={index}
                    disabled={!!proposal || busy || discard || publishing} onchange={e => reference(Number(e.currentTarget.value))}>
                    {#if index < 0}<option value={-1} disabled>Choose export…</option>{/if}
                    {#each info.exports as item, i}
                        <option value={i}>{info.exports.some(x => item !== x && filename(x) === filename(item)) ? item.label : filename(item)}</option>
                    {/each}
                </select>
            {:else}JPEG{/if}
        </section>
        <section>
            <strong>Cull Develop</strong>
            <div class="photo">
                <canvas bind:this={result} hidden></canvas>
                <canvas bind:this={closeup} hidden={!ready} aria-label={detail?'Retouch detail':'Editable Cull preview'}></canvas>
                {#if pendingDetail && !stopped}
                    <span class="render-wait" role="status">Rendering detail…</span>
                {/if}
                {#if !ready}<span>{problem ? 'Preview unavailable' : 'Waiting for RAF…'}</span>{/if}
            </div>
            {#if proposal}
                <button bind:this={beforeButton} aria-pressed={showBefore} onclick={() => { showBefore = !showBefore; render(); }}>
                    {showBefore ? 'Show match' : 'Show before'}
                </button>
            {:else if info?.exports.length}
                <button bind:this={matchButton} class="match" disabled={!jpeg || !ready || busy || discard || publishing || !!maskError} onclick={previewMatch}
                    title="Preview exposure and color adjustments from this JPEG">Match Capture One</button>
            {:else if info}
                {Object.keys(info.edits).length ? 'Approximate global edits' : 'Neutral starting point'}
            {/if}
        </section>
    </main>
    {#if detailError}<p role="alert">{detailError}</p>{/if}
    {#if problem || renderError || matchError || maskError}
        <p role="alert">{problem || renderError || matchError || maskError}
            {#if maskError}<button disabled={busy} onclick={() => toggleRetouch(false)}>Remove unavailable retouch</button>{/if}
        </p>
    {/if}
    {#if ready}
        {#if legacy}<p class="notice">This draft used the previous preview. Check the new sRGB render before saving or exporting.</p>{/if}
        {#if publishing}
            <fieldset class="output" disabled={exporting} oninput={() => exportError=''}>
                <label>Name <input type="text" bind:value={filenameStem} maxlength="160" />.{format}</label>
                <label>Format
                    <select bind:value={format}>
                        <option value="tif">TIFF · 16-bit</option>
                        <option value="jpg">JPEG · 8-bit</option>
                    </select>
                </label>
                {#if format === 'jpg'}
                    <label>Quality <input type="range" min="70" max="100" step="1" bind:value={quality} />{quality}</label>
                {/if}
                <label>Folder
                    <select bind:value={destination}>
                        <option value="choose">Choose on export…</option>
                        <option value="downloads">Downloads</option>
                    </select>
                </label>
            </fieldset>
            {#if exportError}<p role="alert">{exportError}</p>{/if}
        {:else if proposal}
            <div class="summary" role="status">
                <strong>Exposure {recipe.adjust.basic[2].toFixed(2)} → {proposal.adjust.basic[2].toFixed(2)} EV</strong>
                {#if proposal.captureColor}
                    <label>Color
                        <input type="range" min="0" max="100" value={proposal.captureColor.mix}
                            oninput={e=>setMix(e.currentTarget.valueAsNumber)}/>{proposal.captureColor.mix}%
                    </label>
                {/if}
                {#if isFitted(proposal)}
                    <span>Matched RGB curve</span>
                {:else if recipe.adjust.points[0] && !proposal.adjust.points[0]}
                    <span>Curve reset</span>
                {/if}
                {#if JSON.stringify(recipe.adjust.levels[0])!==JSON.stringify(proposal.adjust.levels[0])}
                    <span>RGB levels reset</span>
                {/if}
            </div>
        {:else}
            <fieldset class="grade" disabled={busy || discard || !!maskError}
                oninput={rangeInput} onchange={()=>history?.endGesture()} onfocusout={()=>history?.endGesture()}>
                <label>Exposure <input type="range" min="-4" max="4" step=".01" bind:value={recipe.adjust.basic[2]} />{recipe.adjust.basic[2].toFixed(2)} EV</label>
                <label>Vignette <input type="range" min="-4" max="4" step=".01" value={recipe.adjust.vignette??0}
                    oninput={e => recipe.adjust.vignette=e.currentTarget.valueAsNumber}/>{(recipe.adjust.vignette??0).toFixed(2)}</label>
                <label>Black <input type="range" min="0" max={recipe.adjust.levels[0][2]-1} bind:value={recipe.adjust.levels[0][0]}/>{recipe.adjust.levels[0][0]}</label>
                <label>White <input type="range" min={recipe.adjust.levels[0][0]+1} max="255" bind:value={recipe.adjust.levels[0][2]}/>{recipe.adjust.levels[0][2]}</label>
                {#if recipe.captureColor}
                    <label>Color <input type="range" min="0" max="100" bind:value={recipe.captureColor.mix}/>{recipe.captureColor.mix}%</label>
                {/if}
                {#if fittedCurve || initial.adjust.points[0]}
                    <label>Curve
                        <select value={!recipe.adjust.points[0] ? 'linear' : isFitted(recipe) ? 'matched' : 'import'}
                            onchange={e => chooseCurve(e.currentTarget.value)}>
                            <option value="linear">Linear</option>
                            {#if initial.adjust.points[0]}<option value="import">Imported</option>{/if}
                            {#if fittedCurve}<option value="matched">Matched</option>{/if}
                        </select>
                    </label>
                {/if}
                <label title="Roll off highlights after exposure. Saved drafts keep their original render until you change it.">
                    <input type="checkbox" checked={recipe.captureBase==='srgb16-highlight-v2'}
                        onchange={e=>{
                            const protect=e.currentTarget.checked;
                            e.currentTarget.checked=!protect;
                            void rollBack(JSON.stringify({...recipe,captureBase:protect?'srgb16-highlight-v2':'srgb16-v1'}),true);
                        }}/>Protect highlights
                </label>
                {#if initial.crop.some(Boolean)}
                    <label><input type="checkbox" checked={recipe.crop.some(Boolean)}
                        onchange={e => { recipe.crop=e.currentTarget.checked ? initial.crop.slice() : [0,0,0,0]; edited(); }}/>Crop</label>
                {/if}
            </fieldset>
            {#if masks && !maskError}
                <fieldset class="retouch" disabled={busy || discard}
                    oninput={rangeInput} onchange={()=>history?.endGesture()} onfocusout={()=>history?.endGesture()}>
                    <label title={masks.teeth ? (recipe.captureRetouch && !recipe.captureRetouch.protectLips ?
                        'Legacy teeth adjustment. Enable lip protection to spare red and pink areas.' :
                        'Cull approximation with lip protection. Inspect the mask before export.') : undefined}>
                        <input type="checkbox" checked={!!recipe.captureRetouch && !recipe.captureRetouch.disabled}
                        onchange={e => toggleRetouch(e.currentTarget.checked)}/>
                        {masks.teeth ? 'Teeth · Cull' : 'Skin · Cull approximation'}
                    </label>
                    {#if recipe.captureRetouch && !recipe.captureRetouch.disabled}
                        {#if masks.teeth}
                            {#if !recipe.captureRetouch.protectLips}
                                <button onclick={()=>{recipe.captureRetouch!.protectLips=true;edited();}}>Protect lips</button>
                            {/if}
                            <label>Desaturate <input type="range" min="0" max="100" step=".1" bind:value={recipe.captureRetouch.amounts[0]}/>{recipe.captureRetouch.amounts[0].toFixed(1)}</label>
                            <label>Brighten <input type="range" min="0" max="100" step=".1" bind:value={recipe.captureRetouch.amounts[1]}/>{recipe.captureRetouch.amounts[1].toFixed(1)}</label>
                            <label title="Recover contrast within bright enamel. Zero keeps the original grade.">
                                Texture
                                <input aria-label="Teeth texture" type="range" min="0" max="100" step="1"
                                    value={recipe.captureRetouch.enamelDetail??0}
                                    oninput={e=>setTexture(e.currentTarget.valueAsNumber)}/>
                                <span class="texture-value">{recipe.captureRetouch.enamelDetail??0}</span>
                            </label>
                        {/if}
                        {#if masks.skin}
                            <label>Evenness <input type="range" min="0" max="100" step=".1" bind:value={recipe.captureRetouch.amounts[2]}/>{recipe.captureRetouch.amounts[2].toFixed(1)}</label>
                        {/if}
                        <label>Opacity <input type="range" min="0" max="100" step=".1" bind:value={recipe.captureRetouch.amounts[3]}/>{recipe.captureRetouch.amounts[3].toFixed(1)}%</label>
                    {/if}
                    <div class="inspection">
                        <button aria-pressed={overlay} onclick={()=>{overlay=!overlay;render();}}>{overlay?'Hide mask':'Show mask'}</button>
                        <button disabled={!focus} aria-pressed={detail} onclick={()=>{detail=!detail;render();}}>{detail?'Fit frame':'Inspect area'}</button>
                    </div>
                </fieldset>
            {/if}
            {#if receipt}
                <p class="receipt" role="status">Exported {receipt.width} × {receipt.height} · {(receipt.bytes/1048576).toFixed(1)} MiB · {(receipt.milliseconds/1000).toFixed(1)} s · {receipt.path}</p>
            {/if}
        {/if}
        <footer>
            {#if publishing}
                <span>From RAF · {outputWidth} × {outputHeight} · sRGB ICC · {format==='tif'?'~'+Math.ceil(outputWidth*outputHeight*6/1048576)+' MiB · ':''}New file only</span>
                <button disabled={exporting} onclick={closeView}>Back</button>
                <button class="primary" disabled={exporting || !filenameStem.trim()} onclick={publish}>
                    {exporting ? 'Exporting…' : destination==='choose'?'Export to…':'Export copy'}
                </button>
            {:else if proposal}
                <span title={selected?.label}>{selected ? filename(selected) : ''}</span>
                <button onclick={() => finishMatch(false)}>Cancel</button>
                <button class="primary" onclick={() => finishMatch(true)}>Apply match</button>
            {:else}
                <div class="meta">
                    {#if recipe.captureReferenceId}
                        <span title={matched?.label}>Based on {matched ? filename(matched) : 'unavailable export'}</span>
                    {/if}
                    {#if info?.issues.length}
                        <details><summary>Import notes ({info.issues.length})</summary>
                            {#each info.issues as issue}<p>{issue}</p>{/each}
                        </details>
                    {/if}
                </div>
                <button disabled={busy || discard} onclick={()=>rollBack(JSON.stringify(initial))}>Reset to import</button>
                <button disabled={!dirty || busy || discard} onclick={()=>rollBack(baseline)}>Revert</button>
                <button disabled={busy || discard || !!maskError || !!renderError || (!dirty && !!info?.saved && !legacy)} onclick={save}>Save draft</button>
                <button class="primary" disabled={busy || discard || !!maskError || !!renderError} onclick={startExport}>Export copy…</button>
            {/if}
        </footer>
    {/if}
    {#if editingLocal}
        <RetouchEditor label={title}
            initial={{work:recipe.retouch??emptyWork(),cuts:recipe.captureRetouch?.cuts??[]}}
            imported={recipe.captureRetouch && !recipe.captureRetouch.disabled?(masks?.teeth?'Teeth':'Skin'):undefined}
            focus={focus?{center:[Math.round((focus.x+focus.scale/2)*unit),Math.round((focus.y+focus.scale/2)*unit)],zoom:1/focus.scale}:undefined}
            paint={(canvas,edits,mask)=>paintPreview(canvas,withLocal(edits),mask)}
            commit={applyRetouch} dismiss={()=>editingLocal=false}/>
    {/if}
</dialog>

<style>
    .entry,header,footer,fieldset,label,.summary { display:flex; align-items:center; gap:12px }
    header { min-height:36px }
    .history { display:flex; gap:6px }
    .history button {
        display:grid; place-items:center; flex:none; width:32px; height:32px; padding:0; border-radius:50%;
    }
    .history svg { width:17px; height:17px; fill:none; stroke:currentColor; stroke-width:1.8; stroke-linecap:round; stroke-linejoin:round }
    .entry { padding:6px 16px; justify-content:flex-end; color:var(--text-caption) }
    dialog {
        /* Keep all three photos fixed when loading, comparing and editing. */
        --photo-height:clamp(120px, min(26vw, 94vh - 300px), 50vh);
        min-height:min(94vh, calc(var(--photo-height) + 294px));
        margin:auto; padding:20px; width:95vw; max-width:1800px; max-height:94vh; overflow:auto;
        background:var(--surface); color:var(--text); border:1px solid var(--border); border-radius:14px;
        font:13px/1.5 var(--font); color-scheme:dark;
    }
    dialog::backdrop { background:color-mix(in srgb,var(--bg) 84%,transparent) }
    main { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:12px; padding:20px 0 4px }
    section { text-align:center; color:var(--text-caption); min-width:0 }
    .photo {
        margin:12px 0; background:var(--bg); height:var(--photo-height); display:grid; place-items:center;
        overflow:hidden; overflow-wrap:anywhere; grid-template:100% / 100%;
    }
    strong { color:var(--text); font-size:15px; overflow-wrap:anywhere }
    .photo > * { grid-area:1 / 1 }
    canvas { width:100%; height:100%; object-fit:contain; min-width:0; min-height:0 }
    .notice,.receipt {color:var(--text-caption); overflow-wrap:anywhere; margin:8px 0}
    .grade {
        display:grid; grid-template-columns:repeat(2,minmax(0,1.16fr)) repeat(2,minmax(0,1fr));
        gap:10px 24px; padding:14px 0;
    }
    .grade label { min-width:0; gap:9px; white-space:nowrap }
    .grade input[type=range] { flex:1; min-width:36px; width:0 }
    .grade select { flex:1; min-width:0 }
    .grade label:has(input[type=checkbox]) { justify-self:start }
    .meta details[open] { max-height:120px; overflow:auto }
    .meta details[open] summary { position:sticky; top:0; background:var(--surface); color:var(--text) }
    .retouch { border-top:1px solid var(--border); gap:10px; padding:10px 0 }
    .retouch input[type=range] { width:clamp(64px,5.75vw,110px) }
    .inspection { display:flex; gap:8px; margin-inline-start:auto; flex-wrap:wrap }
    .inspection button:last-child { min-width:calc(12ch + 22px) }
    .retouch label { white-space:nowrap }
    .texture-value { min-width:3ch; text-align:right }
    .output { padding:18px 0 }
    .output input[type=text] {width:clamp(130px,18vw,250px); cursor:text}
    .photo [hidden] {display:none}
    .photo {position:relative}
    .scaled {white-space:nowrap; font-size:12px}
    .detail-zoom {display:flex;gap:10px;justify-content:center;align-items:center;flex-wrap:wrap}
    .render-wait {position:absolute;bottom:10px;background:#141617ed;color:#f4f4f4;font-size:13px;
        padding:6px 12px;border-radius:8px;pointer-events:none}
    button,select,input[type=text] {
        background:var(--surface); color:var(--text); border:1px solid var(--border);
        border-radius:6px; padding:6px 10px; max-width:100%; white-space:nowrap; cursor:pointer;
        font:inherit; min-height:32px;
    }
    button:hover:enabled,select:hover:enabled { border-color:var(--blue) }
    button:disabled,select:disabled { opacity:.55; cursor:default }
    button:focus-visible,select:focus-visible { outline:2px solid var(--blue); outline-offset:3px }
    .match,button[aria-pressed=true] { color:var(--blue); border-color:currentColor }
    .primary { background:var(--blue); color:var(--bg); font-weight:600 }
    .danger { color:var(--red) }
    .summary,fieldset { min-height:56px; border:0; flex-wrap:wrap; padding:16px 0; gap:18px }
    label { gap:6px; font-variant-numeric:tabular-nums }
    input { accent-color:var(--blue) }
    input[type=range] {
        width:clamp(72px,8vw,130px); appearance:none; background:none; cursor:pointer;
        height:24px; border-radius:4px;
    }
    input[type=range]::-webkit-slider-runnable-track {
        height:4px; background:var(--text-secondary); border-radius:2px;
    }
    input[type=range]::-webkit-slider-thumb {
        appearance:none; display:block; margin-top:-5px;
        border-radius:50%; width:14px; height:14px; background:var(--text);
        box-shadow:0 0 0 1px var(--bg);
    }
    input[type=range]:disabled { opacity:.55; cursor:default }
    input[type=range]:focus-visible { outline:2px solid var(--blue); outline-offset:2px }
    @media (max-width:1120px) {
        .grade { gap:8px 12px }
        .grade label { gap:6px }
    }
    @media (max-width:800px) {
        .grade { grid-template-columns:repeat(2,minmax(0,1fr)) }
    }
    @media (max-width:530px) {
        .grade { grid-template-columns:1fr }
    }
    header span,footer span,.meta { flex:1; color:var(--text-caption); overflow-wrap:anywhere }
    footer { min-height:56px; border-top:1px solid var(--border); padding-top:16px; flex-wrap:wrap }
    .meta { min-width:120px }
    summary { cursor:pointer }
    [role=alert] { color:var(--orange); overflow-wrap:anywhere; margin-top:12px }
    @media (max-width:1000px) {
        dialog { --photo-height:clamp(120px, min(26vw, 94vh - 342px), 50vh);
            min-height:min(94vh, calc(var(--photo-height) + 336px)) }
        fieldset { gap:10px 14px }
    }
    @media (max-width:900px) {
        dialog { padding:14px; font-size:12px }
        header,footer { gap:8px }
        main { gap:8px }
    }
    @media (max-height:730px) {
        dialog { --photo-height:clamp(115px,min(22vw,94vh - 405px),50vh); padding:14px 16px }
        main { padding:8px 0 2px }
        .photo { margin:7px 0 }
        .grade,.retouch,.summary,.output { min-height:40px; padding:8px 0; gap:7px 12px }
        .retouch { gap:7px 9px }
        footer { min-height:44px; padding-top:10px; gap:10px }
    }
</style>
