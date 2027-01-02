<script lang="ts">
    import './develop-range.css';
    import { activeSession } from '$lib/stores';
    import { saveRating } from '$lib/rating-actions';
    import { savePhotoDecision } from '$lib/photo-decision';
    import { resolveImageOriginalPath } from '$lib/api';
    import { copyAdjustments, pasteAdjustments, hasCopiedAdjustments } from '$lib/develop-clipboard';
    import {afterExposure,decodePreview,paintedHighlights,type PreviewSource} from '$lib/capture-highlights';
    import RetouchEditor from './RetouchEditor.svelte';
    import {emptyWork,hasWork,paintedSource,projection,type LocalEdits} from '$lib/retouch';
    import {fujiLuts,fujiCube,isFujiLut} from '$lib/fuji-luts';
    import ToneTools from './ToneTools.svelte';
    import {neutral,vignette} from '../adjustments';
    import {masterJob,recipeKey} from '$lib/develop-master';
    import {levels} from '$lib/levels';
    import {defaults,savedPatterns,resolveNames,type Naming} from '$lib/output-name';
    import CropFrame from './CropFrame.svelte';
    import {centered,cropPixels,cropRatios,lockedFrame} from '$lib/crop-frame';
    import {cameraFilm,filmGroups,filters,filterFamily,shotId,type Look} from '$lib/fuji-look';
    import { EditHistory } from '$lib/develop-history';
    import { sizes, aspect, place } from '$lib/export-sizes';
    import { onMount, untrack } from 'svelte';
    import {convertFilm,linearPacket,sampleBorder,type Film,type Linear} from '$lib/negative';
    import { invoke } from '@tauri-apps/api/core';
    import { fresh, grade, rotatedBounds, levelDelta, parseCube, restore, type Recipe } from '$lib/develop';
    import { getRafSensorPreview } from '$lib/api';
    import { parseRafSensorPreview } from '$lib/raf-sensor-preview';
    import { developGeometry, fitDevelopView, panDevelop, stepDevelopZoom,
        toggleDevelopInspection, zoomDevelop, type DevelopView, type Point } from '$lib/develop-zoom';
    import { installDevelopZoomGestures } from '$lib/develop-zoom-gestures';

    let {id,hash,filename,raf,close,initial}: {initial?:HTMLImageElement,id:string;hash:string;filename:string;raf:boolean;close:()=>void}=$props();
    const key=untrack(()=>recipeKey(hash,id));
    type Route='apple'|'compat'|'camera'|'jpeg';
    let modal:HTMLDialogElement,canvas:HTMLCanvasElement;
    let recipe=$state<Recipe>(fresh());
    let editingLocal=$state(false);
    let route=$state<Route>(untrack(()=>raf?'apple':'jpeg')),lens=$state(true),supported=$state(false);
    let actual=$state(''),warning=$state(''),message=$state(''),saved=$state(''),canSave=$state(false);
    let busy=$state(false),exporting=$state(false),before=$state(false),ready=$state(false),dims=$state('');
    let hasImage=$state(false);
    let actions=$state<HTMLDivElement>();
    // A Loupe asset may have a different origin. WKWebView can still reject
    // PNG encoding on a reused bitmap even after its dimensions are reset.
    // Keep the handoff entirely separate from the edited/exportable canvas.
    let loupe:HTMLCanvasElement;
    let showingLoupe=$state(false);
    function showInitial(img?:HTMLImageElement){
        if(!img?.complete||!img.naturalWidth||!img.naturalHeight)return;
        const k=Math.min(1,2048/Math.max(img.naturalWidth,img.naturalHeight));
        try{
            loupe.width=Math.max(1,Math.round(img.naturalWidth*k));
            loupe.height=Math.max(1,Math.round(img.naturalHeight*k));
            loupe.getContext('2d')!.drawImage(img,0,0,loupe.width,loupe.height);
            showingLoupe=hasImage=true;
        }catch{/* An unavailable Loupe preview must never block the real render. */}
    }
    let histogram=$state.raw<ReturnType<typeof levels>|null>(null);
    let custom=$state<Naming[]>(savedPatterns()),pattern=$state<Naming>({...defaults[0]});
    let editingName=$state(false),jobName=$state(''),presetName=$state(''),date=$state('');
    const patterns=$derived([...defaults,...custom]);
    const needsJob=$derived((pattern.file+pattern.folder).includes('{job}'));
    function storeNaming(list:Naming[]){
        try{localStorage.setItem('develop.naming.v1',JSON.stringify(list));custom=list;message='';return true}
        catch{message='Could not save naming preset';return false}
    }
    function saveNaming(){
        const title=presetName.trim();
        if(!title||patterns.some(p=>p.title.toLowerCase()===title.toLowerCase())){message='Choose a new preset name';return}
        const next={...pattern,title};
        if(storeNaming([...custom,next])){pattern=next;presetName='';editingName=false}
    }
    let delivery=$state(false),importing=$state(false),cubeError=$state('');
    let cubeRequest=0;
    function showDelivery(open:boolean){
        if(open&&localError){message=localError;return}
        if(open)date=new Date().toLocaleDateString('sv-SE');
        sampling=false;delivery=open;undoneEdits=0;frames=new EditHistory(framing(),same);updateButtons();before=false;tool=null;line=null;message='';
        requestAnimationFrame(()=>{const el=modal?.querySelector('aside');if(el)el.scrollTop=0;});
    }
    let format=$state('png'),destination=$state('Downloads'),quality=$state(92);
    let effective=$state<Route>('camera');
    const allowLook=$derived(raf&&effective!=='camera'&&recipe.film==='off');
    let preset=$state('original'),customW=$state(1600),customH=$state(1200),landscape=$state(false);
    let fill=$state(false),posX=$state(50),posY=$state(50),upscale=$state(false);
    let preview=$state<HTMLCanvasElement>();
    const paper=$derived(sizes.find(i=>i.title===preset)?.group==='Print');
    const target=$derived.by(():[number,number]|null=>{
        if(format==='png'||preset==='original')return null;
        if(preset==='custom')return [customW,customH];
        const s=sizes.find(i=>i.title===preset)!;
        return paper&&landscape?[s.h,s.w]:[s.w,s.h];
    });
    const output=$derived(resolveNames(pattern,{
        image:filename.replace(/\.[^.]+$/,''),format:format.toUpperCase(),date,job:jobName.trim(),
        size:target?target.join('x'):format==='png'?'preview':'full'
    }));
    const invalid=$derived(!!target&&(target.some(x=>!Number.isInteger(x)||x<1||x>30000)||target[0]*target[1]>150000000));
    const placement=$derived.by(()=>{
        if(!target||invalid||!dims)return '';
        const [w,h]=dims.split(' × ').map(Number);
        const delta=w*target[1]-h*target[0];
        return !delta?'':(delta>0)===fill?'horizontal':'vertical';
    });
    function choose(id:string){preset=id;posX=posY=50;upscale=false;outputEdit();}
    function layout(){
        if(!preview||!target||invalid||!ready)return;
        const [w,h]=target,k=Math.min(1800/w,1400/h);
        preview.width=Math.max(1,Math.round(k*w));preview.height=Math.max(1,Math.round(k*h));
        const ctx=preview.getContext('2d')!;
        ctx.fillStyle='white';ctx.fillRect(0,0,preview.width,preview.height);
        ctx.drawImage(canvas,...place(preview.width,preview.height,canvas.width,canvas.height,fill,posX,posY));
    }
    $effect(()=>{if(preview)layout();});
    let base=$state.raw<HTMLCanvasElement|null>(null),token=0;
    let highlights=$state.raw<PreviewSource>();
    let lut=$derived(recipe.fujiLut && allowLook ? fujiCube(recipe.fujiLut) : recipe.lut?parseCube(recipe.lut):null);
    let cameraName=$state('');
    const shot=$derived(shotId(cameraName));
    const selected=$derived(recipe.fujiLut??recipe.look);
    const mono=$derived(filterFamily(selected));
    const linked=$derived(recipe.asShot&&shot===selected);
    function chooseLook(value:string){
        const id=value==='shot'?shot:value;
        if(!id)return;
        if(value==='shot'&&recipe.lut)return;
        if(value==='shot')recipe.asShot=true;
        else delete recipe.asShot;
        if(isFujiLut(id)){
            if(recipe.lut)return;
            if(!recipe.fujiLut||value==='shot')recipe.amount=100;
            recipe.fujiLut=id;
            recipe.look='off';
        }else{
            delete recipe.fujiLut;
            if(!recipe.lut)recipe.amount=100;
            recipe.look=id as Look;
        }
        before=false;message='';save();
    }
    let sampling=$state(false);
    let scan=$state.raw<Linear|null>(null);
    let picking=$state(false),guard=$state('');
    function renderScan(source:Linear,mode=recipe.film){
        const rawView=mode==='colour'&&(picking||!recipe.mask);
        const {pixels,warnings}=convertFilm(source,rawView?'off':mode,recipe.mask);
        const c=document.createElement('canvas');c.width=source.width;c.height=source.height;
        c.getContext('2d',{willReadFrequently:true})!.putImageData(new ImageData(pixels,source.width,source.height),0,0);
        guard=warnings+' pixels outside open (0,1) in linear RGB · not sensor clipping';
        return c;
    }
    let filmError=$state(''),pendingFilm=$state<Film|null>(null);
    function installLinear(packet:ArrayBuffer,mode:Film){
        const source=linearPacket(packet),flags=new Uint8Array(packet);
        const control=!!flags[0],enabled=!!flags[1];
        // Construct the new preview before replacing either the working grade
        // or its renderer. A failed probe must not enter history or storage.
        const image=renderScan(source,mode);
        scan=source;highlights=undefined;supported=control;
        effective='apple';base=image;warning='';
        actual='Linear Apple RAW · lens '+(control?(enabled?'on':'off'):'unavailable');
    }
    async function filmMode(mode:Film){
        if(busy||mode===recipe.film)return;
        sampling=false;message='';filmError='';
        if(mode!=='off'&&!scan){
            const ticket=++token;
            busy=true;pendingFilm=mode;
            try{
                const packet=await invoke<ArrayBuffer>('develop_source',{imageId:id,route:'linear',lens});
                if(token!==ticket)return;
                installLinear(packet,mode);
            }catch(e){
                if(token===ticket)filmError='Negative requires linear RAW · '+String(e);
                return;
            }finally{
                if(token===ticket){busy=false;pendingFilm=null;}
            }
        }else if(mode!=='off'&&scan){
            base=renderScan(scan,mode);
        }
        recipe.film=mode;tool=null;line=null;before=false;
        if(mode==='off')recipe.mask=null;
        picking=mode==='colour'&&!recipe.mask;
        save();
        if(mode==='off')void load(route,false);
    }
    function pick(e:PointerEvent){
        if(!scan||!picking||!ready||busy)return;
        const b=canvas.getBoundingClientRect();
        try{
            recipe.mask=sampleBorder(scan,Math.floor((e.clientX-b.left)*scan.width/b.width),Math.floor((e.clientY-b.top)*scan.height/b.height));
            picking=false;message='';base=renderScan(scan);save();
        }catch(err){message=String(err);}
    }
    let tool=$state<'trim'|null>(null),leveling=$state(false),draftAngle=$state(0);
    let line=$state<{id:number;x:number;y:number;u:number;v:number}|null>(null);
    const same=(a:unknown,b:unknown)=>JSON.stringify(a)===JSON.stringify(b);
    let viewW=$state(0),viewH=$state(0);
    // View-only state: never resize the graded bitmap, invalidate its histogram,
    // persist a recipe, or enter undo history merely to inspect the photo.
    let inspectionBounds:HTMLDivElement;
    let viewportWidth=$state(0),viewportHeight=$state(0);
    let renderedSize=$state({width:0,height:0});
    const viewport=$derived({width:viewportWidth,height:viewportHeight});
    let inspection=$state<DevelopView>(fitDevelopView());
    const inspectionMode=$derived(tool!=='trim'&&!delivery&&!picking&&!sampling);
    const inspectionInteractive=$derived(inspectionMode&&ready&&!busy&&!exporting&&!editingLocal);
    const zoomGeometry=$derived(inspectionMode&&!showingLoupe?developGeometry(inspection,viewport,renderedSize):null);
    const zoomReadout=$derived(zoomGeometry?Math.max(1,Math.round(zoomGeometry.scale*100))+'% preview':'—');
    const atFit=$derived(!zoomGeometry||zoomGeometry.scale<=zoomGeometry.fit+1e-8);
    let zoomDrag=$state<{id:number;x:number;y:number}|null>(null);
    let zoomGestures:ReturnType<typeof installDevelopZoomGestures>|undefined;
    function canInspect(){
        return !!zoomGeometry&&inspectionInteractive&&!actions?.matches(':popover-open');
    }
    function fitInspection(){resetInspectionGestures();inspection=fitDevelopView()}
    function scaleInspection(scale:number,point?:Point){
        if(canInspect()&&!zoomDrag)inspection=zoomDevelop(inspection,viewport,renderedSize,scale,point);
    }
    function stepInspection(direction:1|-1){
        if(canInspect()&&!zoomDrag)inspection=stepDevelopZoom(inspection,viewport,renderedSize,direction);
    }
    function toggleInspection(point?:Point){
        if(canInspect()&&!zoomDrag)inspection=toggleDevelopInspection(inspection,viewport,renderedSize,point);
    }
    function panInspection(delta:Point){
        if(canInspect())inspection=panDevelop(inspection,viewport,renderedSize,delta);
    }
    function stopInspectionDrag(){
        const previous=zoomDrag;
        zoomDrag=null;
        if(previous&&canvas?.hasPointerCapture?.(previous.id))canvas.releasePointerCapture(previous.id);
    }
    function resetInspectionGestures(){
        stopInspectionDrag();zoomGestures?.reset();
    }
    // Fit-only tools use their own coordinate systems and interactions. The
    // inspector's framing is suspended, not destroyed, while using them.
    $effect(()=>{if(!inspectionInteractive)untrack(resetInspectionGestures)});
    $effect(()=>{if(viewport.width&&viewport.height)untrack(resetInspectionGestures)});
    function inspectPointer(e:PointerEvent){
        if(e.type==='pointerdown'){
            if(e.button!==0||e.ctrlKey||!e.isPrimary||e.pointerType==='touch'||!zoomGeometry?.canPan)return;
            stopInspectionDrag();
            e.preventDefault();canvas.focus({preventScroll:true});
            canvas.setPointerCapture(e.pointerId);
            zoomDrag={id:e.pointerId,x:e.clientX,y:e.clientY};
        }else if(zoomDrag&&zoomDrag.id===e.pointerId){
            if(e.type!=='pointermove'||!(e.buttons&1)){stopInspectionDrag();return}
            e.preventDefault();
            panInspection({x:e.clientX-zoomDrag.x,y:e.clientY-zoomDrag.y});
            zoomDrag={id:e.pointerId,x:e.clientX,y:e.clientY};
        }
    }
    function inspectDoubleClick(e:MouseEvent){
        if(!canInspect()||e.button!==0||e.ctrlKey)return;
        const rect=inspectionBounds.getBoundingClientRect();
        e.preventDefault();e.stopPropagation();
        toggleInspection({x:e.clientX-rect.left-rect.width/2,y:e.clientY-rect.top-rect.height/2});
    }
    let draft=$state<number[]>([0,0,0,0]),aspectLock=$state(0);
    const sourceAspect=$derived(base?(recipe.turns%2?base.height/base.width:base.width/base.height):1);
    const ratio=$derived(aspectLock===-1?1:aspectLock/sourceAspect);
    const guideDelta=$derived(line?levelDelta(line.u-line.x,line.v-line.y):null);
    type Box={crop:number[],aspectLock:number,angle:number};
    const geometry=():Box=>({crop:[...draft],aspectLock,angle:draftAngle});
    let boxes:EditHistory<Box>;
    function startCrop(draw=false){
        if(!frame||!ready||picking)return;
        sampling=false;
        tool='trim';line=null;before=false;message='';
        draft=lockedFrame(sourceAspect,1,recipe);
        aspectLock=recipe.cropOriginal?-1:recipe.cropAspect??0;
        draftAngle=recipe.angle;leveling=draw;
        boxes=new EditHistory(geometry(),same);
        canvas.focus({preventScroll:true});
        updateButtons();
    }
    function changeCrop(crop:number[],record:boolean){
        draft=crop;
        if(record){boxes.record(geometry());updateButtons()}
    }
    function aspectCrop(value:number){
        if(!base)return;
        const [w,h]=recipe.turns%2?[base.height,base.width]:[base.width,base.height];
        const a=value===-1?w/h:value;
        if(a&&Math.min(a*h/w,w/(a*h))<.05){message='Aspect too narrow for this frame';return}
        aspectLock=value;message='';
        changeCrop(value?centered(w,h,a,draft):[...draft],true);
    }
    function finishCrop(apply:boolean){
        tool=null;line=null;leveling=false;message='';
        if(apply){
            recipe.crop=[...draft];recipe.angle=draftAngle;
            if(aspectLock===-1)recipe.cropOriginal=true;
            else delete recipe.cropOriginal;
            if(aspectLock>0)recipe.cropAspect=aspectLock;
            else delete recipe.cropAspect;
            save();
        }
        updateButtons();
    }
    let edits:EditHistory<Recipe>;
    const framing=()=>({preset,fill,posX,posY,customW,customH,landscape,upscale,quality});
    let undoneEdits=0;
    let frames=new EditHistory(framing(),same);
    let canUndo=$state(false),canRedo=$state(false);
    let gesture:number|undefined,serial=0;
    let scrubbing=$state(false);
    let scratch:HTMLCanvasElement|undefined;
    function startGesture(e:PointerEvent){
        if(editingLocal)return;
        if(e.target instanceof HTMLInputElement&&e.target.type==='range'){
            gesture=++serial;
            scrubbing=!delivery&&tool!=='trim'&&!!e.target.closest('aside');
        }else if(e.target instanceof Element&&e.target.closest('aside .plot'))scrubbing=true;
    }
    function finishGesture(){gesture=undefined;scrubbing=false}
    function updateButtons(){
        if(tool==='trim'){canUndo=boxes.canUndo;canRedo=boxes.canRedo;return}
        const output=delivery&&format!=='png';
        canUndo=!!edits?.canUndo||(output&&frames.canUndo);
        canRedo=!!edits?.canRedo||(output&&frames.canRedo);
    }
    function outputEdit(){
        if(frames.record(framing(),gesture)){edits.branch();undoneEdits=0;}message='';updateButtons();
    }
    function step(redo=false){
        if(busy||exporting)return;
        finishGesture();
        if(tool==='trim'){
            const box=boxes.step(redo);
            if(box){draft=[...box.crop];aspectLock=box.aspectLock;draftAngle=box.angle;leveling=false;line=null;message='';updateButtons()}
            return;
        }
        const f=delivery&&format!=='png'&&(!redo||!undoneEdits)?frames.step(redo):undefined;
        if(f){
            ({preset,fill,posX,posY,customW,customH,landscape,upscale,quality}=f);
        }else{
            const r=edits.step(redo);
            if(!r)return;
            if(delivery)undoneEdits=Math.max(0,undoneEdits+(redo?-1:1));
            const reload=r.film!==recipe.film||!same(r.mask,recipe.mask);
            const changeRaw=effective==='compat' && !!r.libRawHighlights!==!!recipe.libRawHighlights;
            recipe=structuredClone(r);before=false;tool=null;line=null;sampling=false;
            picking=r.film==='colour'&&!r.mask;
            persist();
            if(reload)void load(route,false);
            else if(changeRaw)void load(route,false);
        }
        message='';updateButtons();
    }
    function textFocus(){
        return document.activeElement?.matches('input[type=text],textarea,[contenteditable=true]');
    }
    function nativeHistory(e:Event){
        if(editingLocal)return;
        const action=(e as CustomEvent).detail;
        if(textFocus())document.execCommand(action);
        else step(action==='redo');
    }
    function shortcut(e:KeyboardEvent){
        if(editingLocal)return;
        if(!(e.ctrlKey||e.metaKey)||e.altKey||e.isComposing||
            (e.code!=='KeyZ'&&e.key.toLowerCase()!=='z'))return;
        e.stopImmediatePropagation();
        if(textFocus())return;
        e.preventDefault();step(e.shiftKey);
    }
    function oriented(c:HTMLCanvasElement,degrees:number) {
        if(!recipe.turns&&!degrees)return c;
        const b=rotatedBounds(c.width,c.height,recipe.turns,degrees);
        const out=document.createElement('canvas');out.width=b.width;out.height=b.height;
        const ctx=out.getContext('2d',{willReadFrequently:true})!;
        ctx.translate(b.width/2,b.height/2);ctx.rotate(b.radians);ctx.drawImage(c,-c.width/2,-c.height/2);
        return out;
    }
    function workSource(src:HTMLCanvasElement,work?:Recipe['retouch']){
        return highlights?paintedHighlights(highlights,recipe.adjust.basic[2],work):paintedSource(src,work);
    }
    const localSource=$derived.by(()=>{
        if(!base||before||picking)return {c:base,issue:''};
        try{return {c:workSource(base,recipe.retouch),issue:''}}
        catch(e){return {c:base,issue:String(e)}}
    });
    const localError=$derived(localSource.issue);
    const frame=$derived.by(()=>{
        const c=localSource.c;
        return picking||!c?c:oriented(c,tool==='trim'?draftAngle:recipe.angle);
    });
    function paintLocal(out:HTMLCanvasElement,edits:LocalEdits){
        if(!base) throw Error('Wait for the source.');
        const c=oriented(workSource(base,edits.work),recipe.angle);
        const {x,y,w,h}=cropPixels(c.width,c.height,recipe);
        out.width=w;out.height=h;
        const pixels=c.getContext('2d')!.getImageData(x,y,out.width,out.height);
        grade(pixels.data,highlights?afterExposure(recipe):recipe,lut,allowLook);
        vignette(pixels.data,out.width,out.height,recipe.adjust);
        out.getContext('2d',{willReadFrequently:true})!.putImageData(pixels,0,0);
        return projection(base.width,base.height,c.width/2-x,c.height/2-y,
            recipe.turns*Math.PI/2+recipe.angle*Math.PI/180);
    }
    function applyRetouch({work}:LocalEdits){
        if(hasWork(work))recipe.retouch=work;
        else delete recipe.retouch;
        editingLocal=false;before=false;message='';
        save();
    }
    function angle(value:number){
        if(!Number.isFinite(value))return;
        const degrees=Math.round(Math.max(-45,Math.min(45,value))*100)/100;
        if(tool==='trim'){
            draftAngle=degrees;
            setGuide(false);
            boxes.record(geometry());updateButtons();
        }else{recipe.angle=degrees;save()}
    }
    function setGuide(enabled:boolean){
        leveling=enabled;line=null;message='';
        canvas?.focus({preventScroll:true});
    }
    import {turnFrame,previewJpeg} from '$lib/portrait-turn';
    import {detectPortraitTurn} from '$lib/api';
    let checkingTurn=$state(false),turnNote=$state('');
    let turnTimer:ReturnType<typeof setTimeout>|undefined;
    function rotate(dir:number){
        turnNote='';
        turnFrame(recipe,dir);
        save();
    }
    async function autoRotate(){
        const start=inspectEdit(),ticket=token;
        if(!start.ready||!frame||checkingTurn)return;
        clearTimeout(turnTimer);turnNote='';checkingTurn=true;
        try{
            const turns=await detectPortraitTurn(previewJpeg(frame));
            const now=inspectEdit();
            if(ticket!==token||!modal?.open||!now.ready||now.revision!==start.revision
                ||storageSnapshot()!==knownStorage||sampling||delivery)return;
            if(turns===null)turnNote='Unsure';
            else if(turns===0)turnNote='Upright';
            else {
                rotate(turns);
                turnNote=turns===2?'180°':turns===3?'90° left':'90° right';
            }
        }catch{turnNote='Unavailable'}
        finally{
            checkingTurn=false;
            if(turnNote)turnTimer=setTimeout(()=>turnNote='',2500);
        }
    }
    function pointer(e:PointerEvent){
        // Neither a secondary click nor macOS Control-click samples the photo.
        if(e.type==='pointerdown'&&(e.button!==0||e.ctrlKey||!e.isPrimary||busy))return;
        if(inspectionMode){
            if(canInspect())inspectPointer(e);
            else stopInspectionDrag();
            return;
        }
        if(sampling&&tool!=='trim'&&!delivery&&!picking&&frame&&ready&&e.type==='pointerdown'){
            const rect=canvas.getBoundingClientRect();
            const origin=cropPixels(frame.width,frame.height,recipe);
            const x=origin.x+Math.floor((e.clientX-rect.left)*canvas.width/rect.width);
            const y=origin.y+Math.floor((e.clientY-rect.top)*canvas.height/rect.height);
            const px=frame.getContext('2d')!.getImageData(Math.max(0,Math.min(frame.width-5,x-2)),Math.max(0,Math.min(frame.height-5,y-2)),5,5).data;
            const sum=[0,0,0];
            for(let i=0;i<100;i+=4)for(let k=0;k<3;k++)sum[k]+=px[i+k]/25;
            try{
                const [k,t]=neutral(sum[0],sum[1],sum[2]);
                recipe.adjust.basic[0]=k;recipe.adjust.basic[1]=t;
                sampling=false;before=false;message='';save();
            }catch(err){message=String(err)}
            return;
        }
        if(picking){if(e.type==='pointerdown')pick(e);return;}
        if(tool!=='trim'||!leveling||busy||!ready)return;
        const b=canvas.getBoundingClientRect();
        const x=Math.max(b.left,Math.min(b.right,e.clientX)),y=Math.max(b.top,Math.min(b.bottom,e.clientY));
        if(e.type==='pointerdown'){
            if(line&&line.id!==e.pointerId)return;
            e.preventDefault();canvas.focus({preventScroll:true});
            message='';canvas.setPointerCapture(e.pointerId);line={id:e.pointerId,x,y,u:x,v:y};return;
        }
        if(!line||line.id!==e.pointerId)return;
        if(e.type==='lostpointercapture'||e.type==='pointercancel'||
           (e.type==='pointermove'&&!(e.buttons&1))){
            line=null;return;
        }
        line.u=x;line.v=y;
        if(e.type!=='pointerup')return;
        const dx=x-line.x,dy=y-line.y;
        const delta=levelDelta(dx,dy);
        if(delta!==null){
            angle(draftAngle+delta);
        }else message='Draw a longer guide';
        line=null;
    }
    let pasteReady=$state(hasCopiedAdjustments());
    let deciding=$state(false);
    async function photoAction(action:()=>Promise<unknown>){
        if(deciding)return;
        actions?.hidePopover();
        deciding=true;
        try{await action()}
        catch(error){message=String(error)}
        finally{deciding=false}
    }
    async function revealPhoto(){
        const path=await resolveImageOriginalPath(id);
        const {revealItemInDir}=await import('@tauri-apps/plugin-opener');
        await revealItemInDir(path);
    }
    function transferTone(paste:boolean){
        actions?.hidePopover();
        try{
            if(paste){
                recipe=pasteAdjustments(recipe);
                before=false;save();message='Adjustments pasted';
            }else{
                copyAdjustments(recipe);pasteReady=true;message='Adjustments copied';
            }
        }catch(error){message=String(error)}
    }
    let photoSurface:HTMLDivElement;
    function surfaceMenu(e:MouseEvent){
        if(!(e.target instanceof Node) || !photoSurface?.contains(e.target))return;
        if(e.type==='mouseup'&&e.button!==2&&!(e.button===0&&e.ctrlKey))return;
        e.preventDefault();
        e.stopPropagation();
        if(editingLocal||delivery||exporting||tool==='trim'||line||zoomDrag||gesture!==undefined||scrubbing)return;
        headerMenu(e);
    }
    // WebKit can light-dismiss an auto popover on the mouse-up following
    // contextmenu. Present it again on that release if it was dismissed.
    function releaseHeader(e:MouseEvent){
        if(e.button===2 || (e.button===0 && e.ctrlKey))headerMenu(e);
    }
    function headerMenu(e:MouseEvent){
        if(!actions || delivery || tool==='trim')return;
        const target=e.target;
        if(target instanceof Element && target.closest('input, textarea, select, [contenteditable], [popover]'))return;
        e.preventDefault();
        e.stopPropagation();
        const menu=actions;
        requestAnimationFrame(()=>{
            if(actions!==menu||!menu.isConnected||!modal.open)return;
            if(!menu.matches(':popover-open'))menu.showPopover();
            const {width,height}=menu.getBoundingClientRect();
            menu.style.left=Math.max(6,Math.min(e.clientX,window.innerWidth-width-6))+'px';
            menu.style.top=Math.max(6,Math.min(e.clientY,window.innerHeight-height-6))+'px';
        });
    }
    function keys(e:KeyboardEvent){
        if(editingLocal)return;
        if(actions?.matches(':popover-open')){
            if(e.key==='Escape'){e.preventDefault();e.stopPropagation();actions.hidePopover()}
            return;
        }
        if((e.key==='ContextMenu'||(e.shiftKey&&e.key==='F10'))&&actions&&!exporting&&!delivery&&tool!=='trim'){
            e.preventDefault();
            actions.showPopover();
            actions.querySelector<HTMLButtonElement>('button:enabled')?.focus();
            return;
        }
        if(sampling&&e.key==='Escape'){e.preventDefault();sampling=false;message='';return}
        if(busy||exporting||delivery)return;
        if(tool==='trim'){
            if(e.key==='Enter'&&e.target instanceof HTMLInputElement){
                e.preventDefault();e.target.blur();return;
            }
            if(!e.altKey&&!e.ctrlKey&&!e.metaKey&&!(e.target instanceof HTMLInputElement||e.target instanceof HTMLSelectElement)){
                if(e.key.toLowerCase()==='h'){e.preventDefault();setGuide(!leveling);return}
                if(e.key.toLowerCase()==='c'){e.preventDefault();setGuide(false);return}
                if(e.key==='['||e.key===']'){e.preventDefault();angle(draftAngle+(e.key==='['?-.1:.1));return}
            }
            if(e.key==='Escape'||(e.key==='Enter'&&!(e.target instanceof HTMLButtonElement))){
                e.preventDefault();finishCrop(e.key==='Enter');
            }
            return;
        }
        if(e.target instanceof HTMLInputElement||e.target instanceof HTMLSelectElement||e.target instanceof HTMLTextAreaElement||
            (e.target instanceof HTMLElement&&e.target.isContentEditable)||e.metaKey||e.ctrlKey||e.altKey||e.isComposing)return;
        if(picking)return;
        if(canInspect()&&['0','z','+','=','-'].includes(e.key.toLowerCase())){
            e.preventDefault();e.stopPropagation();
            if(e.key==='0')fitInspection();
            else if(e.key.toLowerCase()==='z')toggleInspection();
            else stepInspection(e.key==='-'?-1:1);
            return;
        }
        if(canInspect()&&e.target===canvas&&zoomGeometry?.canPan&&e.key.startsWith('Arrow')){
            const step=e.shiftKey?80:24;
            e.preventDefault();e.stopPropagation();
            panInspection({x:step*(+(e.key==='ArrowRight')-+(e.key==='ArrowLeft')),
                y:step*(+(e.key==='ArrowDown')-+(e.key==='ArrowUp'))});
            return;
        }
        if(e.key.toLowerCase()==='h'){e.preventDefault();startCrop(true)}
        if(e.key.toLowerCase()==='c'){e.preventDefault();startCrop()}
        if(e.key==='['||e.key===']')angle(recipe.angle+(e.key==='['?-0.1:0.1));
    }
    const preference='develop.renderer.v1';

    onMount(()=>{
        modal.showModal();
        zoomGestures=installDevelopZoomGestures(photoSurface,inspectionBounds,{
            enabled:()=>canInspect()&&!zoomDrag,
            magnify:(factor,point)=>{if(zoomGeometry)scaleInspection(zoomGeometry.scale*factor,point)},
            pan:panInspection
        });
        showInitial(initial);
        // Inspect only the embedded JPEG. No additional sensor decode or image render.
        if(raf)void invoke<ArrayBuffer>('develop_source',{imageId:id,route:'film',lens:false})
            .then(data=>{cameraName=cameraFilm(new Uint8Array(data));})
            .catch(()=>{cameraName='';});
        try{
            const stored=localStorage.getItem(key);knownStorage=stored;
            recipe=restore(stored);
            // Old recipes keep their approved LibRaw rendering. The new
            // default only affects newly opened RAWs in this editor.
            if(!stored && raf)recipe.libRawHighlights=true;
            canSave=true;
            if(raf){
                const pref=JSON.parse(localStorage.getItem(preference)||'{}');
                if(pref.route==='compat'||pref.route==='apple')route=pref.route;
                lens=pref.lens!==false;
            }
        }catch{saved='Unreadable saved state · reset to replace';}
        if(raf)picking=recipe.film==='colour'&&!recipe.mask;
        edits=new EditHistory($state.snapshot(recipe),same);
        window.addEventListener('keydown',shortcut,true);
        window.addEventListener('develop-history',nativeHistory);
        void load(route,false);
        return ()=>{clearTimeout(turnTimer);token++;resetInspectionGestures();zoomGestures?.dispose();modal.close();
            window.removeEventListener('keydown',shortcut,true);
            window.removeEventListener('develop-history',nativeHistory);};
    });

    function save(){
        edits.record($state.snapshot(recipe),gesture);updateButtons();persist();
    }
    function persist(){
        if(!canSave)return;
        try{localStorage.setItem(key,JSON.stringify(recipe));knownStorage=storageSnapshot();saved='Saved locally';}
        catch{saved='Local storage full · edits unsaved';}
    }
    function reset(){showPicker(false);filmError='';sampling=false;const reload=recipe.film!=='off';picking=false;tool=null;line=null;canSave=true;const protect=recipe.libRawHighlights;recipe=fresh();if(protect!==undefined)recipe.libRawHighlights=protect;before=false;message='';save();if(reload)void load(route,false);}
    function protectHighlights(enabled:boolean) {
        if(busy||effective!=='compat'||recipe.film!=='off')return;
        recipe.libRawHighlights=enabled;
        before=false;save();
        void load(route,false);
    }
    async function decode(target:Route){
        let blob:Blob,label='',control=false;
        if(target==='compat'){
            if(recipe.libRawHighlights) {
                const bytes=await invoke<ArrayBuffer>('develop_source',{imageId:id,route:'libraw-highlights',lens:false});
                const high=await decodePreview(bytes,true);
                return {c:high.image,label:'LibRaw · highlights protected · lens fixed',control,high};
            }
            const raw=parseRafSensorPreview(await getRafSensorPreview(id));
            blob=raw.image;label='LibRaw · sensor preview · lens fixed';
        }else{
            const bytes=new Uint8Array(await invoke<ArrayBuffer>('develop_source',{imageId:id,route:target,lens}));
            if(target==='apple'){
                control=bytes[0]===1;
                label='Apple Core Image · lens '+(control?(bytes[1]?'on':'off'):'unavailable');
                blob=new Blob([bytes.subarray(2)],{type:'image/png'});
            }else{
                const mode=target==='camera'?cameraFilm(bytes):'';
                label=target==='camera'?'Fuji · embedded camera JPEG · baked'+(mode?' · '+mode:''):'Original JPEG';
                blob=new Blob([bytes],{type:'image/jpeg'});
            }
        }
        const url=URL.createObjectURL(blob);
        try{
            const img=new Image();img.src=url;await img.decode();
            const scale=Math.min(1,2048/Math.max(img.naturalWidth,img.naturalHeight));
            const c=document.createElement('canvas');
            c.width=Math.max(1,Math.floor(img.naturalWidth*scale));c.height=Math.max(1,Math.floor(img.naturalHeight*scale));
            const ctx=c.getContext('2d',{willReadFrequently:true})!;
            ctx.imageSmoothingQuality='high';ctx.drawImage(img,0,0,c.width,c.height);
            img.src='';
            return {c,label,control,high:undefined};
        }finally{URL.revokeObjectURL(url);}
    }
    async function load(next:Route,remember=true,prepared?:ArrayBuffer){
        const ticket=++token; tool=null;line=null;
        filmError='';pendingFilm=null;
        route=next;scan=null;highlights=undefined;guard='';ready=false;busy=true;base=null;actual='';warning='';message='';supported=false;
        if(remember&&raf&&next!=='camera'){
            try{localStorage.setItem(preference,JSON.stringify({route:next,lens}));}catch{saved='Renderer preference unsaved';}
        }
        if(raf&&recipe.film!=='off'){
            try{
                const packet=prepared??await invoke<ArrayBuffer>('develop_source',{imageId:id,route:'linear',lens});
                if(token!==ticket)return;
                installLinear(packet,recipe.film);
            }catch(e){if(token===ticket)warning='No linear RAW · '+String(e);}
            finally{if(token===ticket)busy=false;}
            return;
        }
        for(const target of (next==='apple'?['apple','compat'] as Route[]:[next])){
            try{
                const {c,label,control,high}=await decode(target);
                if(token!==ticket)return;
                effective=target;highlights=high;
                if(target==='camera'||(target==='jpeg'&&format==='tif'))format='png';
                base=c;actual=label;supported=control;busy=false;return;
            }catch(e){
                if(token!==ticket)return;
                warning+=String(e)+(target==='apple'?' · Fallback to LibRaw. ':'');
            }
        }
        busy=false;
    }
    $effect(()=>{
        const c=frame,r=recipe,original=before,look=lut;
        if(!c)return;
        const {x,y,w,h}=picking||tool==='trim'?{x:0,y:0,w:c.width,h:c.height}:cropPixels(c.width,c.height,r);
        // Keep framing and CSS dimensions fixed during a gesture. A full-size
        // preview always replaces the draft on release, blur or cancellation.
        const quick=scrubbing&&!delivery&&!tool&&!original&&!picking&&Math.max(w,h)>800;
        let px:ImageData;
        if(quick){
            const k=800/Math.max(w,h);
            scratch??=document.createElement('canvas');
            scratch.width=Math.max(1,Math.round(w*k));scratch.height=Math.max(1,Math.round(h*k));
            const ctx=scratch.getContext('2d',{willReadFrequently:true})!;
            ctx.drawImage(c,x,y,w,h,0,0,scratch.width,scratch.height);
            px=ctx.getImageData(0,0,scratch.width,scratch.height);
        }else px=c.getContext('2d')!.getImageData(x,y,w,h);
        if(!original&&!picking){
            const snapshot=$state.snapshot(r);
            grade(px.data,highlights?afterExposure(snapshot):snapshot,look,allowLook);
            vignette(px.data,px.width,px.height,snapshot.adjust);
        }
        if(!delivery&&tool!=='trim'&&!quick)histogram=levels(px.data);
        if(!untrack(()=>ready)||canvas.width!==w||canvas.height!==h){canvas.width=w;canvas.height=h}
        if(quick&&scratch){
            scratch.getContext('2d')!.putImageData(px,0,0);
            canvas.getContext('2d')!.drawImage(scratch,0,0,w,h);
        }else canvas.getContext('2d')!.putImageData(px,0,0);
        if(untrack(()=>showingLoupe)){
            showingLoupe=false;
            loupe.width=loupe.height=1;
        }
        if(untrack(()=>renderedSize.width!==w||renderedSize.height!==h))renderedSize={width:w,height:h};
        dims=w+' × '+h;hasImage=true;ready=true;untrack(layout);
    });
    function showPicker(open:boolean){
        ++cubeRequest;
        importing=open;
        cubeError='';
        message='';
    }
    function clearCustomLut(){
        showPicker(false);
        recipe.lut='';recipe.label='';recipe.amount=100;
        before=false;
        save();
    }
    function mixLut(value:number){
        recipe.amount=value;
        before=false;
        save();
    }
    async function openCube(el:HTMLInputElement){
        const file=el.files?.[0];el.value='';
        if(!file)return;
        const request=++cubeRequest;
        cubeError='';
        try{
            if(!/\.cube$/i.test(file.name)||file.size>2_000_000)throw Error('Choose a .cube file up to 2 MB');
            const text=await file.text();
            if(request!==cubeRequest||!importing||!el.isConnected)return;
            if(/f[-_ ]?log/i.test(file.name)||/^\s*TITLE.*f[-_ ]?log/im.test(text))throw Error('F-Log needs a matching video input. Use an sRGB photo LUT.');
            parseCube(text);
            delete recipe.fujiLut;delete recipe.asShot;
            recipe.amount=100;recipe.lut=text;recipe.label=file.name;
            showPicker(false);
            before=false;
            save();
        }catch(e){
            if(request===cubeRequest&&importing&&el.isConnected)
                cubeError=e instanceof Error?e.message:String(e);
        }
    }
    import { workflowOwner, versionToken, type DevelopRequest } from '$lib/workflow-mcp';
    import { tick } from 'svelte';
    const version=versionToken();
    const storageSnapshot=()=>localStorage.getItem(key);
    let knownStorage:string|null=null;
    function inspectEdit(){
        const serialized=JSON.stringify(recipe);
        return {image_id:id,recipe:serialized,renderer:effective,lens,warning,
            ready:ready&&!busy&&!exporting&&!editingLocal&&!tool&&!scrubbing&&!picking&&!before&&!localError&&canSave,
            revision:version(JSON.stringify([id,serialized,effective,lens,knownStorage]))};
    }
    workflowOwner(({develop:p})=>p && p.action!=='open' && p.image_id===id ? ()=>handleEdit(p) : undefined);
    async function handleEdit(p:DevelopRequest){
        const current=inspectEdit();
        if(p.action==='state')return current;
        if(!p.confirm||!current.ready||p.revision!==current.revision||storageSnapshot()!==knownStorage)
            throw Error('Develop is busy, changed, or unconfirmed. Read state again');
        if(p.action==='apply'){
            if(!p.recipe||p.name!=null||p.format!=null)throw Error('Supply only a complete recipe and optional RAW renderer');
            const next=restore(p.recipe);
            if(next.film==='colour'&&!next.mask)throw Error('Sample the film mask before applying');
            if(!raf && (p.renderer!=null||next.film!=='off'||next.libRawHighlights||next.fujiLut||next.look!=='off'))
                throw Error('RAW source required');
            if(p.renderer!=null && p.renderer!=='apple' && p.renderer!=='compat')throw Error('Unknown renderer');
            if(next.film!=='off' && p.renderer==='compat')throw Error('Film needs the linear Apple renderer');
            const renderer:Route=next.film!=='off'?'apple':p.renderer??route;
            if(renderer==='camera')throw Error('Select a RAW renderer first');
            const reload=renderer!==route||next.film!==recipe.film||!same(next.mask,recipe.mask)
                || (renderer==='compat' && !!next.libRawHighlights!==!!recipe.libRawHighlights);
            // Never replace a usable edit with film the current Mac cannot decode.
            let prepared:ArrayBuffer|undefined;
            if(reload && next.film!=='off'){
                const ticket=token;
                prepared=await invoke<ArrayBuffer>('develop_source',{imageId:id,route:'linear',lens});
                linearPacket(prepared);
                const latest=inspectEdit();
                if(ticket!==token||!modal?.open||!latest.ready||latest.revision!==current.revision||storageSnapshot()!==knownStorage)
                    throw Error('Develop changed during RAW decoding. Read state again');
            }
            // Store before publishing. Failed writes leave the active editor intact.
            const serialized=JSON.stringify(next);
            localStorage.setItem(key,serialized);
            knownStorage=serialized;
            recipe=next;sampling=false;message='';saved='Saved locally';
            edits.record($state.snapshot(recipe),undefined);updateButtons();
            if(reload)await load(renderer,false,prepared);
            await tick();
            return {...inspectEdit(),applied:true};
        }
        if(p.action!=='export'||p.recipe!=null||p.renderer!=null||!p.name||!/^[-_a-zA-Z0-9][-_a-zA-Z0-9 ]{0,99}$/.test(p.name)
            || (p.format!=='jpg'&&p.format!=='tif')||effective==='camera'||(p.format==='tif'&&effective==='jpeg'))
            throw Error('Use jpg or RAW-source tif with a new simple basename');
        exporting=true;
        try{
            const job=masterJob(recipe,{route:effective,lens,highlights:!!highlights,format:p.format,quality:94,target:null,fill:false,position:[50,50],upscale:false,print:false});
            const path=await invoke<string>('develop_master',{imageId:id,name:p.name,folder:null,destination:'Downloads',job});
            if(!path)throw Error('Export unavailable');
            message='Saved '+path;
            const separator=path.lastIndexOf(' · ');
            if(separator<1)throw Error('Check Downloads before retrying. Unknown export receipt');
            return {image_id:id,path:path.slice(0,separator),dimensions:path.slice(separator+3),format:p.format,revision:current.revision};
        } finally {exporting=false}
    }
    async function write(){
        if(scrubbing||!ready||before||busy||exporting||picking||output.error||invalid||localError)return;
        exporting=true;message='';
        try{
            if(format!=='png'){
                if(format!=='jpg'&&format!=='tif')throw Error('Invalid format.');
                const job=masterJob(recipe,{route:effective,lens,highlights:!!highlights,format,quality,
                    target,fill,position:[posX,posY],upscale,print:paper});
                const result=await invoke<string>('develop_master',{imageId:id,name:output.file,folder:output.folder,destination,job});
                if(!result)throw Error('Export unavailable');
                message='Saved '+result;return;
            }
            const png=canvas.toDataURL('image/png').split(',')[1];
            const path=await invoke<string>('develop_export',{name:output.file,folder:output.folder,png});
            if(!path)throw Error('Export unavailable');
            message='Saved '+path;
        }catch(e){message=String(e);}
        finally{exporting=false;requestAnimationFrame(()=>modal?.querySelector('[role=status]')?.scrollIntoView({block:"nearest"}));}
    }
