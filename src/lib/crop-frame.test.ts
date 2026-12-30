import { describe, it, expect } from 'vitest';
import { centered, cropPixels, lockedFrame } from './crop-frame';
import { fresh, restore } from './develop';

describe('Develop crop geometry', () => {
    it('keeps the photographer’s framing when switching proportions', () => {
        const frame = [12,8,48,42];
        const first = centered(1200,900,1,frame);
        const [l,t,r,b] = first;
        expect((100-l-r)/(100-t-b)).toBeCloseTo(3/4,5);
        expect((100-l-r)*(100-t-b)).toBeCloseTo(40*50,2);
        expect((100+l-r)/2).toBeCloseTo(32,5);
        expect((100+t-b)/2).toBeCloseTo(33,5);
        // Cycling between ratios must not shrink the crop indefinitely.
        expect(centered(1200,900,16/15,first)).toEqual(frame);
        expect(frame).toEqual([12,8,48,42]);
    });
    it('clamps the center to the nearest valid point and fits a complete frame', () => {
        expect(centered(400,300,1,[0,0,0,0])).toEqual([12.5,0,12.5,0]);
        const [l,t,r,b] = centered(400,300,4/5,[0,80,70,0]);
        expect(b).toBe(0);
        expect((100-l-r)/(100-t-b)).toBeCloseTo(.6,5);
        expect((100+l-r)/2).toBeCloseTo(15,5);
        for(const s of [[5,0,90,90],[0,0,95,95],[0,70,90,0],[40,40,40,40],[0,0,0,0]]) {
            for(const a of [4/5,3/2,2/3,1,16/9,9/16,5/4,4/3]) {
                const [x,y,z,w] = centered(11662,8752,a,s);
                expect(Math.min(x,y,z,w)).toBeGreaterThanOrEqual(0);
                expect(Math.max(x+z,y+w)).toBeLessThanOrEqual(95.000001);
                expect((100-x-z)/(100-y-w)*11662/8752).toBeCloseTo(a,4);
            }
        }
    });
    it('fits saved locked ratios exactly like the native master during display and retouch', () => {
        const r={...fresh(),crop:[10,20,0,10],cropAspect:4/5};
        const inside=lockedFrame(400,300,r);
        expect(inside).toEqual([34,20,24,10]);
        expect(lockedFrame(400,300,{...r,crop:inside})).toEqual(inside);
        expect(cropPixels(400,300,r)).toEqual({x:136,y:60,w:168,h:210});
        expect(cropPixels(300,400,{...r,cropAspect:2})).toEqual({x:30,y:153,w:270,h:135});
        expect(cropPixels(400,300,{...r,cropAspect:undefined})).toEqual({x:40,y:60,w:360,h:210});
    });
    it('keeps Original distinct from a free or contradictory aspect', () => {
        const r={...fresh(),cropOriginal:true};
        expect(restore(JSON.stringify(r))).toEqual(r);
        for(const invalid of [{...r,cropOriginal:1},{...r,cropAspect:1}])
            expect(()=>restore(JSON.stringify(invalid))).toThrow();
    });
});
