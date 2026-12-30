import {describe,expect,it} from 'vitest';
import {activeCrop,detailArea,detailPair,type Area} from './capture-detail';

describe('Session master detail',()=>{
    const full=[0,0,0,0], crop=[9.786316588684763,.4263126806461792,0,9.360003908038584];
    it('uses the intersection of two active-area crops, even when comparing a smaller reference',()=>{
        expect(activeCrop(11648,8736,crop)).toEqual([1140,37,10508,7881]);
        const focus={x:0,y:0,scale:.1};
        expect(detailArea(11648,8736,full,crop,focus,[740.4,602])).toEqual([1140,136,740,602]);
        expect(detailArea(11648,8736,full,crop,{...focus,scale:.05},[740.4,602])).toEqual([1140,37,740,602]);
        expect(detailArea(11648,8736,crop,full,{x:.9,y:.9,scale:.1},[4200,2210]))
            .toEqual([10048,6918,1600,1000]);
        expect(()=>detailArea(1024,768,[60,0,0,0],[0,0,50,0],focus,[320,240])).toThrow();
    });
    it('checks size, coordinates and encoding before showing either side',()=>{
        const b=new ArrayBuffer(32),v=new DataView(b);
        const area:Area=[1700,3441,2,1];
        v.setUint32(0,0x43445431);
        area.forEach((n,i)=>v.setUint32(4+i*4,n,true));
        new Uint8Array(b,20).set([0,5,220,1,16,92,17,5,43,122,1,251]);
        const pair=detailPair(b,area);
        expect([...pair.original]).toEqual([0,5,220,255,1,16,92,255]);
        expect([...pair.edited]).toEqual([17,5,43,255,122,1,251,255]);
        expect(()=>detailPair(b.slice(0,-1),area)).toThrow();
        expect(()=>detailPair(b,[1699,3441,2,1])).toThrow();
        v.setUint32(0,0);
        expect(()=>detailPair(b,area)).toThrow();
    });
});
