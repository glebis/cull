// @vitest-environment jsdom
import { webcrypto } from 'node:crypto';
import { beforeEach, describe, expect, it } from 'vitest';
import { fresh } from './develop';
import { runDevelopRequest } from './develop-local';
import { masterJob, recipeKey } from './develop-master';
import { dimensions, editRecipe, editSession, lookIds, openRecipe, type Patch } from './develop-patch';
import type { LocalMasks } from './capture-retouch';
import type { Spot, Stroke } from './retouch';

const asset={id:'first',hash:'a'.repeat(64),raf:true,width:11648,height:8736};
const key=recipeKey(asset.hash,asset.id);
const spot:Spot={from:[19500,28000],to:[18300,28000],radius:70,mix:55};
const brush:Stroke={points:[[35000,26000],[36000,26100]],radius:51,add:true};
const erase:Stroke={...brush,add:false,radius:14};
const linear='LUT_3D_SIZE 2\n'+Array.from({length:8},(_,i)=>[i&1,i>>1&1,i>>2&1].join(' ')).join('\n');
const lens={route:'compat',highlights:true,lens:false,format:'tif',quality:95,target:null,
    fill:false,position:[50,50] as [number,number],upscale:false,print:false} as const;

describe('local photography patches',()=>{
    it('keeps Original while rotating and clears the lock when replacing a crop',()=>{
        const source={...fresh(),cropOriginal:true};
        expect(editRecipe(source,{turns:3},asset).cropOriginal).toBe(true);
        expect(editRecipe(source,{crop:[20,10,20,10]},asset).cropOriginal).toBeUndefined();
        expect(()=>editRecipe(source,{crop:[0,0,0,0],crop_aspect:999},asset)).toThrow();
    });

    it('keeps the original immutable and rotates its crop when only turns change',()=>{
        const source=openRecipe(null,asset);
        const edited=editRecipe(source,{crop:[3,5,10,14],crop_aspect:1.5,angle:-2.2},asset);
        const changed=editRecipe(edited,{turns:1},asset);
        expect(edited.crop).toEqual([3,5,10,14]);
        expect(changed.crop).toEqual([14,3,5,10]);
        expect(changed.cropAspect).toBeCloseTo(2/3);
        expect(editRecipe(changed,{turns:0},asset)).toEqual(edited);
        expect(source.crop).toEqual([0,0,0,0]);
        expect(source.libRawHighlights).toBe(true);
        expect(openRecipe(JSON.stringify(fresh()),asset).libRawHighlights).toBeUndefined();
    });
    it('compiles the exact grade job with exposure applied only once, WB, Levels, Curve, look and mask',()=>{
        const patch:Patch={kelvin:6500,tint:-2.1,exposure_ev:.33,contrast:2,brightness:3,saturation:4,
            highlights:-10,shadows:6,whites:7,blacks:-8,vignette:-.5,circular:true,
            levels:[{channel:'red',black:5,white:250,mid:-.5,output_black:2,output_white:255}],
            curves:[{channel:'luma',points:[[0,0],[65,61],[255,255]]}],fuji_look:'chrome-v1',amount:62,
            retouch:{strokes:[brush,erase],ev:.2,heals:[spot]}};
        const result=editRecipe(fresh(),patch,asset);
        const job=masterJob(result,lens);
        expect(result.adjust.basic).toEqual([6500,-2.1,.33,2,3,4,-10,6,7,-8]);
        expect(result.adjust.levels[1]).toEqual([5,-.5,250,2,255]);
        expect(result.adjust.points[4]).toEqual(patch.curves![0].points);
        expect(job.highlightEv).toBe(.33);
        expect(job.transfer).toEqual(masterJob(editRecipe(result,{exposure_ev:0},asset),lens).transfer);
        expect(job.size).toBeGreaterThan(1);
        expect(job.amount).toBe(62);
        expect(job.retouch).toEqual({v:1,...patch.retouch});
        expect(editRecipe(result,{retouch:{heals:[],strokes:[]}},asset).retouch).toBeUndefined();
    });
    it('checks look identifiers, as-shot availability, custom cube and colour negative prerequisites',()=>{
        for(const id of lookIds.filter(x=>x!=='as_shot'))expect(()=>editRecipe(fresh(),{fuji_look:id},asset)).not.toThrow();
        expect(()=>editRecipe(fresh(),{fuji_look:'as_shot'},asset)).toThrow();
        const r=editRecipe(fresh(),{fuji_look:'as_shot'},asset,'acros-r-v1');
        expect(r.asShot).toBe(true);expect(r.fujiLut).toBe('acros-r-v1');
        const film={mode:'colour',base:[.7,.3,.2]} as const;
        expect(()=>editRecipe(r,{negative:{mode:'mono'}},asset)).toThrow();
        const cube=editRecipe(r,{cube:{text:linear,label:'My.cube'},amount:50},asset);
        expect(cube.fujiLut).toBeUndefined();
        expect(masterJob(cube,lens).size).toBe(2);
        const neg=editRecipe(cube,{negative:{mode:film.mode,base:[...film.base]}},asset);
        expect(masterJob(neg,{...lens,route:'apple',highlights:false}).mask).toEqual(film.base);
        expect(editRecipe(neg,{negative:{mode:'off'}},asset).mask).toBeNull();
        expect(()=>editRecipe(fresh(),{protect_highlights:false},{...asset,raf:false})).toThrow();
    });
    it('rejects bad trims, reversed levels, invalid curves, impossible heals and unsupported transforms',()=>{
        const bad:Patch[]=[{},{turns:4},{angle:46},{crop:[50,5,47,0]},{crop_aspect:1.2},{kelvin:12001},
            {levels:[{channel:'red',black:250,white:11,mid:0,output_black:0,output_white:255}]},
            {curves:[{channel:'red',points:[[0,0],[16,15]]}]},
            {curves:[{channel:'red',points:[]},{channel:'red',points:[]}]},
            {negative:{mode:'colour'}},{negative:{mode:'mono',base:[.3,.8,.8]}},
            {retouch:{ev:.3}},{retouch:{heals:[{...spot,to:[0,0]}]}},{retouch:{strokes:[{...brush,radius:0}]}},
            {cube:{label:'F-Log.cube',text:linear}},{cube:{label:'../A.cube',text:linear}},
            {cube:{label:'A.cube',text:'LUT_3D_SIZE 2\n1 0 0'}},{amount:0},{fuji_look:'unavailable'}];
        for(const p of bad)expect(()=>editRecipe(fresh(),p,asset),JSON.stringify(p)).toThrow();
        expect(()=>masterJob(fresh(),{...lens,route:'camera'})).toThrow();
    });
    it('keeps Session masks linked to the matching source, protects lips and rejects unavailable layers',()=>{
        const masks:LocalMasks={source:'a'.repeat(64),teeth:{rect:[1,2,30,40],alpha:Array(182*137).fill(0)},
            skin:null,amounts:[20,30,0,100]};
        const result=editSession(fresh(),{layer:{enabled:true,texture:80,cuts:[erase]},retouch:{ev:.2,
            strokes:[brush],heals:[spot]}},asset,masks);
        expect(result.captureRetouch).toEqual({amounts:masks.amounts,source:masks.source,enamelDetail:80,protectLips:true,cuts:[erase]});
        expect(result.captureBrushGuard).toBe(true);
        expect(editSession(result,{layer:{texture:0,cuts:[]}},asset,masks).captureRetouch?.enamelDetail).toBeUndefined();
        expect(()=>editSession(result,{layer:{evenness:12}},asset,masks)).toThrow();
        expect(()=>editSession(result,{layer:{opacity:20}},asset,{...masks,source:'b'.repeat(64)})).toThrow();
        expect(()=>editSession(result,{layer:{texture:55}},asset,null)).toThrow();
        expect(()=>editRecipe(fresh(),{retouch:{strokes:[erase]}},asset)).toThrow(/Paint/);
        expect(()=>editSession(result,{retouch:{strokes:[erase]}},asset,masks)).toThrow(/Paint/);
        expect(()=>editSession(result,{layer:{cuts:[brush]}},asset,masks)).toThrow(/Subtract/);
        expect(editSession(result,{layer:{cuts:[erase,brush]}},asset,masks).captureRetouch?.cuts).toEqual([erase,brush]);
        expect(()=>editSession(result,{layer:{texture:120}},asset,masks)).toThrow();
    });
    it('maps the actual print and portrait canvases',()=>{
        expect(dimensions({name:'a',format:'jpg',preset:'portrait34'}).target).toEqual([1080,1440]);
        expect(dimensions({name:'b',format:'tif',preset:'a4',landscape:true})).toEqual({target:[3508,2480],print:true});
        expect(dimensions({name:'c',format:'tif',preset:'full'}).target).toBeNull();
    });
});

