// Local desktop tools share the application's actual storage, decode, validation
// and export paths. The request payload only comes from a one-use Rust ticket.
import { invoke } from '@tauri-apps/api/core';
import { captureVersions, claimDevelopRequest, finishDevelopRequest, saveCaptureDraft } from './api';
import { fromCos } from './capture-draft';
import { restoreCapture } from './capture-match';
import { masterJob, recipeKey } from './develop-master';
import { dimensions, editRecipe, editSession, lookIds, openRecipe, presets, ranges,
    type Asset, type Output, type Patch, type SessionPatch } from './develop-patch';
import { cameraFilm, shotId } from './fuji-look';
import { linearPacket } from './negative';
import type { Recipe } from './develop';

type Request = {
    asset: Asset;
    op: 'get'|'edit'|'undo'|'export'|'capture_get'|'capture_edit'|'capture_export';
    params: {image_id:string;revision:string;commit:boolean;patch:Patch|SessionPatch;collection_id:string;
        renderer:'compat'|'apple'|'jpeg';lens_correction?:boolean;folder:string;outputs:Output[];
        name:string;format:'tif'|'jpg';quality?:number};
};

async function revision(asset:Asset, text:string|null, context:unknown=null) {
    const data=JSON.stringify([asset.id,asset.hash,context,text]);
    const bytes=new Uint8Array(await crypto.subtle.digest('SHA-256',new TextEncoder().encode(data)));
    return Array.from(bytes,b=>b.toString(16).padStart(2,'0')).join('');
}

function requireIdle() {
    if (document.querySelector('dialog[open][data-develop], dialog[open][data-retouch], dialog[open][aria-label="Compare versions"]'))
        throw Error('Finish the open Develop or comparison edit first.');
}

function requireCurrent(current:string, expected:string) {
    if(current!==expected) throw Error('Revision changed. Read the current recipe before continuing.');
}

// The stored input LUT may be up to 2 MB. No LUT data or photo pixels cross
// back through tools/call. Its exact contents still contribute to the revision.
function summary(r:Recipe) {
    const {lut,...recipe}=r;
    return {...recipe,custom_lut:lut?{length:lut.length,label:r.label}:null};
}

async function session({op,asset,params:q}:Request) {
    const frame={collection:q.collection_id,imageId:asset.id};
    const info=await captureVersions(frame);
    const draft=fromCos(info.edits);
    const start={...draft.recipe,captureBase:'srgb16-highlight-v2'};
    const current=restoreCapture(info.saved??JSON.stringify(start));
    current.captureBase??='srgb16-v1';
    // Bind even an unsaved initial recipe to the exact import and masks.
    const context=[q.collection_id, Object.entries(info.edits).sort(),info.masks?.source??null];
    const token=await revision(asset,info.saved,context);
    const scope={image_id:asset.id,collection_id:q.collection_id};
    if(op==='capture_get')return {...scope,revision:token,saved:info.saved!==null,recipe:summary(current),
        references:info.exports,issues:info.issues,skipped:draft.skipped,
        masks:{teeth:info.masks?.teeth?.rect??null,skin:info.masks?.skin?.rect??null}};
    requireCurrent(token,q.revision);
    if(op==='capture_export') {
        if (!info.saved)throw Error('Save the comparison draft before exporting it.');
        requireIdle();
        return {...scope,revision:token,saved_recipe:info.saved};
    }
    if(op!=='capture_edit') throw Error('Unknown comparison request.');
    const patch=q.patch as SessionPatch;
    // The native request carries dimensions from a verified Session decode.
    const next=editSession(current,patch,asset,info.masks);
    const value=JSON.stringify(next);
    const nextRevision=await revision(asset,value,context);
    if(q.commit){
        requireIdle();
        await saveCaptureDraft(frame,info.saved,value);
    }
    return {...scope,committed:q.commit,revision:q.commit?nextRevision:token,recipe:summary(next)};
}

function requireUnchanged(key:string, stored:string|null) {
    requireIdle();
    if(localStorage.getItem(key)!==stored)throw Error('Develop changed while the request was running.');
}

