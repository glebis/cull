import {describe,expect,it} from 'vitest';
import {fujiCube,fujiLuts} from './fuji-luts';
import {fresh,restore,grade} from './develop';

describe('Fuji-inspired display LUTs',()=>{
    for(const {id,name} of fujiLuts)it(name,()=>{
        const cube=fujiCube(id);
        expect(cube.size).toBe(33);
        expect(cube.values.length).toBe(3*33**3);
        expect(cube.values.every(n=>n>=0&&n<=1)).toBe(true);
        const recipe=restore(JSON.stringify({...fresh(),fujiLut:id}));
        expect(recipe.fujiLut).toBe(id);
        const p=new Uint8ClampedArray([255,0,0,200,0,0,255,255]);
        const original=p.slice();
        grade(p,{...recipe,amount:0},cube);
        expect(p).toEqual(original);
        grade(p,recipe,cube);
        expect(p[0]).toBeGreaterThan(p[2]);
        expect(p[6]).toBeGreaterThan(p[4]);
        expect(p[3]).toBe(200);
        expect(p[0]).toBe(Math.round(255*cube.values[32*3]));
        expect(p[6]).toBe(Math.round(255*cube.values[32*33*33*3+2]));
    });
    it('rejects unknown profiles, double looks and imported LUT conflicts',()=>{
        for(const extra of [{fujiLut:'unknown'},{look:'provia'},{lut:'custom'}])
            expect(()=>restore(JSON.stringify({...fresh(),fujiLut:'ace-v1',...extra}))).toThrow('Invalid Fuji LUT');
    });
});

import {filmGroups, filters, filterFamily, looks, shotId, cameraFilm} from './fuji-look';

it('resolves five groups and round-trips all 21 named choices',()=>{
    const ids=new Set<string>();
    for(const [,items] of filmGroups)for(const [base,title] of items){
        expect(shotId(title)).toBe(base);
        for(const [suffix,filter] of filters){
            if(suffix&&!filterFamily(base))continue;
            const id=shotId(title+(suffix?' + '+filter:''));
            ids.add(id);
            if(Object.hasOwn(looks,id))continue;
            expect(restore(JSON.stringify({...fresh(),asShot:true,fujiLut:id})).fujiLut).toBe(id);
            const cube=fujiCube(id);
            expect(cube.values.every(n=>n>=0&&n<=1)).toBe(true);
            if(filterFamily(base)){
                const [r,g,b]=cube.values.slice(96,99);
                expect([g,b]).toEqual([r,r]);
                if(suffix==='r')expect(r).toBeGreaterThan(.7);
                if(suffix==='g')expect(r).toBeLessThan(.2);
            }
        }
    }
    expect(filmGroups.length).toBe(5);
    expect(ids.size).toBe(21);
    expect(shotId('unknown')).toBe('');
});

it('prioritizes monochrome metadata over the underlying colour mode',()=>{
    const bytes=new Uint8Array(150);
    const d=new DataView(bytes.buffer);
    bytes.set([255,216,255,225,0,146,69,120,105,102,0,0,73,73,42,0,8]);
    function field(i:number,tag:number,type:number,value:number){
        d.setUint16(i,tag,true);d.setUint16(i+2,type,true);
        d.setUint32(i+4,type===7?60:1,true);d.setUint32(i+8,value,true);
    }
    bytes[20]=1;field(22,0x8769,4,26);
    bytes[38]=1;field(40,0x927c,7,44);
    bytes.set(new TextEncoder().encode('FUJIFILM'),56);bytes[64]=12;bytes[68]=2;
    field(82,0x1401,3,0);
    for(const [value,name] of [[0,'PROVIA'],[0x301,'Monochrome + Red'],[0x502,'ACROS + Yellow'],
        [0x503,'ACROS + Green'],[0x310,'Sepia'],[0x505,'']] as const){
        field(70,0x1003,3,value);
        expect(cameraFilm(bytes)).toBe(name);
    }
    field(70,0x1003,3,0);field(82,0x1401,3,0xc00);
    expect(cameraFilm(bytes)).toBe('FORTE CHROME');
    field(82,0x1401,3,0xffff);
    expect(cameraFilm(bytes)).toBe('');
});
