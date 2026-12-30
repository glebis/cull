// Recipe helpers used only by authenticated local desktop requests. Asset
// identity comes from the catalog, never from a browser selection.
import { identity, parseCube, restore, type Recipe } from './develop';
import { fields, type Point } from './adjustments';
import { isFujiLut, fujiLuts } from './fuji-luts';
import { filmGroups, filters, looks, type Look } from './fuji-look';
import { checkSpot, checkWork, emptyWork, hasWork, projection, type Retouch, type Stroke } from './retouch';
import { restoreCapture, setCaptureWork, type CaptureDraft } from './capture-match';
import { checkedMasks, type LocalMasks } from './capture-retouch';
import { sizes } from './export-sizes';

export type Asset = {id:string; hash:string; raf:boolean; width:number; height:number};
type Manual = Partial<Omit<Retouch,'v'>>;
const channels = ['rgb','red','green','blue','luma'] as const;
type Channel = typeof channels[number];
const knobs = ['kelvin','tint','exposure_ev','contrast','brightness','saturation','highlights','shadows','whites','blacks'] as const;
type Primary = Partial<Record<typeof knobs[number],number>>;
type Level = {channel:Channel; black:number; white:number; mid:number; output_black:number; output_white:number};
export type Patch = Primary & {
    turns?:number; angle?:number; crop?:number[]; crop_aspect?:number; protect_highlights?:boolean;
    vignette?:number; circular?:boolean; levels?:Level[]; curves?:{channel:Channel;points:Point[]}[];
    fuji_look?:string; cube?:{text:string;label:string}; amount?:number;
    negative?:{mode:Recipe['film'];base?:number[]}; retouch?:Manual;
};
type Layer = {enabled?:boolean; desaturate?:number; brighten?:number; texture?:number; evenness?:number; opacity?:number; cuts?:Stroke[]};
export type SessionPatch = {
    exposure_ev?:number;vignette?:number;protect_highlights?:boolean;crop?:number[];
    input?:[number,number];curve?:Point[];color_mix?:number;retouch?:Manual;layer?:Layer;
};

export const lookIds=[...new Set(['off','as_shot', ...filmGroups.flatMap(([,group])=>group.map(([id])=>id)),
    ...fujiLuts.map(t=>t.id), ...['acros','mono'].flatMap(id=>filters.slice(1).map(([suffix])=>id+'-'+suffix+'-v1'))])];
export const ranges=Object.fromEntries(knobs.map((name,index)=>[name,fields[index].slice(1,3)]));
const sizeKeys={
    portrait34:'Portrait 3:4',portrait45:'Portrait 4:5',square:'Square',story:'Story still',
    linkedin:'LinkedIn banner',youtube:'YouTube thumbnail',a4:'A4',a3:'A3'
} as const;
export const presets=Object.entries(sizeKeys).map(([id,title])=>{
    const entry=sizes.find(x=>x.title===title);
    if(!entry)throw Error('Missing size preset');
    return {id, width:entry.w,height:entry.h,print:entry.group==='Print'};
});
export type Output = {
    name:string;format:'tif'|'jpg';quality?:number;preset:'full'|keyof typeof sizeKeys;
    landscape?:boolean;placement?:'fit'|'fill';position?:[number,number];upscale?:boolean;
};
export function dimensions(o:Output){
    const size=presets.find(p=>p.id===o.preset);
    if (!size && o.preset!=='full') throw Error('Unknown export size.');
    const target:[number,number]|null=size?o.landscape?[size.height,size.width]:[size.width,size.height]:null;
    return {target,print:!!size?.print};
}

export function openRecipe(text:string|null, asset:Asset) {
    const r=restore(text);
    if (!text && asset.raf) r.libRawHighlights=true;
    return r;
}

