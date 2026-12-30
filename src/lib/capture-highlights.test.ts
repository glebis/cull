import { describe, expect, it } from 'vitest';
import { afterExposure, exposed, exposeSamples, header } from './capture-highlights';
import { fresh, restore } from './develop';
import { restoreCapture } from './capture-match';

describe('Session highlight roll-off', () => {
    it('keeps low values and a monotonic gradient above the old white point', () => {
        for (const x of [0, .1, .2, .4, .6, .8])
            expect(exposed(x, 1)).toBeCloseTo(x, 6);
        const codes = [.64, .68, .74, .83, .91, 1].map(x => exposed(x, 2.75));
        expect(codes[0]).toBeGreaterThan(.9);
        expect(codes[5]).toBeLessThan(1);
        expect(codes[5] - codes[0]).toBeGreaterThan(.04);
        expect(codes.every((x, i) => i === 0 || x > codes[i - 1])).toBe(true);
    });
    it('never applies exposure twice and does not mutate the recipe', () => {
        const r = fresh();
        r.adjust.basic[2] = -.39;
        expect(afterExposure(r).adjust.basic[2]).toBe(0);
        expect(r.adjust.basic[2]).toBe(-.39);
        const sample = new Uint8ClampedArray([170,200,215,100]);
        exposeSamples(sample, 2.75 * 2 ** -.39);
        expect(sample[0]).toBeLessThan(sample[1]);
        expect(sample[1]).toBeLessThan(sample[2]);
        expect(sample[3]).toBe(100);
        for (const captureBase of ['srgb16-v1','srgb16-highlight-v2'])
            expect(restoreCapture(JSON.stringify({ ...r, captureBase })).captureBase).toBe(captureBase);
    });
    it('recognizes a 2048px Develop source and keeps existing recipes unchanged', () => {
        expect(restore(JSON.stringify(fresh())).libRawHighlights).toBeUndefined();
        for(const libRawHighlights of [false,true]) {
            const data=JSON.stringify({...fresh(),libRawHighlights});
            expect(restore(data).libRawHighlights).toBe(libRawHighlights);
        }
        expect(()=>restore(JSON.stringify({...fresh(),libRawHighlights:1}))).toThrow();
        const raw=new ArrayBuffer(28+2048*6),h=new DataView(raw);
        h.setUint32(0,11662,true);h.setUint32(4,8752,true);
        h.setUint32(8,0x484c4432);
        h.setUint32(12,2048,true);h.setUint32(16,1,true);h.setFloat64(20,2,true);
        expect(header(raw,true).width).toBe(2048);
        h.setUint32(12,2049,true);
        expect(()=>header(raw,true)).toThrow();
    });
    it('validates version, byte count and gain before reading RGB16', () => {
        const raw = new ArrayBuffer(34), h = new DataView(raw);
        for (const i of [0, 4, 12, 16]) h.setUint32(i, 1, true);
        h.setUint32(8, 0x484c4432);
        h.setFloat64(20, 1.5, true);
        h.setUint16(28, 34567, true);
        expect(header(raw, true).pixels?.[0]).toEqual(34567);
        expect(() => header(raw, false)).toThrow();
        expect(() => header(raw.slice(0, 33), true)).toThrow();
        h.setFloat64(20, Infinity, true);
        expect(() => header(raw, true)).toThrow();
    });
});
