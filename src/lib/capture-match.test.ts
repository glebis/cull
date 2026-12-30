import { describe, expect, it } from 'vitest';
import { grade, fresh, restore, type Recipe } from './develop';
import { vignette, flat } from './adjustments';
import { type CaptureDraft, checkFraming, matchCaptureExposure, preferredReference } from './capture-match';

function ramp() {
    const width = 96, height = 72;
    const data = new Uint8ClampedArray(4 * width * height);
    for (let i = 0; i < width * height; i++) {
        const v = 12 + 164 * (i % width) / width;
        data.set([v, .92*v, .8*v, 255], i * 4);
    }
    return { data, width, height };
}
function reference(source: ReturnType<typeof ramp>, ev: number, draft: Recipe = fresh()) {
    const copy = fresh();
    copy.adjust.basic[2] = ev;
    copy.adjust.vignette = draft.adjust.vignette;
    const { width, height } = source;
    const data = source.data.slice();
    grade(data, copy, null);
    vignette(data, width, height, copy.adjust);
    return {data, width, height};
}

describe('Capture One exposure proposal', () => {
    it.each([-1.12, -0.55, 0.21, 0.8])('recovers %s EV from a preview, with no writes to the input', (ev) => {
        const src = ramp(), current = fresh();
        current.adjust.levels[0] = [3,0,222,0,255];
        current.adjust.points[0] = [[0,0],[90,30],[255,255]];
        current.crop = [10, 4, 0, 6];
        current.adjust.vignette = -1.2;
        const ref = reference(src, ev, current);
        const snapshot = JSON.stringify(current), pixels = src.data.slice(), target = ref.data.slice();
        const match = matchCaptureExposure(src, ref, current, .2, 'selected');
        expect(Math.abs(match.adjust.basic[2] - ev)).toBeLessThan(.03);
        expect(match.adjust.vignette).toBe(-1.2);
        expect(match.crop).toEqual(current.crop);
        expect(match.adjust.levels[0]).toEqual(flat());
        expect(match.adjust.points[0]).toBeNull();
        expect(match.captureReferenceId).toBe('selected');
        expect(restore(JSON.stringify(match))).toEqual(match);
        expect(JSON.stringify(current)).toBe(snapshot);
        expect(src.data.every((x,i) => x === pixels[i])).toBe(true);
        expect(ref.data.every((x,i) => x === target[i])).toBe(true);
    });

    it('uses the specific reference when JPEGs share a basename, skips missing saved targets', () => {
        const exports = [{id:'new',label:'Output/A/frame.jpg'},{id:'old',label:'Output/B/frame.jpg'}];
        const draft: CaptureDraft = fresh();
        expect(preferredReference(draft, exports)).toBe(0);
        expect(preferredReference(draft, [])).toBe(-1);
        draft.captureReferenceId = 'old';
        expect(preferredReference(draft, exports)).toBe(1);
        expect(preferredReference(draft, exports.slice(0,1))).toBe(-1);
    });

    it('guards wrong or insufficient samples and unrelated compositions', () => {
        const src = ramp(), ref = ramp(), fit = () => matchCaptureExposure(src,ref,fresh(),0,'id');
        expect(() => checkFraming(400,300,800,400)).toThrow(/aspect/);
        expect(() => checkFraming(400,300,0,0)).toThrow(/larger/);
        expect(() => checkFraming(11662,8752,1080,810)).not.toThrow();
        expect(fit).toThrow(/already close/);
        ref.data[3] = 0;
        expect(fit).toThrow(/Incomplete/);
        ref.data.set(src.data);
        for (let i=0; i<ref.data.length; i++) if(i%4!==3) ref.data[i] = 255-ref.data[i];
        expect(fit).toThrow(/Framing/);
        ref.data.fill(255);
        expect(fit).toThrow(/tonal detail/);
        ref.data = ref.data.slice(4);
        expect(fit).toThrow(/Invalid comparison/);
    });

    it('rejects extreme exposure shifts, unsupported recipes and invalid anchors', () => {
        const src = ramp(), r = fresh();
        expect(() => matchCaptureExposure(src,reference(src,-3),r,0,'test')).toThrow(/range/);
        expect(() => matchCaptureExposure(src,reference(src,-.5),r,NaN,'test')).toThrow(/Invalid/);
        expect(() => matchCaptureExposure(src,reference(src,-.5),r,0,'')).toThrow(/Invalid/);
        r.film = 'mono';
        expect(() => matchCaptureExposure(src,reference(src,-.5),r,0,'test')).toThrow(/unfiltered/);
    });
    it('matches deep shadows with an editable monotone curve and keeps endpoints', () => {
        const input = ramp();
        const draft = fresh();
        draft.adjust.vignette = -.8;
        const goal = fresh();
        goal.adjust.vignette = -.8;
        goal.adjust.points[0] = [[0,0],[32,13],[48,25],[80,68],[112,110],[160,160],[255,255]];
        const target = {...input,data:input.data.slice()};
        grade(target.data, goal, null);
        vignette(target.data,target.width,target.height,goal.adjust);
        const match = matchCaptureExposure(input,target,draft,0,'local');
        const curve = match.adjust.points[0];
        expect(curve?.[0]).toEqual([0,0]);
        expect(curve?.at(-1)).toEqual([255,255]);
        expect(curve!.every(([x,y],i) => Math.abs(x-y)<=32 && (i===0 ||
            (x>curve![i-1][0] && y>curve![i-1][1])))).toBe(true);
        const error = (r:Recipe) => {
            const out=input.data.slice();
            grade(out,r,null);
            vignette(out,input.width,input.height,r.adjust);
            return out.reduce((s,v,i)=>s+Math.abs(v-target.data[i]),0);
        };
        const before = restore(JSON.stringify(match));
        before.adjust.points[0]=null;
        expect(error(match)).toBeLessThan(.45*error(before));
        expect(matchCaptureExposure.bind(null,input,target,match,0,'local')).toThrow(/already close/);
        expect(draft.adjust.points[0]).toBeNull();
    });

    it('can match shadows without changing an already correct highlight exposure',()=>{
        const input = ramp();
        const target = {...input,data:input.data.slice()};
        for(let i=0;i<target.data.length;i++) if(i%4!==3 && target.data[i]<90)
            target.data[i]-=Math.round(20*Math.sin(Math.PI*target.data[i]/90));
        const matched = matchCaptureExposure(input,target,fresh(),0,'local');
        expect(matched.adjust.basic[2]).toBe(0);
        expect(matched.adjust.points[0]).not.toBeNull();
        expect(matched.captureReferenceId).toBe('local');
    });
});
