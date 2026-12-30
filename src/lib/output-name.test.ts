import {it,expect} from 'vitest';
import {defaults,resolveNames} from './output-name';
import {levels} from './levels';

const tokens={image:'DSCF6651',format:'JPG',size:'1080x1350',date:'2026-12-29',job:'GFX'};
it('names both the file and a single folder without a duplicate extension',()=>{
    expect(defaults.map(p=>resolveNames(p,tokens))).toEqual([
        ['DSCF6651-edit',''],['DSCF6651',''],['DSCF6651-1080x1350','1080x1350'],
        ['DSCF6651','JPG'],['DSCF6651-edit','2026-12-29'],['GFX-DSCF6651','GFX']
    ].map(([file,folder])=>({file,folder,error:''})));
});
it('rejects unsafe and unknown substitutions',()=>{
    for(const folder of ['../test','a/b','a:b','a\\b','.hidden','{unknown}','{constructor}','🤖'.repeat(41)])
        expect(resolveNames({...defaults[0],folder},tokens).error).toBeTruthy();
    expect(resolveNames(defaults[5],{...tokens,job:''}).error).toBeTruthy();
});
it('counts pixels once per RGB endpoint and independently per channel',()=>{
    const h=levels(new Uint8ClampedArray([0,0,255,255,255,127,255,255,128,127,0,255]));
    expect(h.low).toEqual([2,1,1,1]);
    expect(h.high).toEqual([2,1,0,2]);
    for(const path of h.paths)expect(path).not.toMatch(/NaN|Infinity/);
});
