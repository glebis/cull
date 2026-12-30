import {describe, expect, it} from 'vitest';
import {fitColor, paintColor, type CaptureColor} from './capture-color';
import {checkedMasks, inspectionWindow, paintRetouch, type LocalMasks} from './capture-retouch';
import {matchCaptureExposure, restoreCapture, type CaptureDraft} from './capture-match';
import {fresh} from './develop';

const source='b'.repeat(64);
const shape:CaptureColor={version:1,red:[0,.048,0,0,0,0],blue:[0,-.035,0,0,0,0],mix:100};
function scene(){
    const width=144, height=96, data=new Uint8ClampedArray(width*height*4);
    for(let i=0;i<width*height;i++) {
        const y=45+(i%width), u=25*Math.sin(i/1100), v=24*Math.cos(i/1455);
        data.set([y+u,y,y+v,255],i*4);
    }
    return {width,height,data};
}

describe('Capture One matching and local effects',()=>{
    it('lowers held-out color error while preserving encoded luma and alpha',()=>{
        const a=scene(), b={...a,data:a.data.slice()};
        paintColor(b.data,shape);
        const snapshot=a.data.slice();
        const correction=fitColor(a,b);
        expect(correction).toBeDefined();
        const out=a.data.slice();
        paintColor(out,correction);
        let before=0,after=0,maxY=0;
        for(let j=0;j<a.height;j++)for(let i=0;i<a.width;i++){
            const k=(j*a.width+i)*4;
            if(((i>>3)+3*(j>>3))%5!==0)continue;
            const y=(p:Uint8ClampedArray)=>.2126*p[k]+.7152*p[k+1]+.0722*p[k+2];
            maxY=Math.max(maxY,Math.abs(y(out)-y(a.data)));
            for(let c=k;c<k+3;c++){
                before+=Math.abs(b.data[c]-a.data[c]);
                after+=Math.abs(b.data[c]-out[c]);
            }
        }
        expect(maxY).toBeLessThan(.51);
        expect(after).toBeLessThan(before*.15);
        expect(out.every((x,i)=>i%4!==3||x===255)).toBe(true);
        expect(a.data).toEqual(snapshot);
        const proposal=matchCaptureExposure(a,b,fresh(),0,'verified');
        expect(proposal.captureColor?.mix).toBe(100);
        expect(restoreCapture(JSON.stringify(proposal))).toEqual(proposal);
        paintColor(snapshot,{...shape,mix:0});
        expect(snapshot).toEqual(a.data);
        expect(fitColor(a,a)).toBeUndefined();
    });
    it('matches browser ImageData with nonenumerable dimensions, also at equal exposure',()=>{
        // WebKit exposes width and height via the prototype. Object spread loses both.
        class Frame {
            constructor(public data:ImageData["data"]){}
            get width(){return 144;}
            get height(){return 96;}
        }
        const src=new Frame(scene().data),goal=new Frame(src.data.slice());
        paintColor(goal.data,shape);
        for(const initial of [0,.5]){
            const d=fresh();
            d.adjust.basic[2]=initial;
            const r=matchCaptureExposure(src,goal,d,initial,'browser');
            expect(r.captureColor?.mix).toBe(100);
        }
    });
    it('rejects unknown masks and invalid colors before applying or exporting',()=>{
        const bad={...fresh(),captureColor:shape};
        expect(()=>restoreCapture(JSON.stringify(bad))).toThrow(/reference/);
        expect(()=>restoreCapture(JSON.stringify({...bad,captureReferenceId:'ref',captureColor:{...shape,mix:101}}))).toThrow(/color/);
        expect(()=>restoreCapture(JSON.stringify({...fresh(),captureRetouch:{source,amounts:[0,1,100,150]}}))).toThrow(/local/);
        expect(()=>restoreCapture(JSON.stringify({...fresh(),captureBase:'newerVersion'}))).toThrow(/version/);
        expect(()=>checkedMasks(null,11648,8736,{source,amounts:[0,1,0,100]})).toThrow(/changed/);
    });
    it('isolates teeth edits, follows the crop and leaves the rest untouched',()=>{
        const alpha=Array(182*137).fill(255);
        const masks:LocalMasks={source,amounts:[100,0,0,100],
            teeth:{rect:[5824,0,2912,8736],alpha},skin:null};
        const d:CaptureDraft={...fresh(),captureRetouch:{source,amounts:masks.amounts.slice()}};
        expect(checkedMasks(masks,11648,8736,d.captureRetouch)).toBe(masks);
        expect(()=>checkedMasks(masks,8736,11648,d.captureRetouch)).toThrow();
        expect(()=>checkedMasks({...masks,source:'c'.repeat(64)},11648,8736,d.captureRetouch)).toThrow();
        const row=()=>new Uint8ClampedArray(Array(4).fill([220,180,120,255]).flat());
        const original=row(), a=row();
        paintRetouch(a,4,1,d,masks);
        expect(a.slice(0,8)).toEqual(original.slice(0,8));
        expect(a[8]).toBeLessThan(220);
        expect(a[10]).toBeGreaterThan(120);
        expect(a.slice(12)).toEqual(original.slice(12));
        const b=original.slice(0,8);
        d.crop=[50,0,0,0];
        paintRetouch(b,2,1,d,masks);
        expect(b).toEqual(a.slice(8));
        d.captureRetouch!.amounts[3]=0; d.crop=[0,0,0,0];
        const c=row(); paintRetouch(c,4,1,d,masks); expect(c).toEqual(original);
        delete d.captureRetouch;
        const overlay=row();
        paintRetouch(overlay,4,1,d,masks,true);
        expect(overlay[9]).toBeLessThan(180);
        paintRetouch(c,4,1,d,masks); expect(c).toEqual(original);
    });
    it('protects red and magenta lips, retains neutral highlights and targets warm enamel',()=>{
        const masks:LocalMasks={source,amounts:[100,0,0,100],
            teeth:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},skin:null};
        const d:CaptureDraft={...fresh(),captureRetouch:{source,amounts:masks.amounts,protectLips:true}};
        const pixels=new Uint8ClampedArray([205,115,130,255,184,100,147,255,220,220,220,255,205,177,150,255]);
        const out=pixels.slice();
        paintRetouch(out,4,1,d,masks);
        expect(out.slice(0,12)).toEqual(pixels.slice(0,12));
        expect(out.slice(12)).toEqual(new Uint8ClampedArray([181,181,181,255]));
        const overlay=pixels.slice();
        paintRetouch(overlay,4,1,d,masks,true);
        expect(overlay.slice(0,8)).toEqual(pixels.slice(0,8));
        expect(overlay[12]).toBeGreaterThan(pixels[12]);
        const recovered=restoreCapture(JSON.stringify(d));
        expect(recovered.captureRetouch?.protectLips).toBe(true);
        delete d.captureRetouch!.protectLips;
        const old=pixels.slice();
        paintRetouch(old,4,1,d,masks);
        expect(old[0]).toBeLessThan(pixels[0]);
        expect(old[12]).toBeGreaterThan(out[12]);
        expect(()=>restoreCapture(JSON.stringify({...d,captureRetouch:{...d.captureRetouch,protectLips:'false'}}))).toThrow(/local/);
    });
    it('leaves a uniform field and high-frequency skin detail alone',()=>{
        const masks:LocalMasks={source,amounts:[0,0,100,100],
            skin:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},teeth:null};
        const d:CaptureDraft={...fresh(),captureRetouch:{source,amounts:masks.amounts}};
        const field=new Uint8ClampedArray(Array(182*137*2).fill([171,140,126,255,177,146,132,255]).flat());
        const snapshot=field.slice();
        paintRetouch(field,364,137,d,masks);
        expect(field.every((x,i)=>snapshot[i]===x)).toBe(true);
    });
    it('zooms large skin masks, retains the smile and respects crop edges',()=>{
        const full=[0,0,0,0], crop=[10,1,0,9];
        const skin=[4500,1500,3900,5700];
        const a=inspectionWindow(skin,crop,crop)!;
        expect(.9/a.scale).toBeGreaterThan(2);
        expect(inspectionWindow(skin,full,crop)).toEqual(a);
        expect(a.x).toBeGreaterThanOrEqual(.1);
        expect(a.y+a.scale).toBeLessThanOrEqual(.91);
        const smile=inspectionWindow([3600,3900,2000,550],full,full)!;
        expect(smile.scale).toBeGreaterThan(2000/11648);
        expect(smile.scale).toBeLessThan(.3);
        expect(inspectionWindow([0,0,100,100],crop,crop)).toBeNull();
        const edge=inspectionWindow([9700,7500,1948,1236],full,full)!;
        expect(edge.x+edge.scale).toBeLessThanOrEqual(1);
        expect(edge.y+edge.scale).toBeLessThanOrEqual(1);
    });
});
