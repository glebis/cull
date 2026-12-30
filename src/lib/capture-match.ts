import { checkStrokes, hasWork, type Retouch, type Stroke } from './retouch';
import { afterExposure, exposeSamples } from './capture-highlights';
import { checkColor, fitColor, held, type CaptureColor } from './capture-color';
import { flat, vignette, type Point } from './adjustments';
import { grade, identity, restore, type Recipe } from './develop';

export type CaptureDraft = Recipe & {
    captureBase?: 'srgb16-v1' | 'srgb16-highlight-v2';
    captureReferenceId?: string;
    captureColor?: CaptureColor;
    captureBrushGuard?: boolean;
    captureRetouch?: { source: string; amounts: number[]; protectLips?: boolean; enamelDetail?: number; disabled?: boolean; cuts?: Stroke[] };
};

export function restoreCapture(text:string) {
    const draft:CaptureDraft = restore(text);
    if (draft.captureBase!==undefined && draft.captureBase!=='srgb16-v1' && draft.captureBase!=='srgb16-highlight-v2') throw Error('Unsupported render version.');
    if ((draft.captureBrushGuard!==undefined && typeof draft.captureBrushGuard!=='boolean') ||
        (draft.captureBrushGuard && !draft.retouch?.strokes.length))
        throw Error('Invalid local exposure guard.');
    checkColor(draft.captureColor);
    if (draft.captureColor && !draft.captureReferenceId) throw Error('Color match has no reference.');
    if (draft.captureRetouch) {
        const {source, amounts, protectLips, enamelDetail, cuts, disabled} = draft.captureRetouch;
        if (cuts !== undefined) checkStrokes(cuts);
        if ((disabled!==undefined && typeof disabled!=='boolean') ||
            (protectLips!==undefined && typeof protectLips!=='boolean') ||
            (enamelDetail!==undefined && (!Number.isFinite(enamelDetail)||enamelDetail<0||enamelDetail>100)) ||
            !/^[a-f0-9]{64}$/.test(source) || !Array.isArray(amounts) ||
            amounts.length!==4 || amounts.some(x=>!Number.isFinite(x)||x<0||x>100))
            throw Error('Invalid local adjustments.');
    }
    return draft;
}
// Preserve existing Session drafts byte-for-byte until the local light
// itself is edited. Healing and mask exclusions must not upgrade it.
export function setCaptureWork(draft: CaptureDraft, work: Retouch) {
    if (!work.strokes.length) delete draft.captureBrushGuard;
    else if (draft.retouch?.ev !== work.ev ||
        JSON.stringify(draft.retouch.strokes) !== JSON.stringify(work.strokes)) {
        draft.captureBrushGuard = true;
    }
    if (hasWork(work)) draft.retouch = work;
    else delete draft.retouch;
}

// A color match may darken one channel when an iris is lifted. Compare
// with the same crop and same repairs, before the exposure strokes, as
// in capture_pixels.rs. The fourth channel is canvas alpha.
export function guardLight(p: Uint8ClampedArray, base: Uint8ClampedArray, ev: number) {
    if (p.length !== base.length || p.length%4) throw Error('Local exposure preview changed size.');
    if (!ev) return;
    for (let i=0; i<p.length; i+=4) {
        for(let j=i; j<i+3; j++) p[j] = ev>0 ? Math.max(p[j],base[j]) : Math.min(p[j],base[j]);
    }
}

export type Reference = { id: string; label: string };
export type Sample = Pick<ImageData, 'data' | 'width' | 'height'>;
export const MATCH_SIZE = 240;

// A saved recipe stays usable even if its historical JPEG leaves Output. Do
// not silently compare it with a replacement that happens to have the same name.
export function preferredReference(draft: CaptureDraft, exports: Reference[]) {
    if (!draft.captureReferenceId) return exports.length ? 0 : -1;
    return exports.findIndex(x => x.id === draft.captureReferenceId);
}

export function checkFraming(w: number, h: number, refW: number, refH: number) {
    if (![w, h, refW, refH].every(n => Number.isFinite(n) && n >= 24))
        throw Error('A larger preview is needed to match exposure.');
    if (Math.abs((w / h) / (refW / refH) - 1) > 0.03)
        throw Error('Different aspect ratios. Check the crop or choose another JPEG.');
}

