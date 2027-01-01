import {it,expect} from 'vitest';
import {fresh,restore} from './develop';
import {turnFrame} from './portrait-turn';
import {masterJob} from './develop-master';

for (const [turns,margins] of [[1,[4,1,2,3]],[2,[3,4,1,2]],[3,[2,3,4,1]]] as const) {
    it('turns the crop with the portrait, persists and exports '+turns,()=>{
        const r=fresh();
        r.angle=1.5;r.adjust.basic[2]=.75;r.crop=[1,2,3,4];r.cropAspect=2;
        const before=structuredClone(r);
        turnFrame(r,turns);
        expect(r).toEqual({...before,turns,crop:margins,cropAspect:turns%2?.5:2});
        const saved=restore(JSON.stringify(r));
        expect(saved.turns).toBe(turns);
        const job=masterJob(saved,{route:'jpeg',lens:false,highlights:false,format:'jpg',quality:90,
            target:null,fill:false,position:[50,50],upscale:false,print:false});
        expect(job).toMatchObject({turns,crop:margins,crop_aspect:r.cropAspect,angle:1.5});
        turnFrame(r,4-turns);
        expect(r).toEqual(before);
    });
}
it('rejects invalid turns without modifying the recipe',()=>{
    const r=fresh();
    for(const n of [0,4,.5,NaN]) expect(()=>turnFrame(r,n)).toThrow();
    expect(r).toEqual(fresh());
});
