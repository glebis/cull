import { clamp } from './adjustments';
import type { Sample } from './capture-match';

// A bounded display-referred correction, learned from the chosen local export.
// Store only a small transform. No JPEG pixels, landmarks or skin data in recipes.
export type CaptureColor = {
    version: 1;
    red: number[];
    blue: number[];
    mix: number;
};
export function checkColor(c: CaptureColor | undefined) {
    if (c === undefined) return;
    if (!c || c.version !== 1 || !Number.isInteger(c.mix) || c.mix < 0 || c.mix > 100 ||
        [c.red, c.blue].some(v => !Array.isArray(v) || v.length !== 6 ||
            v.some(t => !Number.isFinite(t) || Math.abs(t) > 0.6)))
        throw Error('Unsupported or invalid color match.');
}
const yOf = (r: number, g: number, b: number) => .2126*r + .7152*g + .0722*b;
const cap = (v: number) => Math.min(.09,Math.max(-.09,v));

// Fit changes to R-G and B-G. Hold encoded luma constant at the blend step.
// Base: gentle neutral correction plus chroma gain and hue, varying with luma.
function delta(a: number[], y: number, u: number, v: number) {
    return cap(a[0]*y + a[1]*(4*y*(1-y)) + 4*(u*(a[2]+a[3]*y) + v*(a[4]+a[5]*y)));
}

export function paintColor(bytes: Uint8ClampedArray, correction?: CaptureColor) {
    checkColor(correction);
    if (!correction?.mix) return;
    const {red, blue, mix} = correction;
    for (let i=0; i<bytes.length; i+=4) {
        const r=bytes[i]/255, g=bytes[i+1]/255, b=bytes[i+2]/255, y=yOf(r,g,b);
        const k=2.55*mix*clamp(y*14)*clamp((1-y)*14);
        const dr=k*delta(red,y,r-g,b-g), db=k*delta(blue,y,r-g,b-g), dg=-.2126*dr-.0722*db;
        bytes[i]+=dr+dg;
        bytes[i+1]+=dg;
        bytes[i+2]+=db+dg;
    }
}

function solve(rows: Float64Array[]) {
    // Ridge regression keeps near-neutral or low-gamut images well conditioned.
    for (let k=0; k<6; k++) {
        const pivot=rows[k][k];
        if (!Number.isFinite(pivot) || pivot<1e-8) return;
        for (let j=k; j<8; j++) rows[k][j] /= pivot;
        for (let i=0; i<6; i++) {
            if (i===k) continue;
            const f=rows[i][k];
            for (let j=k; j<8; j++) rows[i][j] -= f*rows[k][j];
        }
    }
    const candidate: CaptureColor = {
        version:1, red:rows.map(r=>r[6]), blue:rows.map(r=>r[7]), mix:100
    };
    try { checkColor(candidate); return candidate; } catch { return; }
}

export const held=(x:number,y:number)=>((x>>3)+3*(y>>3))%5===0;

// The exposure match has already checked framing and the unclipped source.
// Hold out spatial blocks, avoid strongly different details, never train on a face ROI.
export function fitColor(sample: Sample, target: Sample): CaptureColor | undefined {
    const {data:a,width,height}=sample, b=target.data;
    if (a.length!==b.length || a.length!==4*width*height || width!==target.width ||
        height!==target.height || width<24 || height<24 || width>240 || height>240) return;
    const rows=Array.from({length:6},()=>new Float64Array(8));
    const hold:number[]=[];
    let mass=0;
    for (let j=0; j<height; j++) for (let i=0; i<width; i++) {
        const p=4*(j*width+i);
        const r=a[p]/255, g=a[p+1]/255, s=a[p+2]/255, y=yOf(r,g,s);
        const rr=b[p]/255, gg=b[p+1]/255, ss=b[p+2]/255, yy=yOf(rr,gg,ss);
        if (Math.min(y,yy)<.04 || Math.max(y,yy)>.96 || a[p+3]!==255 || b[p+3]!==255) continue;
        if (held(i,j)) { hold.push(p); continue; }
        const u=r-g, v=s-g, du=rr-gg-u, dv=ss-gg-v;
        const w=1/(1+((y-yy)/.045)**2+(du/.11)**2+(dv/.11)**2);
        const f=[y,4*y*(1-y),4*u,4*u*y,4*v,4*v*y,du,dv];
        for (let k=0;k<6;k++)
            for (let t=0;t<8;t++) rows[k][t]+=w*f[k]*f[t];
        mass+=w;
    }
    if (mass<200 || hold.length<80) return;
    for (let k=0;k<6;k++) rows[k][k]+=.0025*mass;
    const fit=solve(rows);
    if (!fit) return;
    const out=a.slice();
    paintColor(out,fit);
    const error=(bytes:Uint8ClampedArray)=> {
        let sum=0;
        for (const i of hold) {
            const dg=bytes[i+1]-b[i+1];
            sum+=Math.abs(bytes[i]-b[i]-dg)+Math.abs(bytes[i+2]-b[i+2]-dg);
        }
        return sum/hold.length;
    };
    const before=error(a);
    return error(out)<before-Math.max(.35,before*.025) ? fit : undefined;
}