// Display-referred luma for comparing decoded sRGB previews, not sensor levels.
const percentiles = [0.65, 0.80, 0.90, 0.95, 0.98, 0.99];
function luma(data: Uint8ClampedArray, i: number) {
    return 0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2];
}

function distribution(data: Uint8ClampedArray) {
    const bins = new Uint32Array(256);
    for (let i = 0; i < data.length; i += 4) bins[Math.round(luma(data, i))]++;
    return percentiles.map(p => {
        let count = 0;
        return bins.findIndex(n => (count += n) >= data.length / 4 * p);
    });
}

// A history link identifies the original, not necessarily the same composition.
// Reject flat, unrelated or substantially reframed previews before fitting.
function checkPair(source: Sample, target: Sample) {
    const { width, height, data } = source;
    checkFraming(width, height, target.width, target.height);
    if (![width, height].every(n => Number.isInteger(n) && n <= MATCH_SIZE)
        || target.width !== width || target.height !== height
        || data.length !== width * height * 4 || data.length !== target.data.length)
        throw Error('Invalid comparison samples.');
    let sx = 0, sy = 0, xx = 0, yy = 0, xy = 0;
    for (let i = 0; i < data.length; i += 4) {
        if (data[i+3] !== 255 || target.data[i+3] !== 255)
            throw Error('Incomplete preview. Reopen this frame.');
        const x = luma(data, i), y = luma(target.data, i);
        sx += x; sy += y; xx += x*x; yy += y*y; xy += x*y;
    }
    const n = width * height;
    const vx = xx - sx*sx/n, vy = yy - sy*sy/n;
    if (Math.min(vx, vy) < n * 16)
        throw Error('Too little tonal detail. Adjust exposure manually.');
    if ((xy - sx*sy/n) / Math.sqrt(vx*vy) < 0.65)
        throw Error('Framing differs too much. Check the crop or choose another JPEG.');
}

// The Session renderer already evaluates editable RGB points before vignette.
// Estimate the curve there. Undo the vignette only on a temporary reference.
// Reserve the same spatial blocks for checking this proposal and its color fit.
function gradeSample(pixels: Uint8ClampedArray, recipe: Recipe, gain?: number) {
    if (gain) exposeSamples(pixels, gain * 2 ** recipe.adjust.basic[2]);
    grade(pixels, gain ? afterExposure(recipe) : recipe, null);
}
function toneCurve(source: Sample, target: Sample, base: CaptureDraft, gain?: number): Point[] | null {
    const { width, height } = source;
    const a=source.data.slice(), b=target.data.slice();
    gradeSample(a,base,gain);
    vignette(b,width,height,{...base.adjust,vignette:-(base.adjust.vignette??0)});
    const src=new Uint32Array(256), dst=new Uint32Array(256);
    let count=0;
    for(let y=0;y<height;y++) for(let x=0;x<width;x++) {
        if (held(x,y)) continue;
        const i=4*(y*width+x);
        src[Math.round(luma(a,i))]++;
        dst[Math.round(luma(b,i))]++;
        count++;
    }
    function percentile(hist:Uint32Array, k:number) {
        let n=0;
        return hist.findIndex(v=>(n+=v)*100>=k*count);
    }
    const pairs = Array.from({length:99},(_,i)=>[percentile(src,i+1),percentile(dst,i+1)]);
    if (pairs[95][0]-pairs[3][0]<36 || pairs[95][1]-pairs[3][1]<36) return null;
    const points:Point[]=[[0,0]];
    // Smooth displacement in a triangular window. Leave unsupported knots
    // near the identity. Both passes bound slope and keep black and white.
    for(let x=16;x<=240;x+=16) {
        let sum=0, weight=.25;
        for(const [u,v] of pairs) {
            const w=Math.max(0,1-Math.abs(x-u)/32);
            weight+=w;
            sum+=w*(v-u);
        }
        const y=x+Math.round(Math.max(-32,Math.min(32,sum/weight)));
        const prev=points.at(-1)![1];
        points.push([x,Math.min(prev+28,Math.max(prev+5,y))]);
    }
    points.push([255,255]);
    for(let i=points.length-2;i>0;i--) {
        const next=points[i+1][1];
        points[i][1]=Math.min(next-5,Math.max(next-28,points[i][1]));
    }
    return points.some(([x,y])=>Math.abs(x-y)>=3) ? points : null;
}

