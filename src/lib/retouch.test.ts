import {describe,expect,it} from 'vitest';
import {checkWork,checkSpot,coverage,emptyWork,paintWork,projection,unit,type Pin,type Spot,type Stroke} from './retouch';
import {fresh, restore} from './develop';
import {guardLight,restoreCapture,setCaptureWork,type CaptureDraft} from './capture-match';
import {checkedMasks,paintRetouch} from './capture-retouch';
const view=projection(256,256);
const pin=(x:number,y:number):Pin=>view.unproject(x+.5,y+.5);
const spot:Spot={from:pin(70,80),to:pin(160,84),radius:500,mix:100};
const cut:Stroke={add:false,radius:180,points:[pin(7,79),pin(244,79)]};

describe('local retouch',()=>{
    it('prevents color matching from reversing local exposure, without changing alpha',()=>{
        const base=new Uint8ClampedArray([32,1,18,255,1,9,38,127]);
        const p=new Uint8ClampedArray([36,0,20,255,0,12,42,255]);
        const pos=p.slice(),neg=p.slice(),zero=p.slice();
        guardLight(pos,base,0.2); guardLight(neg,base,-0.5); guardLight(zero,base,0);
        expect([...pos]).toEqual([36,1,20,255,1,12,42,255]);
        expect([...neg]).toEqual([32,0,18,255,0,9,38,255]);
        expect(zero).toEqual(p);
        expect(()=>guardLight(p,base.slice(4),1)).toThrow();
    });
    it('keeps existing work unchanged until exposure or its strokes change',()=>{
        const painted={...emptyWork(),strokes:[{...cut,add:true}]};
        const d:CaptureDraft={...fresh(),retouch:painted};
        const legacy=JSON.stringify(d);
        setCaptureWork(d,structuredClone(painted));
        expect(JSON.stringify(d)).toBe(legacy);
        setCaptureWork(d,{...painted,heals:[spot]});
        expect(d.captureBrushGuard).toBeUndefined();
        setCaptureWork(d,{...painted,ev:.2});
        expect(restoreCapture(JSON.stringify(d)).captureBrushGuard).toBe(true);
        setCaptureWork(d,emptyWork());
        expect(d.captureBrushGuard).toBeUndefined();
        expect(d.retouch).toBeUndefined();
        for(const invalid of [true,'true',null,1])
            expect(()=>restoreCapture(JSON.stringify({...d,captureBrushGuard:invalid}))).toThrow(/exposure/);
        setCaptureWork(d,painted);
        expect(d.captureBrushGuard).toBe(true);
    });
    it('sweeps continuous strokes across tiles, restores only the painted portion',()=>{
        const a=coverage(256,256,view,[cut],true);
        expect(a.slice(79*256+7,79*256+245).every(v=>v===0)).toBe(true);
        expect(a[83*256+130]).toBeGreaterThan(0);
        expect(a[83*256+130]).toBeLessThan(255);
        const b=coverage(256,256,view,[cut,{add:true,radius:120,points:[pin(130,79)]}],true);
        expect(b[79*256+130]).toBe(255);
        expect(b[79*256+110]).toBe(0);
        const high=coverage(512,512,projection(512,512),[cut],true);
        expect(high[159*512+260]).toBe(0);
        expect(high[183*512+260]).toBe(255);
    });
    it('keeps normalized pins through crop, rotation and a non-square source',()=>{
        for (const angle of [-.25,0,Math.PI/2,Math.PI,Math.PI*1.5+.05]){
            const p=projection(1600,1200,655,445,angle);
            for(const pt of [spot.to,spot.from,pin(23,66)])expect(p.unproject(...p.project(pt))).toEqual(pt);
        }
    });
    it('validates donor bounds in the source even when the visible crop excludes them',()=>{
        const trimmed=projection(256,256,0,64,0);
        const rotated=projection(256,256,10,35,Math.PI/2);
        expect(trimmed.project(spot.from)[0]).toBeLessThan(0);
        for (const p of [trimmed,rotated]) {
            expect(()=>checkSpot(spot,p)).not.toThrow();
            expect(()=>checkSpot({...spot,from:pin(1,72)},p)).toThrow(/inside/);
        }
    });
    it('honors cuts both in the overlay and in an actual cropped teeth edit',()=>{
        const draft={...fresh(),crop:[25,25,25,25]};
        const amounts=[100,10,0,100], source='c'.repeat(64);
        const masks={teeth:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},skin:null,source,amounts};
        const cuts:Stroke[]=[{add:false,radius:500,points:[[32768,32768]]}];
        const work={...draft,captureRetouch:{amounts,source,cuts}};
        for (const show of [true,false]){
            const p=new Uint8ClampedArray(128*96*4);
            for(let i=0;i<p.length;i+=4)p.set([200,190,140,255],i);
            paintRetouch(p,128,96,work,masks,show);
            expect([...p.slice((48*128+64)*4,(48*128+65)*4)]).toEqual([200,190,140,255]);
            expect(p[2]).not.toBe(140);
        }
        expect(restoreCapture(JSON.stringify(work)).captureRetouch?.cuts).toEqual(cuts);
    });
    it('preserves chroma and isolates enamel from lips, overlapping skin and the brush cut',()=>{
        const source='e'.repeat(64),amounts=[0,0,0,100];
        const alpha=Array(182*137).fill(255);
        const teeth={rect:[0,0,11648,8736],alpha};
        const masks={source,amounts,teeth,skin:{rect:[9100,0,1300,8736],alpha}};
        const cuts:Stroke[]=[{add:false,radius:500,points:[[36864,32768]]}];
        const layer={amounts,source,protectLips:true,cuts,enamelDetail:90};
        const draft={...fresh(),captureRetouch:layer};
        const base=new Uint8ClampedArray([234,232,228,255, 251,250,249,255, 255,203,209,255,
            250,217,192,255, 235,235,235,255, 154,150,149,255, 235,235,235,255, 255,255,255,255]);
        const render=(edit:typeof layer & {disabled?:boolean},show=false)=>{
            const out=base.slice();
            paintRetouch(out,8,1,{...draft,captureRetouch:edit},masks,show);
            return out;
        };
        const out=render(layer);
        expect(out[0]).toBeLessThan(base[0]);
        expect(out[4]).toBeGreaterThan(base[4]);
        for(const i of [0,4]) {
            for(const j of [1,2]) expect(out[i]-out[i+j]).toBe(base[i]-base[i+j]);
            expect(out[i+3]).toBe(255);
        }
        expect(out.slice(8)).toEqual(base.slice(8));
        expect(render({...layer,enamelDetail:0})).toEqual(base);
        expect(render({...layer,disabled:true})).toEqual(base);
        expect(render({...layer,amounts:[0,0,0,0]})).toEqual(base);
        expect(render(layer,true)).toEqual(render({...layer,enamelDetail:0},true));
        expect(restoreCapture(JSON.stringify(draft)).captureRetouch).toEqual(layer);
        expect(()=>checkedMasks({...masks,teeth:null},11648,8736,{...layer,protectLips:false})).toThrow();
        for(const enamelDetail of [null,'90',-1,101,true]){
            expect(()=>restoreCapture(JSON.stringify({...draft,captureRetouch:{...layer,enamelDetail}}))).toThrow(/local/);
        }
    });
    it('keeps a neutral ramp ordered, leaving pure and near whites intact',()=>{
        const source='d'.repeat(64),amounts=[0,0,0,100];
        const teeth={rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)};
        const p=Uint8ClampedArray.from({length:256*4},(_,i)=>i%4===3?255:Math.floor(i/4));
        paintRetouch(p,256,1,{...fresh(),captureRetouch:{source,amounts,enamelDetail:100}},
            {source,amounts,teeth,skin:null});
        for(let i=0;i<256;i++){
            const v=p[4*i];
            if(i>0)expect(v).toBeGreaterThanOrEqual(p[4*i-4]);
            expect([v,v,v,255]).toEqual([...p.slice(i*4,i*4+4)]);
            if(i<175 || i>=254)expect(v).toBe(i);
            if(i<255)expect(v).toBeLessThan(255);
        }
    });
    it('transfers donor detail onto the receiving gradient, not a flat patch',()=>{
        const src=new Uint16Array(256*256*3);
        const at=(x:number,y:number)=>(y*256+x)*3;
        for(let y=0;y<256;y++)for(let x=0;x<256;x++){
            const k=at(x,y);
            for(let c=0;c<3;c++)src[k+c]=18000+x*27+y*13+c*2100;
        }
        const i=at(160,84), expected=src[i];
        src[at(70,80)]+=473;
        src.fill(4000,i,i+3);
        const original=src.slice();
        const work={...emptyWork(),heals:[spot]};
        paintWork(src,256,256,3,work);
        expect(Math.abs(src[i]-expected-473)).toBeLessThanOrEqual(1);
        expect(src[i+1]).toBe(expected+2100);
        expect(src.every((n,k)=>n===original[k]||(k>=i&&k<i+3))).toBe(true);
        expect(restore(JSON.stringify({...fresh(),retouch:work})).retouch).toEqual(work);
    });
    it('local exposure follows a painted mask and preserves the alpha channel',()=>{
        const p=new Uint8ClampedArray(256*256*4).fill(51);
        paintWork(p,256,256,4,{...emptyWork(),ev:1,strokes:[{...cut,add:true},{...cut,radius:130,points:[pin(80,79)]}]});
        expect(p[4*(79*256+110)]).toBe(73);
        expect(p[4*(79*256+80)]).toBe(51);
        expect(p[4*(79*256+110)+3]).toBe(51);
        expect(p[0]).toBe(51);
    });
    it('keeps hand corrections and strength while a saved Skin layer is off',()=>{
        const source='a'.repeat(64), amounts=[0,0,65,68];
        const masks={teeth:null,skin:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},source,amounts};
        const d={...fresh(),captureRetouch:{source,amounts,disabled:true,cuts:[cut]}};
        const saved=restoreCapture(JSON.stringify(d));
        expect(saved.captureRetouch).toEqual(d.captureRetouch);
        const pixels=new Uint8ClampedArray(128*96*4).fill(150);
        pixels.fill(165,4*522,4*523);
        const copy=pixels.slice();
        paintRetouch(copy,128,96,saved,masks);
        expect(copy.every((x,i)=>x===pixels[i])).toBe(true);
        delete saved.captureRetouch!.disabled;
        paintRetouch(copy,128,96,saved,masks);
        expect(copy.some((x,i)=>x!==pixels[i])).toBe(true);
        expect(saved.captureRetouch!.cuts).toEqual([cut]);
        expect(()=>restoreCapture(JSON.stringify({...d,captureRetouch:{...d.captureRetouch,disabled:1}}))).toThrow();
    });
    it('keeps skin channel differences, alpha and headroom at either end of the range',()=>{
        const source='d'.repeat(64), amounts=[0,0,100,100];
        const masks={teeth:null,skin:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},source,amounts};
        const d={...fresh(),captureRetouch:{source,amounts}};
        const light=new Uint8ClampedArray([80,80,80,255,110,110,110,255]);
        for(const i of [0,1,2,10,44]){
            const src=new Uint8ClampedArray([255-i,102,50,189,32,61,i,110]);
            paintRetouch(src,2,1,d,masks,false,light);
            const up=src[0]-(255-i), down=src[6]-i;
            expect(up).toBeGreaterThanOrEqual(0);
            expect(down).toBeLessThanOrEqual(0);
            expect(src[0]).toBeLessThanOrEqual(i===0?255:254);
            expect(src[6]).toBeGreaterThanOrEqual(i===0?0:1);
            if(i===2){expect(up).toBe(1);expect(down).toBe(-1);}
            expect([...src]).toEqual([255-i+up,102+up,50+up,189,32+down,61+down,i+down,110]);
        }
    });
    it('uses the unpainted grade to prevent a spot moving the skin light field',()=>{
        const source='d'.repeat(64), amounts=[0,0,100,100];
        const masks={teeth:null,skin:{rect:[0,0,11648,8736],alpha:Array(182*137).fill(255)},source,amounts};
        const d={...fresh(),captureRetouch:{source,amounts}};
        const pixels=new Uint8ClampedArray(172*101*4).fill(155);
        const edited=pixels.slice();
        edited.fill(181,4*1000,4*1004);
        const change=edited.slice();
        paintRetouch(change,172,101,d,masks,false,pixels);
        expect(change.every((x,i)=>x===edited[i])).toBe(true);
        paintRetouch(change,172,101,d,masks);
        expect(change.some((x,i)=>x!==edited[i])).toBe(true);
        expect(()=>paintRetouch(change,172,101,d,masks,false,pixels.slice(1))).toThrow();
    });
    it('refuses outside and overlapping donors, unknown fields and corrupt vectors',()=>{
        for(const from of [pin(165,84),pin(0,0),pin(255,230)])expect(()=>checkSpot({...spot,from},view)).toThrow();
        for(const invalid of [{v:2},{ev:NaN},{noise:true},{heals:Array(49).fill(spot)},{strokes:[{...cut,points:[]}]},
            {strokes:[{...cut,points:[[unit+1,0]]}]},{strokes:[{...cut,points:Array(4097).fill(spot.to)}]}]){
            expect(()=>checkWork({...emptyWork(),...invalid} as ReturnType<typeof emptyWork>)).toThrow();
        }
    });
});