</script>

{#snippet historyButtons()}
            <button class="round" aria-label="Undo" title="Undo · ⌘Z" disabled={!canUndo||busy||exporting} onclick={()=>step()}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 8h8a5 5 0 0 1 0 10H9M8 3 3 8l5 5"/></svg>
            </button>
            <button class="round" aria-label="Redo" title="Redo · ⇧⌘Z" disabled={!canRedo||busy||exporting} onclick={()=>step(true)}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M16 8H8a5 5 0 0 0 0 10h3M12 3l5 5-5 5"/></svg>
            </button>
{/snippet}
<svelte:window onkeydown={keys} oncontextmenu={surfaceMenu} onmouseup={surfaceMenu} onresize={()=>{line=null;resetInspectionGestures()}} onpointerdowncapture={startGesture} onpointerup={finishGesture} onpointercancel={finishGesture} onblur={()=>{line=null;finishGesture();resetInspectionGestures()}}/>
<dialog bind:this={modal} data-develop aria-label="Develop" oncancel={e=>{e.preventDefault();if(editingLocal)return;if(tool==='trim')finishCrop(false);else if(!exporting)close();}}>
    <header role="toolbar" tabindex="-1" aria-label="Develop tools" data-tauri-drag-region class:shipping={delivery} onmouseup={releaseHeader} oncontextmenu={headerMenu}>
        {#if delivery}
            <button class="back" disabled={exporting} onclick={()=>showDelivery(false)}>
                <svg viewBox="0 0 20 20" aria-hidden="true"><path d="m12 4-6 6 6 6"/></svg>Back to edits
            </button>
            <span>{filename}</span>
            {@render historyButtons()}
            <button class="done" disabled={exporting} onclick={close}>Done</button>
        {:else}
        {#if tool==='trim'}
            <strong>Develop</strong>
        {:else}
            <button class="edit-actions" popovertarget="develop-actions" aria-label="Develop actions" title="Develop actions">
                Develop<svg viewBox="0 0 12 12" aria-hidden="true"><path d="m2 4 4 4 4-4"/></svg>
            </button>
            <div popover="auto" id="develop-actions" role="group" aria-label="Photo actions" bind:this={actions}
                onbeforetoggle={e=>{
                    if(e.newState==='closed'){
                        e.currentTarget.style.removeProperty('left');
                        e.currentTarget.style.removeProperty('top');
                    }
                }}>
                <button disabled={deciding} onclick={()=>photoAction(()=>savePhotoDecision(id,'accept',{advanceLoupe:false}))}>Accept</button>
                <button disabled={deciding} onclick={()=>photoAction(()=>savePhotoDecision(id,'reject',{advanceLoupe:false}))}>Reject</button>
                <div class="photo-rating" role="group" aria-label="Rating">
                    {#each [0,1,2,3,4,5] as stars}
                        <button disabled={deciding} aria-label={stars ? 'Rate '+stars+' stars' : 'Clear rating'} onclick={()=>photoAction(()=>saveRating(id,stars,$activeSession?.id??null))}>{stars||'×'}</button>
                    {/each}
                </div>
                <button disabled={busy||!ready||!canSave} title="Copy colour and tone, excluding crop and retouch" onclick={()=>transferTone(false)}>Copy adjustments</button>
                <button disabled={busy||!ready||!canSave||!pasteReady} onclick={()=>transferTone(true)}>Paste adjustments</button>
                <button disabled={deciding} onclick={()=>photoAction(revealPhoto)}>Reveal in Finder</button>
                <button disabled={!ready||busy||picking} onclick={()=>{actions?.hidePopover();showDelivery(true)}}>Export…</button>
                <button disabled={busy||exporting} onclick={()=>{actions?.hidePopover();reset()}}>Reset edits</button>
            </div>
        {/if}
        <span title={filename}>{filename}</span><small>{saved}</small>
        {@render historyButtons()}
        {#if tool==='trim'}
            <button onclick={()=>finishCrop(false)}>Cancel</button>
            <button class="primary" onclick={()=>finishCrop(true)}>Apply crop</button>
        {:else}
        <button class="compare" aria-pressed={before} title="Compare without colour and tone edits, keeping the current framing" disabled={!ready||picking} class:active={before} onclick={()=>before=!before}>{before?'Show edits':'Before'}</button>
        <button class="primary" disabled={!ready||busy||picking} onclick={()=>showDelivery(true)}>Export…</button>
        {/if}{#if tool!=='trim'}<button disabled={exporting} onclick={close}>Done</button>{/if}
        {/if}
    </header>
    <main class:cropping={tool==='trim'}>
        <section>
            {#if !delivery&&!picking}
            <div class="photo-tools" role="group" aria-label="Framing">
                {#if tool==='trim'}
                <button title="Draw horizon (H)" aria-keyshortcuts="h" aria-pressed={leveling} class:active={leveling} onclick={()=>setGuide(!leveling)}>
                    <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M1 14h18M2 10l16-6M5 9v2M14 6v2"/></svg>Straighten</button>
                <label class="degrees"><input type="number" min="-45" max="45" step="0.01" value={draftAngle} aria-label="Angle" onchange={e=>{angle(e.currentTarget.valueAsNumber);e.currentTarget.value=String(draftAngle)}}/>°</label>
                <label class="aspect">Aspect
                    <select aria-label="Crop aspect" onchange={e=>{aspectCrop(+e.currentTarget.value);setGuide(false)}}
                        value={aspectLock}>
                        <option value={0}>Freeform</option><option value={-1}>Original</option>
                        {#each cropRatios as a}
                            <option value={a[0]/a[1]}>{a[0]}:{a[1]}</option>
                        {/each}
                        {#if aspectLock>0 && !cropRatios.some(([w,h])=>w/h===aspectLock)}
                            <option value={aspectLock}>{+aspectLock.toFixed(4)}:1</option>
                        {/if}
                    </select>
                </label>
                    <button onclick={()=>{aspectLock=0;changeCrop([0,0,0,0],true)}}>Reset frame</button>
                {:else}
                    <button disabled={!ready||busy} onclick={()=>startCrop()} title="Crop (C) or draw a horizon (H)" aria-keyshortcuts="c">
                        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M5 1v14h14M1 5h14v14"/></svg>Crop &amp; straighten</button>
                    <button disabled={!ready||busy||exporting} onclick={()=>{sampling=false;before=false;finishGesture();editingLocal=true}}
                        title="Paint an exposure mask or heal a spot">
                        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7 12 16 2q2-1 2 1L10 14M10 14c-1 4-5 4-8 3 3-1 1-6 6-5Z"/></svg>Retouch{hasWork(recipe.retouch)?' · Edited':''}
                    </button>
                    {#each [-1,1] as dir}
                        {@const label=dir===-1?'Rotate left':'Rotate right'}
                        <button class="turn" aria-label={label} title={label+' 90°'} disabled={!ready||busy} onclick={()=>rotate(dir)}>
                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                <g transform={dir===1?'translate(24 0) scale(-1 1)':undefined}>
                                    <rect x="3" y="10" width="13" height="11" rx="1.5"/>
                                    <path d="M21 15V11a6 6 0 0 0-6-6H8m3-3L8 5l3 3"/>
                                </g>
                            </svg>
                            90°
                        </button>
                    {/each}
                    <button class="auto-turn" title="Check one portrait on this Mac and rotate if clear. Undo with ⌘Z."
                        aria-label="Auto rotate portrait" aria-busy={checkingTurn}
                        disabled={checkingTurn||!ready||busy||exporting||before||sampling||!canSave||!!localError}
                        onclick={autoRotate}><span aria-live="polite">{checkingTurn?'Checking…':turnNote||'Auto rotate'}</span></button>
                    {#if inspectionMode}
                        <div class="develop-zoom" role="group" aria-label="Preview zoom">
                            <button aria-pressed={atFit} aria-keyshortcuts="0" title="Fit preview (0)"
                                disabled={!inspectionInteractive||!zoomGeometry} onclick={fitInspection}>Fit</button>
                            <button aria-pressed={!atFit&&!!zoomGeometry&&Math.abs(zoomGeometry.scale-1)<.00001}
                                aria-label="100% preview" aria-keyshortcuts="z"
                                title="100% of rendered preview · not original sensor pixels · Z toggles Fit"
                                disabled={!inspectionInteractive||!zoomGeometry} onclick={()=>scaleInspection(1)}>100%</button>
                            <button aria-label="Zoom out" aria-keyshortcuts="-" disabled={!inspectionInteractive||atFit}
                                onclick={()=>stepInspection(-1)}>−</button>
                            <output aria-label="Preview magnification"
                                title="Pinch or ⌘/Ctrl-scroll to zoom · two-finger scroll or drag to pan">{zoomReadout}</output>
                            <button aria-label="Zoom in" aria-keyshortcuts="+"
                                disabled={!inspectionInteractive||!zoomGeometry||zoomGeometry.scale>=4}
                                onclick={()=>stepInspection(1)}>+</button>
                        </div>
                    {/if}
                {/if}
            </div>
            {/if}
            <div class="stage" class:inspecting={inspectionMode} role="group" aria-label="Develop photo" aria-busy={busy}
                bind:this={photoSurface}
                style:--photo-width={tool==='trim'&&frame?frame.width+'px':null}
                style:--photo-ratio={tool==='trim'&&frame?frame.width/frame.height:null}>
                <div class="inspection-bounds" aria-hidden="true" bind:this={inspectionBounds}
                    bind:clientWidth={viewportWidth} bind:clientHeight={viewportHeight}></div>
                <canvas bind:this={loupe} style:grid-area="1/1" hidden={!showingLoupe} aria-hidden="true"></canvas>
                <canvas bind:clientWidth={viewW} bind:clientHeight={viewH} style:grid-area="1/1" bind:this={canvas} tabindex="-1" class:aim={leveling||picking||sampling}
                    class:inspectable={inspectionInteractive} class:zoomed={inspectionInteractive&&!!zoomGeometry?.canPan}
                    class:panning={!!zoomDrag}
                    style:width={zoomGeometry?zoomGeometry.fitSize.width+'px':null}
                    style:height={zoomGeometry?zoomGeometry.fitSize.height+'px':null}
                    style:transform={zoomGeometry?`translate(${zoomGeometry.pan.x}px,${zoomGeometry.pan.y}px) scale(${zoomGeometry.multiplier})`:null}
                    ondblclick={inspectDoubleClick} onpointerdown={pointer} onpointermove={pointer} onpointerup={pointer} onpointercancel={pointer} onlostpointercapture={pointer} hidden={showingLoupe||!hasImage||(delivery&&!!target&&!invalid)} aria-label="Edited preview"></canvas>
                {#if tool==='trim'}
                    <CropFrame {leveling} {viewW} {viewH} crop={draft} {ratio} change={changeCrop} commit={()=>finishCrop(true)}/>
                {/if}
                {#if delivery&&target&&!invalid}
                    <canvas class="delivery" bind:this={preview} aria-label="Output framing"></canvas>
                {/if}
                {#if !ready||busy}
                    <div class="render-notice" style:margin-top={hasImage?Math.max(0,viewH-80)+'px':'0'} role="status">
                        {#if busy}Rendering…
                        {:else}{hasImage?'Render failed · Previous preview':'Source unavailable'}
                            <button onclick={()=>load(route,false)}>Retry</button>
                        {/if}
                    </div>
                {/if}
            </div>
            {#if line}
                <svg class="guide" aria-hidden="true">
                        <line x1={line.x} y1={line.y} x2={line.u} y2={line.v} stroke="#101010" stroke-width="4"/>
                        <line x1={line.x} y1={line.y} x2={line.u} y2={line.v} stroke="#ffcf77" stroke-width="2"/>
                </svg>
            {/if}
            <footer>
            {#if tool==='trim'}
                {#if guideDelta!==null}
                    Correction {Math.min(45-draftAngle,Math.max(-45-draftAngle,guideDelta)).toFixed(2)}° · Release to return to the frame
                {:else}
                    {message||(leveling?'Draw along a horizon or vertical · C to adjust crop':draft.every(v=>v===0)?'Drag to crop · H to straighten':'Drag to move · H to straighten · Return to apply')}
                {/if}
            {:else if delivery}
                {#if target&&!invalid}
                    {target[0]} × {target[1]} px · {aspect(...target)} · {fill?'Fill and crop':'Fit with white padding'}
                {:else if format==='png'}Preview · {dims} px
                {:else if !target}Full resolution after crop{:else}Check the output dimensions{/if}
            {:else if !ready}
                {localError || (busy&&hasImage?'Showing previous preview':warning)}
            {:else}
            {recipe.film==='off'?'':recipe.film==='colour'?'Colour negative · ':'B&W negative · '}{picking?'Click unexposed film · ':''}{sampling?message||'Pick a neutral midtone':actual} {ready?' · Preview '+dims:''} {before?' · tonal and colour edits bypassed':''}{/if}</footer>
        </section>
        {#if tool!=='trim'}
        <aside class:shipping={delivery}>
            <div hidden={delivery}>
            {#if warning}<p class="warning renderer-warning">{warning}</p>{/if}
            <ToneTools bind:recipe {histogram} armed={sampling} commit={()=>{before=false;save()}}
                pick={()=>{sampling=!sampling;before=false;message=''}} {raf} {allowLook} {busy}
                clearLook={()=>chooseLook('off')} clearFilm={()=>filmMode('off')}
                clearLut={clearCustomLut}>
                {#snippet lookPanel()}
                    <!-- WebKit otherwise remembers the selection from before an undo
                         and can suppress change when that same item is picked again. -->
                    {#key recipe}
                        <select aria-label="Fuji look" value={linked?'shot':mono?mono[1]+'-v1':selected} disabled={busy} onchange={e=>chooseLook(e.currentTarget.value)}>
                            <option value="shot" disabled={!shot||!!recipe.lut}>As Shot · {shot?cameraName:'Unavailable'}</option>
                            <option value="off">Off · renderer default</option>
                            {#each filmGroups as [group,items]}
                                <optgroup label={group}>
                                    {#each items as [key,title]}
                                        <option value={key} disabled={!!recipe.lut&&isFujiLut(key)}>{title}</option>
                                    {/each}
                                </optgroup>
                            {/each}
                            <optgroup label="Additional looks" disabled={!!recipe.lut}>
                                {#each fujiLuts.filter(p=>p.id==='slide-v1'||p.id==='portrait-v1') as preset}
                                    <option value={preset.id}>{preset.name}</option>
                                {/each}
                            </optgroup>
                        </select>
                        {#if mono}
                            <label>Filter<select aria-label="Monochrome filter" disabled={busy} value={mono[2]??''}
                                onchange={e=>chooseLook(mono![1]+(e.currentTarget.value?'-'+e.currentTarget.value:'')+'-v1')}>
                                {#each filters as [suffix,title]}<option value={suffix}>{title}</option>{/each}
                            </select></label>
                        {/if}
                        {#if recipe.lut}<p>Remove the custom LUT to unlock all looks</p>{/if}
                    {/key}
                    {#if recipe.fujiLut}
                        <label>Mix<input aria-label="Fuji LUT mix" class="develop-range" type="range" min="0" max="100" aria-valuetext={recipe.amount+'%'} value={recipe.amount} oninput={e=>mixLut(e.currentTarget.valueAsNumber)}/>{recipe.amount}</label>
                    {/if}
                {/snippet}
                {#snippet rawPanel()}
                <select aria-label="RAW renderer" value={recipe.film==='off'?route:'apple'} onchange={e=>load(e.currentTarget.value as Route)} disabled={busy||recipe.film!=='off'}>
                    <option value="apple">Apple Core Image</option><option value="compat">Compatibility · LibRaw</option>
                    <option value="camera">Fuji · camera JPEG</option>
                </select>
                {#if effective==='compat' && recipe.film==='off'}
                    <label class="lens"><input type="checkbox" checked={!!recipe.libRawHighlights}
                        disabled={busy} onchange={e=>protectHighlights(e.currentTarget.checked)}/>Protect highlights</label>
                {/if}
                {#if (route==='apple'||recipe.film!=='off') && supported}
                    <label class="lens"><input type="checkbox" checked={lens} disabled={busy} onchange={e=>{lens=e.currentTarget.checked;void load(route,recipe.film==='off');}}/>Lens correction</label>
                {/if}
                {/snippet}
                {#snippet filmPanel()}
                <select aria-label="Film mode" value={pendingFilm??recipe.film} disabled={busy} onchange={e=>void filmMode(e.currentTarget.value as Film)}>
                    <option value="off">Off</option><option value="mono">B&amp;W negative</option><option value="colour">Colour negative</option>
                </select>
                {#if filmError}<p class="warning" role="alert">{filmError}</p>{/if}
                {#if recipe.film!=='off'}
                    <p>Apple linear · 1024 px · approximate inversion. {guard}</p>
                    {#if recipe.film==='colour'&&scan}
                        <button onclick={()=>{picking=true;tool=null;before=false;message='';if(scan)base=renderScan(scan);}}>Pick film base</button>
                        <p>{picking?'Click a clean unexposed border.':recipe.mask?.map(v=>v.toFixed(3)).join(' / ')}</p>
                        {#if picking&&recipe.mask}<button onclick={()=>{picking=false;if(scan)base=renderScan(scan);}}>Cancel pick</button>{/if}
                        {#if picking&&message}<p class="warning">{message}</p>{/if}
                    {/if}
                {/if}
                {/snippet}
                {#snippet lutPanel()}
            <div class="lut-tools">
                {#if recipe.lut}
                    <h3><span>{recipe.label}</span></h3>
                    <label>Mix<input aria-label="Mix" class="develop-range" type="range" aria-valuetext={recipe.amount+'%'} value={recipe.amount} oninput={e=>mixLut(e.currentTarget.valueAsNumber)}/>{recipe.amount}</label>
                {/if}
                <button class="link" aria-expanded={importing} onclick={()=>showPicker(!importing)}>
                    {importing?'Cancel':recipe.fujiLut?'Replace Fuji look with LUT…':recipe.lut?'Replace LUT…':'Import LUT…'}
                </button>
                {#if importing}
                    <input type="file" accept=".cube" aria-label="Load LUT" title="Display sRGB · .cube" onchange={e=>openCube(e.currentTarget)}/>
                    {#if cubeError}<p class="warning" role="alert">{cubeError}</p>{/if}
                {/if}
            </div>
                {/snippet}
            </ToneTools>
            {#if message&&!picking&&!delivery}<p role="status">{message}</p>{/if}
            </div>
            {#if delivery}
            <fieldset disabled={exporting} class="settings">
                <h3>Export a copy</h3>
                <label class="field">Format
                    <select aria-label="Format" value={format} onchange={e=>{format=e.currentTarget.value;updateButtons();message='';}}>
                        <option value="jpg" disabled={effective==='camera'}>JPEG</option>
                        <option value="tif" disabled={effective==='camera'||effective==='jpeg'}>TIFF · 16-bit</option>
                        <option value="png">Preview PNG</option>
                    </select>
                </label>
                {#if format==='png'}
                    <p>8-bit preview · up to 2048 px</p>
                    {#if effective==='camera'}<p>Choose a RAW renderer for full resolution.</p>{/if}
                {:else}
                    {#if format==='jpg'}
                        <label class="slider">Quality<input aria-label="JPEG quality" class="develop-range" type="range" min="1" max="100" value={quality} oninput={e=>{quality=+e.currentTarget.value;outputEdit()}}/>{quality}</label>
                    {/if}
                    <p>{format==='jpg'?'8-bit JPEG':'Uncompressed RGB'} · embedded sRGB</p>
                    {#if effective==='compat'&&!highlights}<p>LibRaw tone may differ from preview.</p>{/if}
                    <div class="divider"></div>
                    {#key preset}
                    <label class="field">Size
                        <select aria-label="Size" value={preset} onchange={e=>choose(e.currentTarget.value)}>
                            <option value="original">Original crop</option>
                            <option value="custom">Custom pixels</option>
                            {#each ['Instagram','Pages','Print'] as category}
                                <optgroup label={category}>
                                    {#each sizes.filter(s=>s.group===category) as item}
                                        <option value={item.title}>{item.title}</option>
                                    {/each}
                                </optgroup>
                            {/each}
                        </select>
                    </label>
                    {/key}
                    {#if preset==='custom'}
                        <div class="nodes"><input type="number" aria-label="Width px" min="1" max="30000" value={customW} onchange={e=>{customW=+e.currentTarget.value;outputEdit()}}/> × <input type="number" aria-label="Height px" min="1" max="30000" value={customH} onchange={e=>{customH=+e.currentTarget.value;outputEdit()}}/></div>
                    {/if}
                    {#if paper}<label class="lens"><input type="checkbox" checked={landscape} onchange={e=>{landscape=e.currentTarget.checked;outputEdit()}}/> Landscape · 300 ppi</label>{/if}
                    {#if target}
                        {#if invalid}<p class="warning">Enter whole pixels up to 30,000 per side and 150 MP</p>
                        {:else}
                            <div class="tabs placement">
                                <button aria-pressed={!fill} class:active={!fill} onclick={()=>{fill=false;outputEdit()}}>Fit · white padding</button>
                                <button aria-pressed={fill} class:active={fill} onclick={()=>{fill=true;outputEdit()}}>Fill · crop</button>
                            </div>
                            {#if placement==='horizontal'}
                                <label class="slider">Left ↔<input class="develop-range" type="range" aria-label="Horizontal placement" aria-valuetext={posX+'%'} value={posX} oninput={e=>{posX=+e.currentTarget.value;outputEdit()}}/>{posX}</label>
                            {:else if placement==='vertical'}
                                <label class="slider">Top ↕<input class="develop-range" type="range" aria-label="Vertical placement" aria-valuetext={posY+'%'} value={posY} oninput={e=>{posY=+e.currentTarget.value;outputEdit()}}/>{posY}</label>
                            {/if}
                            <label class="lens"><input type="checkbox" checked={upscale} onchange={e=>{upscale=e.currentTarget.checked;outputEdit()}}/> Allow enlargement</label>
                        {/if}
                    {/if}
                {/if}
                <div class="divider"></div>
                <label class="field">Save to
                    <select aria-label="Destination" disabled={format==='png'} value={format==='png'?'Downloads':destination} onchange={e=>{destination=e.currentTarget.value;message='';}}>
                        {#each ['Downloads','Pictures','Desktop'] as dir}<option>{dir}</option>{/each}
                    </select>
                </label>
                <label class="field">Naming
                    <select aria-label="Naming preset" value={pattern.title} onchange={e=>{
                        const choice=patterns.find(p=>p.title===e.currentTarget.value);
                        if(choice)pattern={...choice};
                        editingName=!choice;message='';
                    }}>
                        {#each patterns as item}<option>{item.title}</option>{/each}
                        <option value="">Custom…</option>
                    </select>
                </label>
                {#if needsJob}<label class="field">Job<input type="text" bind:value={jobName} maxlength="100" oninput={()=>message=''}/></label>{/if}
                <button class="link" aria-expanded={editingName} onclick={()=>{editingName=!editingName;message=''}}>{editingName?'Hide naming options':'Edit name and folder…'}</button>
                {#if editingName}
                    <label class="field">Name<input type="text" aria-label="Copy name" bind:value={pattern.file} oninput={()=>{pattern.title='';message=''}} maxlength="160"/></label>
                    <label class="field">Folder<input type="text" aria-label="Subfolder" placeholder="None" bind:value={pattern.folder} oninput={()=>{pattern.title='';message=''}} maxlength="160"/></label>
                    <p class="tokens">{'{image}  {date}  {job}  {size}  {format}'}</p>
                    <div class="nodes"><input type="text" aria-label="Preset name" placeholder="New preset name" bind:value={presetName} maxlength="48"/>
                        <button disabled={!presetName.trim()||!!output.error} onclick={saveNaming}>Save</button>
                    </div>
                    {#if custom.some(p=>p.title===pattern.title)}
                        <button class="link" onclick={()=>{if(storeNaming(custom.filter(p=>p.title!==pattern.title)))pattern.title=''}}>Remove preset</button>
                    {/if}
                {/if}
            </fieldset>
            <div class="commit">
                {#if !message}
                    <p class:warning={!!output.error} aria-live="polite" title="Existing files won’t be overwritten">{output.error||[format==='png'?'Downloads':destination,output.folder,output.file+'.'+format].filter(Boolean).join(' / ')}</p>
                {/if}
                <p role="status" class:success={message.startsWith('Saved ')}>{message}</p>
                <button class="export" disabled={!ready||before||busy||picking||exporting||!!output.error||invalid||!!localError} onclick={write}>
                    <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M10 13V2m-4 4 4-4 4 4M3 11v6h14v-6"/></svg>
                    {exporting?'Saving…':format==='png'?'Export PNG copy':format==='jpg'?'Export JPEG copy':'Export TIFF copy'}
                </button>
            </div>
            {/if}
        </aside>
        {/if}
    </main>
    {#if editingLocal}
        <RetouchEditor label={filename} initial={{work:recipe.retouch??emptyWork(),cuts:[]}}
            paint={paintLocal} commit={applyRetouch} dismiss={()=>editingLocal=false}/>
    {/if}
</dialog>
<style>
 dialog{background:#17191b;color:#eee;border:0;border-radius:0;padding:0;margin:0;inset:0;width:100vw;height:100vh;max-width:none;max-height:none;font:13px -apple-system,BlinkMacSystemFont,system-ui;overflow:hidden}
 dialog::backdrop{background:#000b} header,footer,h3,.tabs,.nodes,label{display:flex;align-items:center;gap:7px}
 header{height:56px;padding:0 18px;border-bottom:1px solid #373839}header span{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}small{margin-left:auto;color:#bbc1c7}strong{font-size:16px;margin-right:15px}
 main{display:grid;grid-template-columns:minmax(0,1fr) 306px;height:calc(100% - 57px)}
 section{display:flex;flex-direction:column;background:#0d0e0f;min-height:0}
 .stage{flex:1;min-height:0;display:grid;place-items:center;grid-template:100%/100%;padding:16px;container-type:size}
 .stage.inspecting{overflow:hidden;overscroll-behavior:contain;touch-action:none}
 .inspection-bounds{grid-area:1/1;width:100%;height:100%;pointer-events:none;visibility:hidden}
 .stage canvas.inspectable{cursor:zoom-in;touch-action:none}
 .stage canvas.zoomed{cursor:grab}
 .stage canvas.panning{cursor:grabbing}
 .develop-zoom{display:flex;align-items:center;gap:3px;white-space:nowrap;flex:none;padding-inline-start:5px;border-inline-start:1px solid var(--border)}
 .develop-zoom output{min-width:76px;text-align:center;color:var(--text-caption);font-size:12px;font-variant-numeric:tabular-nums}
 .photo-tools .develop-zoom button{padding-inline:7px;justify-content:center;min-width:28px}
 .guide{position:fixed;inset:0;width:100vw;height:100vh;z-index:2;pointer-events:none}
 .aim{cursor:crosshair;touch-action:none;outline:1px solid #ebc383}
 .aspect{grid-template-columns:55px 1fr}
 main.cropping{grid-template-columns:minmax(0,1fr)}
 section{min-width:0}
 .photo-tools{display:flex;align-items:center;justify-content:center;flex-wrap:wrap;gap:6px;padding:8px 6px 0}
 .photo-tools button{display:inline-flex;align-items:center;gap:6px;height:30px;background:transparent;border-color:transparent}
 .photo-tools button:hover,.photo-tools button.active{background:#2c3437;border-color:#53656b}
 .photo-tools svg{width:17px;height:17px;fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round;stroke-linejoin:round}
 .photo-tools input{width:78px}
 .degrees{display:flex;gap:3px;margin:0 12px 0 0}
 .photo-tools .active{box-shadow:inset 0 -2px #c7e3de}
 .stage canvas:focus{outline:none}
 .stage canvas.aim{outline:1px solid #ebc383}
 .photo-tools .aspect{margin:0;display:flex}
 .aspect select{width:127px}
 footer{font-size:12px;text-align:center;padding:0 8px}
 @media(max-width:850px){header small,header span{display:none}header strong{margin-right:auto}}
 canvas{max-width:100%;max-height:100%;object-fit:contain}
 footer{justify-content:center;height:36px;flex-shrink:0;color:#b7bec3}
 aside{padding:0 18px 18px;overflow:auto}
 .renderer-warning{margin:12px 0 3px}
 button,input,select{color:inherit;font:inherit;accent-color:#bad7dc;box-sizing:border-box}
 button,select,input[type=text],input[type=number]{border-radius:5px;background:#292d30;border:1px solid #44484a;padding:5px 8px}
 button{cursor:pointer;white-space:nowrap}button:hover,.active{background:#394749;border-color:#9eb3ba}button:disabled{opacity:.5}
 h3{margin:17px 0 9px;justify-content:space-between;font-size:13px}
 label{display:grid;grid-template-columns:45px 1fr 25px;margin:5px 0;font-variant-numeric:tabular-nums}
 .lens{display:flex;margin-top:10px}.tabs button,.nodes input{flex:1;min-width:0;padding:4px}
 svg{width:100%;height:100%;overflow:visible;pointer-events:none}
 select,input[type=file],input[type=text],.export{width:100%}.export{background:#bfdbda;color:#122324;font-weight:600;padding:9px}
 p{font-size:12px;line-height:1.45;color:#b7bec3;overflow-wrap:anywhere}.warning,[role=status]{color:#f4c38e}

 .delivery{display:block;max-height:100%;max-width:100%}
 .primary{background:#c7e3de;color:#122322;border-color:#c7e3de;padding-inline:14px}
 .primary:hover,.export:hover{background:#e3f6f1;color:#152623}
 button[aria-pressed=true]{box-shadow:inset 0 -2px 0 #edfaf8;font-weight:650}
 :is(button,select,input):focus-visible{outline:2px solid #ffdb94;outline-offset:2px}
 footer{font-size:12px;text-align:center;line-height:16px;padding-inline:8px}
 h3{font-size:14px}
 @media(max-width:1000px){main{grid-template-columns:minmax(0,1fr) 288px}aside{padding-inline:10px}.stage{padding:8px}header{gap:5px;padding:0 10px}header span{max-width:150px}}

 aside select,aside input[type=text]{margin:5px 0}
 [role=status]{overflow-wrap:anywhere}

 /* Keep the native traffic lights clear across window sizes. */
 header{padding-inline:84px 18px;gap:8px;box-sizing:border-box}
 header strong{font-size:15px;letter-spacing:-.2px;margin-right:6px}
 header span{min-width:0;color:#c3c8cc}
 header button,header strong{flex:none;white-space:nowrap}
 header:not(.shipping) button:not(.primary){background:transparent;border-color:transparent}
 header:not(.shipping) button:not(.primary):is(:hover,.active):enabled{background:#303639}
 header .compare{margin-inline:6px}
 header .edit-actions{display:flex;align-items:center;gap:6px;font-size:15px;font-weight:600;padding-inline:5px;margin-left:-5px}
 .edit-actions svg{width:12px;height:12px;fill:none;stroke:#b7bec3;stroke-width:1.6}
 #develop-actions{position:fixed;inset:47px auto auto 80px;margin:0;padding:4px;border:1px solid #474c50;border-radius:9px;background:#232629;color:#eee;box-shadow:0 6px 24px #0006}
 #develop-actions{max-height:calc(100dvh - 12px);overflow:auto}
 #develop-actions>button{display:block;width:196px;text-align:left;padding:7px 10px}
 .photo-rating{display:flex;gap:2px;padding:4px 0;margin-bottom:4px;border-block:1px solid #ffffff18}
 .photo-rating button{flex:1;padding:6px 0}
 .photo-tools .auto-turn{min-width:88px;justify-content:center}
 .photo-tools .turn{gap:4px;font-size:12px;color:#d4dadc}
 .photo-tools .turn svg{width:19px;height:19px}
 .render-notice{grid-area:1/1;z-index:1;align-self:center;margin:0;display:flex;align-items:center;gap:10px;background:#141719eb;color:#f6f7f8;border:1px solid #ffffff30;border-radius:9px;padding:7px 12px;font-size:13px;box-shadow:0 2px 8px #0004}
 .stage[aria-busy=true] canvas{pointer-events:none}
 main{height:calc(100% - 56px)}
 /* Keep the top tools, stage and footer on their current baselines when
    entering crop. Only the available horizontal space should change. */
 .cropping .photo-tools{padding-inline:16px;gap:8px}
 .cropping .stage{padding-inline:20px}
 .cropping .photo-tools select,.cropping .degrees input{height:28px}
 @media(max-width:980px){header{gap:5px;padding-inline:80px 12px}header small{font-size:0}}
 @media(max-width:740px){header strong{display:none}header:not(.shipping) .round:first-of-type{margin-left:auto}header .edit-actions{margin-right:auto}}
 .lut-tools{margin:12px 0}
 .lut-tools h3 span{min-width:0;overflow-wrap:anywhere}
 .link{border:0;background:none;color:#bcded9;text-decoration:underline;text-underline-offset:3px;padding:5px 0}
 .link:hover{color:white;background:none}
 .lut-tools input[type=file]{display:block;margin-top:8px;max-width:100%}
 header.shipping button,.export{display:inline-flex;align-items:center;justify-content:center;gap:6px}
 header .round svg,.shipping svg{width:17px;height:17px;flex:none;fill:none;stroke:currentColor;stroke-width:1.6;stroke-linecap:round;stroke-linejoin:round}
 header.shipping span{margin-inline:12px auto;color:#a8afb4}
 header.shipping button{background:transparent;border-color:transparent;margin:0}
 header.shipping button:hover:enabled{background:#303639}
 header .round,header:not(.shipping) button.round{display:inline-flex;align-items:center;justify-content:center;flex:0 0 30px;width:30px;height:30px;aspect-ratio:1;padding:0;border-radius:50%;background:#272c2e}
 header.shipping .done{margin-left:10px}
 aside.shipping{display:flex;flex-direction:column;min-height:0;min-width:0;padding:0;overflow:hidden;border-left:1px solid #303437}
 .settings{margin:0;min-inline-size:0;flex:1;overflow:auto;border:0;padding:20px 18px}
 .settings h3{margin:0 0 16px;font-size:16px}
 .settings .field,.slider{grid-template-columns:58px minmax(0,1fr);margin:10px 0;gap:8px}
 .settings .slider{grid-template-columns:58px minmax(0,1fr) 25px}
 .settings select,.settings input[type=text]{min-width:0;margin:0;height:30px;text-overflow:ellipsis}
 .settings p{margin:6px 0 0;color:#aeb8bf}
 .settings .warning{color:#ffd089}
 .divider{border-top:1px solid #35393c;margin:18px 0}
 .placement{margin:12px 0}
 .placement button{font-size:12px;height:30px}
 .placement button:first-child{flex:1.45}
 .commit p{overflow-wrap:anywhere}
 .settings .tokens{font-size:11px;margin:6px 0 10px}
 .commit{padding:14px 18px 18px;border-top:1px solid #35393c}
 .commit .export{height:38px}
 .commit p{max-height:62px;overflow:auto;margin:0 0 10px}
 .commit p:empty{display:none}
 .commit .success{color:#bce5d2}
 @media(max-width:850px){header.shipping .back{margin-right:auto}}
 @media(max-height:700px){.settings{padding:12px 14px}.settings h3{margin-bottom:10px}.divider{margin:12px 0}.commit{padding:12px 14px}}
</style>