function updateWork(current:Retouch|undefined,patch:Manual,asset:Asset,edge:number){
    if (!Object.keys(patch).length) throw Error('Specify a retouch change.');
    const work={...current??emptyWork(),...patch};
    checkWork(work);
    if (patch.strokes?.length&&!patch.strokes.some(s=>s.add)) throw Error('Paint an area before subtracting.');
    if (patch.ev!==undefined&&!work.strokes.length) throw Error('Light needs exposure strokes.');
    if (work.heals.length) {
        const {width,height}=asset;
        if (!(width>0&&height>0)) throw Error('Verified dimensions required for a repair.');
        const scale=Math.min(1,edge/Math.max(width,height));
        const view=projection(Math.round(width*scale),Math.round(height*scale));
        for(const h of work.heals) checkSpot(h,view);
    }
    return work;
}

function distinct<T extends {channel:Channel}>(list:T[]|undefined, count:number) {
    if (!list) return [];
    if (!list.length || list.length>count || new Set(list.map(x=>x.channel)).size!==list.length ||
        list.some(x=>!channels.slice(0,count).includes(x.channel))) throw Error('Use each supported channel once.');
    return list;
}

export function editRecipe(current:Recipe, p:Patch, asset:Asset, shot='') {
    if (!Object.keys(p).length) throw Error('Specify at least one edit.');
    const r=restore(JSON.stringify(current));
    if (!asset.raf && (p.protect_highlights!==undefined || p.fuji_look!==undefined || p.negative))
        throw Error('RAW-only setting on a JPEG.');
    if (p.turns!==undefined) {
        if (!Number.isInteger(p.turns)||p.turns<0||p.turns>3) throw Error('Use zero to three clockwise turns.');
        for(let i=(p.turns-r.turns+4)%4;i>0;i--) {
            const [l,t,right,b]=r.crop;
            r.crop=[b,l,t,right];
            if (r.cropAspect) r.cropAspect=1/r.cropAspect;
        }
        r.turns=p.turns;
    }
    if(p.angle!==undefined)r.angle=p.angle;
    if (p.crop_aspect!==undefined && !p.crop)throw Error('Supply a crop for its aspect ratio.');
    if (p.crop) {
        r.crop=p.crop;
        delete r.cropOriginal;
        if (p.crop_aspect!==undefined && p.crop_aspect!==0) {
            const [w,h]=r.turns%2?[asset.height,asset.width]:[asset.width,asset.height];
            const ratio=p.crop_aspect*h/w;
            const [l,t,right,b]=p.crop;
            if(!(Math.min(100-l-right,(100-t-b)*ratio,100-t-b,(100-l-right)/ratio)>=5-1e-5))
                throw Error('The aspect must fit the crop with at least 5% of each side visible.');
            r.cropAspect=p.crop_aspect;
        } else delete r.cropAspect;
    }
    if(p.protect_highlights!==undefined)r.libRawHighlights=p.protect_highlights;
    knobs.forEach((k,i)=>{if(p[k]!==undefined)r.adjust.basic[i]=p[k];});
    if(p.vignette!==undefined)r.adjust.vignette=p.vignette;
    if(p.circular!==undefined)r.adjust.circular=p.circular;
    for(const l of distinct(p.levels,4))r.adjust.levels[channels.indexOf(l.channel)]=[l.black,l.mid,l.white,l.output_black,l.output_white];
    for(const c of distinct(p.curves,5)) {
        const channel=channels.indexOf(c.channel);
        r.adjust.points[channel]=c.points.length?c.points:null;
        if(channel<4)r.curves[channel]=identity();
    }
    if(p.negative){
        const {mode,base}=p.negative;
        if((mode==='colour')!==!!base)throw Error('Only a colour negative needs a measured film base.');
        r.film=mode;r.mask=base??null;
    }
    if (p.fuji_look!==undefined && p.cube)throw Error('Choose a look or one custom cube.');
    if(p.fuji_look!==undefined){
        const id=p.fuji_look==='as_shot'?shot:p.fuji_look;
        if (!id||id==='as_shot'||!lookIds.includes(id))throw Error('Unknown or unavailable camera look.');
        delete r.fujiLut;delete r.asShot;
        if(p.fuji_look==='as_shot')r.asShot=true;
        r.lut=r.label='';r.amount=100;
        if(isFujiLut(id)){r.fujiLut=id;r.look='off';}
        else if(Object.hasOwn(looks,id))r.look=id as Look;
        else throw Error('This look is unavailable.');
    }
    if(p.cube){
        if (!/^[^/:\\\x00-\x1f]{1,120}\.cube$/i.test(p.cube.label))throw Error('Use a .cube label without a path.');
        if(/f[-_ ]?log/i.test(p.cube.label)||/^\s*TITLE.*f[-_ ]?log/im.test(p.cube.text))
            throw Error('F-Log requires a matching video input. Use an sRGB photo LUT.');
        parseCube(p.cube.text);
        r.lut=p.cube.text;r.label=p.cube.label;r.amount=100;r.look='off';
        delete r.fujiLut;delete r.asShot;
    }
    if(r.film!=='off'&&(r.look!=='off'||r.fujiLut))throw Error('Clear the Fuji look before inverting a scan.');
    if(p.amount!==undefined){
        if(!r.fujiLut&&!r.lut)throw Error('This look has fixed strength.');
        r.amount=p.amount;
    }
    if(p.retouch) {
        const work=updateWork(r.retouch,p.retouch,asset,2048);
        if(hasWork(work))r.retouch=work;else delete r.retouch;
    }
    return restore(JSON.stringify(r));
}