function batch({asset,params:q}:Request,r:Recipe,token:string,key:string,stored:string|null) {
    if(asset.raf===(q.renderer==='jpeg'))throw Error('Choose a renderer for this source type.');
    if(!asset.raf && q.outputs.some(x=>x.format==='tif'))throw Error('An 8-bit JPEG source requires JPEG output.');
    if(r.film!=='off' && (q.renderer!=='apple'||(r.film==='colour'&&!r.mask)))
        throw Error('Negatives require Apple rendering and a valid film base for colour.');
    const lens=q.renderer==='apple'&&(q.lens_correction??true);
    const highlights=q.renderer==='compat'&&!!r.libRawHighlights;
    requireUnchanged(key,stored);
    // Freeze the grade once. Rust owns the batch, including every destination,
    // so a suspended WebView cannot stall a series after the first copy.
    const job=masterJob(r,{route:q.renderer,lens,highlights,format:'jpg',quality:95,
        target:null,print:false,fill:false,position:[50,50],upscale:false});
    return {image_id:asset.id,revision:token,source_hash:asset.hash,job,targets:q.outputs.map(dimensions)};
}

export async function runDevelopRequest(input:Request) {
    const {op,asset,params:q}=input;
    if(asset.id!==q.image_id)throw Error('Image identity mismatch.');
    if(op!=='get'&&op!=='capture_get')requireIdle();
    if(op.startsWith('capture_'))return session(input);
    const key=recipeKey(asset.hash,asset.id), backup=key+'.local-undo.v1';
    const stored=localStorage.getItem(key);
    const current=openRecipe(stored,asset);
    const token=await revision(asset,stored);
    const status={image_id:asset.id,source:asset.raf?'raf':'jpeg'};
    if(op==='get')return {...status,revision:token,saved:stored!==null,recipe:summary(current),ranges,
        fuji_looks:asset.raf?lookIds:[],sizes:['full',...presets]};
    requireCurrent(token,q.revision);
    if(op==='export')return batch(input,current,token,key,stored);
    let next:Recipe,value:string|null;
    if(op==='undo') {
        const raw=localStorage.getItem(backup);
        const previous=raw&&JSON.parse(raw);
        if(!previous||previous.after!==token||(previous.before!==null&&typeof previous.before!=='string'))
            throw Error('No local tool edit to undo at this revision.');
        value=previous.before;
        next=openRecipe(value,asset);
    } else if(op==='edit') {
        const patch=q.patch as Patch;
        let shot='';
        if(asset.raf&&patch.fuji_look==='as_shot'){
            const data=await invoke<ArrayBuffer>('develop_source',{imageId:asset.id,route:'film',lens:false});
            shot=shotId(cameraFilm(new Uint8Array(data)));
        }
        next=editRecipe(current,patch,asset,shot);
        if(patch.negative && next.film!=='off'){
            // Never save a linear-negative recipe against an unsupported decoder.
            linearPacket(await invoke<ArrayBuffer>('develop_source',{imageId:asset.id,route:'linear',lens:false}));
        }
        if(!q.commit)return {...status,committed:false,revision:token,recipe:summary(next)};
        value=JSON.stringify(next);
    } else throw Error('Unknown Develop request.');
    const after=await revision(asset,value);
    requireUnchanged(key,stored);
    if(stored!==value) {
        // Write the undo record first. Quota failure must leave the recipe intact.
        const priorBackup=localStorage.getItem(backup);
        localStorage.setItem(backup,JSON.stringify({before:stored,after}));
        try {
            if(value===null)localStorage.removeItem(key);
            else localStorage.setItem(key,value);
        } catch(e) {
            if(priorBackup===null)localStorage.removeItem(backup);
            else localStorage.setItem(backup,priorBackup);
            throw e;
        }
    }
    return {...status,committed:true,revision:after,recipe:summary(next)};
}

export async function handleDevelopRequest(requestId:string) {
    if(!/^[a-f0-9]{32}$/.test(requestId))return;
    let input:Request;
    try {input=await claimDevelopRequest<Request>(requestId);}
    catch{return;} // A duplicate or expired nonce never becomes an edit.
    let result:unknown=null,error:string|null=null;
    try {result=await runDevelopRequest(input);}
    catch(e){error=String(e);}
    await finishDevelopRequest(requestId,result,error).catch(()=>{
        console.warn('The local photo tool disconnected. Verify its output before retrying.');
    });
}