function heldLuma(source:Sample,target:Sample) {
    let count=0, error=0;
    for(let y=0;y<source.height;y++) for(let x=0;x<source.width;x++) {
        if (!held(x,y)) continue;
        const i=4*(y*source.width+x);
        error+=Math.abs(luma(source.data,i)-luma(target.data,i));
        count++;
    }
    return error/Math.max(1,count);
}

// The full image is decoded once by the viewer. Run the same grade + vignette
// as its actual preview on the small, already cropped, ungraded source.
export function matchCaptureExposure(
    source: Sample, target: Sample, draft: CaptureDraft, importedEv: number, referenceId: string, gain?: number
): CaptureDraft {
    checkPair(source, target);
    if (!referenceId || !Number.isFinite(importedEv) || Math.abs(importedEv) > 4)
        throw Error('Invalid reference or exposure.');
    const next = restoreCapture(JSON.stringify(draft));
    delete next.captureColor;
    if (next.film !== 'off' || next.lut || next.fujiLut || next.look !== 'off')
        throw Error('Use an unfiltered draft for exposure matching.');
    const goal = distribution(target.data);
    const pixels = source.data.slice();
    // ImageData.width and .height are WebIDL getters. Spreading ImageData drops them.
    const view={width:source.width,height:source.height,data:pixels};
    function residual(recipe: Recipe) {
        pixels.set(source.data);
        gradeSample(pixels, recipe, gain);
        vignette(pixels, source.width, source.height, recipe.adjust);
        const q = distribution(pixels);
        let signed = 0, absolute = 0;
        q.forEach((v, i) => {
            signed += v - goal[i];
            absolute += Math.abs(v - goal[i]);
        });
        return { signed, error: absolute / q.length };
    }
    const before = residual(next);
    const beforeHeld = heldLuma(view,target);
    // C1's white input and style curve can clip the LibRaw preview. Make the
    // replacement explicit in the UI and only apply it to a proposed copy.
    next.adjust.levels[0] = flat();
    next.adjust.points[0] = null;
    next.curves[0] = identity();
    let low = Math.max(-4, importedEv - 1.5);
    let high = Math.min(4, importedEv + 1.5);
    for (let i = 0; i < 10; i++) {
        const ev = (low + high) / 2;
        next.adjust.basic[2] = ev;
        const { signed } = residual(next);
        if (signed === 0) { low = high = ev; break; }
        if (signed > 0) high = ev;
        else low = ev;
    }
    next.adjust.basic[2] = Math.round((low + high) * 50) / 100;
    const after = residual(next);
    const improved = after.error < before.error;
    if (improved && Math.abs(after.signed) / goal.length > 10)
        throw Error('Outside the matching range. Check the crop or adjust manually.');

    // A reference can have identical highlights yet much darker shadows.
    // Propose changes only if the held regions improve with the full pipeline.
    if (!improved && before.error <= 2 && !draft.adjust.points[0] &&
        draft.adjust.levels[0].join()===flat().join()) {
        next.adjust.basic[2]=draft.adjust.basic[2];
        residual(next);
    }
    const baseError = heldLuma(view,target);
    const points = toneCurve(source,target,next,gain);
    let accepted = false;
    if (points && Math.abs(after.signed) / goal.length <= 10) {
        next.adjust.points[0]=points;
        const check = residual(next);
        const limit = Math.min(beforeHeld,baseError);
        accepted = check.error <= after.error + 2 && heldLuma(view,target) < limit-Math.max(.85,limit*.05);
        if (!accepted) next.adjust.points[0]=null;
    }
    const proposal = improved || accepted ? next : restoreCapture(JSON.stringify(draft));
    if (!accepted) residual(proposal);
    const color=fitColor(view,target);
    if (!improved && !accepted) {
        if (draft.captureReferenceId===referenceId && (draft.captureColor?.mix===100 || !color))
            throw Error('Match already close. No change needed.');
        if (before.error > 2)
            throw Error('No closer exposure found. Try adjusting manually.');
        if (!color) throw Error('Exposure already close. No change needed.');
    }
    if (color) proposal.captureColor=color;
    proposal.captureReferenceId = referenceId;
    return proposal;
}