export function editSession(current:CaptureDraft,p:SessionPatch,asset:Asset,m:LocalMasks|null) {
    if (!Object.keys(p).length)throw Error('Specify at least one draft change.');
    const d=restoreCapture(JSON.stringify(current));
    if(p.protect_highlights!==undefined)d.captureBase=p.protect_highlights?'srgb16-highlight-v2':'srgb16-v1';
    if(p.exposure_ev!==undefined)d.adjust.basic[2]=p.exposure_ev;
    if(p.vignette!==undefined)d.adjust.vignette=p.vignette;
    if(p.crop)d.crop=p.crop;
    if(p.input){
        d.adjust.levels[0][0]=p.input[0];
        d.adjust.levels[0][2]=p.input[1];
    }
    if(p.curve)d.adjust.points[0]=p.curve.length?p.curve:null;
    if(p.color_mix!==undefined){
        if(!d.captureColor)throw Error('No approved color match in this draft.');
        d.captureColor.mix=p.color_mix;
    }
    if(p.retouch)setCaptureWork(d,updateWork(d.retouch,p.retouch,asset,1600));
    if(p.layer){
        if(!m||!Object.keys(p.layer).length)throw Error('Choose an available imported mask.');
        const layer=p.layer;
        if (!m.teeth && [layer.desaturate,layer.brighten,layer.texture].some(x=>x!==undefined))throw Error('Missing Teeth mask.');
        if (!m.skin && layer.evenness!==undefined)throw Error('Missing Skin mask.');
        if(!d.captureRetouch && layer.enabled!==true)throw Error('Explicitly enable this imported layer first.');
        const edit=d.captureRetouch??={source:m.source,amounts:[...m.amounts],...(m.teeth?{protectLips:true}:{})};
        if(layer.enabled===true)delete edit.disabled;
        if(layer.enabled===false)edit.disabled=true;
        if(edit.disabled && Object.keys(layer).some(k=>k!=='enabled'))throw Error('Enable the imported layer before editing.');
        [layer.desaturate,layer.brighten,layer.evenness,layer.opacity].forEach((n,i)=>{if(n!==undefined)edit.amounts[i]=n;});
        if(layer.texture!==undefined){
            if(layer.texture)edit.enamelDetail=layer.texture;else delete edit.enamelDetail;
        }
        if(layer.cuts){
            if(layer.cuts.length&&!layer.cuts.some(s=>!s.add))throw Error('Subtract an area before restoring it.');
            if(layer.cuts.length)edit.cuts=layer.cuts;else delete edit.cuts;
        }
    }
    if (d.captureRetouch)checkedMasks(m,asset.width,asset.height,d.captureRetouch);
    return restoreCapture(JSON.stringify(d));
}