describe('local editor request storage',()=>{
    beforeEach(()=>{
        if(!globalThis.crypto.subtle)Object.defineProperty(globalThis.crypto,'subtle',{value:webcrypto.subtle,configurable:true});
        document.body.replaceChildren();
        localStorage.removeItem(key);
        localStorage.removeItem(key+'.local-undo.v1');
    });
    function call(op:'get'|'edit'|'undo',revision='',commit=false,patch:Patch={angle:1.75}) {
        return runDevelopRequest({op,asset,params:{image_id:asset.id,revision,commit,patch,
            collection_id:'',renderer:'compat',folder:'Proof',outputs:[],name:'Test',format:'tif'}});
    }
    it('does a dry run, commits, rejects stale writes, undoes then redoes without touching other records',async()=>{
        localStorage.setItem('develop.v1.other','untouched');
        const first=await call('get');
        const dry=await call('edit',first.revision);
        expect(dry.revision).toBe(first.revision);
        expect(localStorage.getItem(key)).toBeNull();
        const saved=await call('edit',first.revision,true);
        expect(saved.revision).not.toBe(first.revision);
        expect(JSON.parse(localStorage.getItem(key)!).angle).toBe(1.75);
        await expect(call('edit',first.revision,true)).rejects.toThrow('Revision');
        expect((await call('undo',saved.revision)).revision).toBe(first.revision);
        expect(localStorage.getItem(key)).toBeNull();
        expect((await call('undo',first.revision)).revision).toBe(saved.revision);
        localStorage.setItem(key,JSON.stringify(fresh()));
        await expect(call('undo',(await call('get')).revision)).rejects.toThrow('No local tool edit');
        expect(localStorage.getItem('develop.v1.other')).toBe('untouched');
    });
    it('never writes over an open edit or unreadable state and never returns LUT text',async()=>{
        const token=(await call('get')).revision;
        document.body.innerHTML='<dialog open aria-label="Compare versions"></dialog>';
        await expect(call('edit',token,true)).rejects.toThrow('Finish');
        expect(localStorage.getItem(key)).toBeNull();
        document.body.replaceChildren();
        const cube=await call('edit',token,true,{cube:{label:'Local.cube',text:linear}});
        expect(JSON.stringify(cube)).not.toContain('LUT_3D_SIZE');
        localStorage.setItem(key,'bad recipe');
        await expect(call('edit',cube.revision,true)).rejects.toThrow();
        expect(localStorage.getItem(key)).toBe('bad recipe');
    });
});
