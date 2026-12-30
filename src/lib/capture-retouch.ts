// User-approved Cull adjustments. We sample imported, full-frame mask anchors in
// sensor coordinates before mapping the crop to preview pixels. No face identity.
import { coverage, projection } from './retouch';
import type {CaptureDraft} from './capture-match';

export type Grid = {rect:number[]; alpha:number[]};
export type LocalMasks = {
    teeth: Grid|null;
    skin: Grid|null;
    amounts:number[];
    source:string;
};

const width=11648, height=8736, stride=182, rows=137, step=64;
// A 4:3 inspection window shared by all three GFX100 previews. A face mask
// can include the whole neck, so framing its entire extent would barely zoom.
// Keep the same centre when switching between cropped and uncropped views.
export function inspectionWindow(rect: number[], crop: number[], referenceCrop: number[]) {
    const [left,top,w,h]=rect;
    const [l,t,r,b]=crop.map((n,i)=>Math.max(n,referenceCrop[i])/100);
    const x0=Math.max(l,left/width), y0=Math.max(t,top/height);
    const x1=Math.min(1-r,(left+w)/width), y1=Math.min(1-b,(top+h)/height);
    if (x1<=x0 || y1<=y0) return null;
    const scale=Math.min(0.44*Math.min(1-l-r,1-t-b),1.35*Math.max(x1-x0,y1-y0));
    return {
        x:Math.min(1-r-scale,Math.max(l,(x0+x1-scale)/2)),
        y:Math.min(1-b-scale,Math.max(t,(y0+y1-scale)/2)),
        scale
    };
}

function at(mask:Grid, x:number, y:number) {
    const [l,t,w,h]=mask.rect;
    if (x<l || y<t || x>=l+w || y>=t+h) return 0;
    const i=Math.floor(x/step),j=Math.floor(y/step);
    const fx=x/step-i,fy=y/step-j;
    const a=mask.alpha, k=Math.min(stride-1,i+1);
    const row=(v:number)=>a[v*stride+i]*(1-fx)+a[v*stride+k]*fx;
    return (row(j)*(1-fy)+row(Math.min(rows-1,j+1))*fy)/255;
}

export function checkedMasks(m:LocalMasks|null, w:number, h:number, edit?:CaptureDraft['captureRetouch']) {
    if (!m && !edit) return;
    if (!m || w!==width || h!==height || (edit && (m.source!==edit.source ||
            (!m.teeth && !!(edit.amounts[0]||edit.amounts[1]||edit.protectLips||edit.enamelDetail)) || (!m.skin && !!edit.amounts[2]))) ||
        !/^[a-f0-9]{64}$/.test(m.source) || (!m.skin && !m.teeth) ||
        m.amounts.length!==4 || m.amounts.some(x=>!Number.isFinite(x)||x<0||x>100))
        throw Error('Review local adjustments. The saved mask or active area has changed.');
    for (const g of [m.skin,m.teeth]) if (g) {
        const [l,t,w,h]=g.rect;
        if (g.rect.length!==4 || g.rect.some(v=>!Number.isInteger(v)||v<0) || w*h===0 ||
            l+w>width || t+h>height || g.alpha.length!==rows*stride ||
            g.alpha.some(v=>!Number.isInteger(v)||v<0||v>255))
            throw Error('Invalid local mask. Reimport to verify.');
    }
    return m;
}

function skinField(p:Uint8ClampedArray,w:number,h:number,nx:number,ny:number) {
    const luma=new Float32Array(nx*ny), delta=luma.slice();
    for(let y=0;y<ny;y++) for(let x=0;x<nx;x++) {
        const x0=Math.floor(x*w/nx), x1=Math.floor((x+1)*w/nx);
        const y0=Math.floor(y*h/ny), y1=Math.floor((y+1)*h/ny);
        let sum=0;
        for(let j=y0;j<y1;j++) for(let i=x0;i<x1;i++) {
            const k=4*(j*w+i);
            sum+=.2126*p[k]+.7152*p[k+1]+.0722*p[k+2];
        }
        luma[y*nx+x]=sum/((x1-x0)*(y1-y0)*255);
    }
    for(let y=0;y<ny;y++) for(let x=0;x<nx;x++) {
        let sum=0, total=0;
        for(let j=Math.max(0,y-2);j<=Math.min(ny-1,y+2);j++)
            for(let i=Math.max(0,x-2);i<=Math.min(nx-1,x+2);i++){
                const d=luma[j*nx+i]-luma[y*nx+x];
                const weight=1/(1+((x-i)**2+(y-j)**2)/4+(d*14)**2);
                sum+=weight*d; total+=weight;
            }
        delta[y*nx+x]=Math.min(.04,Math.max(-.04,1.8*sum/total));
    }
    return (u:number,v:number)=>{
        const x=Math.min(nx-1,Math.max(0,u*nx-.5)),y=Math.min(ny-1,Math.max(0,v*ny-.5));
        const i=Math.floor(x), j=Math.floor(y), fx=x-i, fy=y-j;
        const row=(r:number)=>delta[r*nx+i]*(1-fx)+delta[r*nx+Math.min(i+1,nx-1)]*fx;
        return row(j)*(1-fy)+row(Math.min(j+1,ny-1))*fy;
    };
}

// Mirror capture_masks.rs in encoded sRGB. Taper gently at color boundaries.
function smooth(lo:number,hi:number,v:number) {
    const x=Math.min(1,Math.max(0,(v-lo)/(hi-lo)));
    return x*x*(3-2*x);
}

// The 1600 px preview already averages 7–8 native pixels on each axis.
// The master samples that footprint for the added contrast only (guided_offset).
// Match the native mask in capture_masks.rs. Test the original hue before
// desaturation, then expand the remaining near-white luma differences. A
// common integer offset preserves RGB differences, including at the shoulder.
function enamelWeight(p:Uint8ClampedArray,k:number,lum:number,coverage:number) {
    const red=(p[k]-p[k+1])/255;
    const span=(Math.max(p[k],p[k+1],p[k+2])-Math.min(p[k],p[k+1],p[k+2]))/255;
    return smooth(0,.35,coverage)*smooth(.69,.85,lum/255)*
        (1-smooth(.05,.12,red))*(1-smooth(.10,.19,span));
}

function enamelContrast(p:Uint8ClampedArray,k:number,amount:number) {
    const y=(.2126*p[k]+.7152*p[k+1]+.0722*p[k+2])/255;
    const delta=.55*(y-.972);
    const shift=255*delta/Math.sqrt(1+(delta/.04)**2);
    const low=Math.min(p[k],p[k+1],p[k+2]), high=Math.max(p[k],p[k+1],p[k+2]);
    const change=amount*Math.max(-Math.floor(low/2),Math.min(shift,Math.floor((255-high)/2)));
    const step=Math.sign(change)*Math.round(Math.abs(change));
    for(let i=k;i<k+3;i++)p[i]+=step;
}

export function paintRetouch(p:Uint8ClampedArray,w:number,h:number,draft:CaptureDraft,m?:LocalMasks,overlay=false,lighting?:Uint8ClampedArray) {
    const edit=draft.captureRetouch;
    if ((!edit || edit.disabled) && !overlay) return;
    if (lighting && lighting.length!==p.length) throw Error('Mismatched skin reference.');
    if (!m || (edit && m.source!==edit.source)) throw Error('Retouch mask unavailable.');
    const [desat,bright,skin,opacity]=(edit?.amounts??m.amounts).map(x=>x/100);
    const enamelDetail=(edit?.enamelDetail??0)/100;
    const [l,t,r,b]=draft.crop;
    const x0=Math.round(width*l/100), y0=Math.round(height*t/100);
    const dw=Math.round(width*(1-(l+r)/100)), dh=Math.round(height*(1-(b+t)/100));
    const cuts=edit?.cuts?.length
        ? coverage(w,h,projection(width*w/dw,height*h/dh,(width/2-x0)*w/dw,(height/2-y0)*h/dh),edit.cuts,true)
        : null;
    const field=skin && m.skin && !overlay ? skinField(lighting??p,w,h,Math.min(w,Math.ceil(dw/step)),Math.min(h,Math.ceil(dh/step))) : null;
    for(const mask of [m.teeth,m.skin]){
        if(!mask)continue;
        const [left,top,rw,rh]=mask.rect;
        const x1=Math.max(0,Math.floor((left-x0)*w/dw)), y1=Math.max(0,Math.floor((top-y0)*h/dh));
        const x2=Math.min(w,Math.ceil((left+rw-x0)*w/dw)), y2=Math.min(h,Math.ceil((top+rh-y0)*h/dh));
        for(let y=y1;y<y2;y++)for(let x=x1;x<x2;x++){
            const u=(x+.5)/w,v=(y+.5)/h;
            const sx=x0+Math.floor(u*dw),sy=y0+Math.floor(v*dh);
            let a=at(mask,sx,sy);
            if(cuts) a*=cuts[y*w+x]/255;
            if(!a)continue;
            const k=(y*w+x)*4;
            const coverage=a;
            let response=.55;
            if(mask===m.teeth && (!edit || edit.protectLips)){
                const yellow=(p[k+1]-p[k+2])/255;
                const red=(p[k]-p[k+1])/255-1.5*yellow;
                a*=1-smooth(.04,.22,red);
                if(!a)continue;
                response+=.45*smooth(.01,.08,yellow);
            }
            if(overlay){
                p[k]+=a*.7*(255-p[k]); p[k+1]+=a*.7*(75-p[k+1]); p[k+2]+=a*.7*(86-p[k+2]); continue;
            }
            const lum=.2126*p[k]+.7152*p[k+1]+.0722*p[k+2];
            const fade=mask===m.teeth?a*opacity*desat*response:0;
            const lift=mask===m.teeth?a*opacity*bright*2*lum*(1-lum/255)/(1+2*bright*lum/255):
                field?a*opacity*skin*255*field(u,v):0;
            if(mask!==m.teeth){
                // As in capture_masks.rs, quantize once and guard all three channels together.
                const low=Math.min(p[k],p[k+1],p[k+2]), high=Math.max(p[k],p[k+1],p[k+2]);
                const step=Math.max(Math.min(0,1-low),Math.min(Math.max(0,254-high),Math.round(lift)));
                for(let i=k;i<k+3;i++)p[i]+=step;
                continue;
            }
            const texture=enamelDetail>0 && !(m.skin && at(m.skin,sx,sy)>0)
                ? enamelDetail*opacity*a*enamelWeight(p,k,lum,coverage) : 0;
            for(let i=k;i<k+3;i++)p[i]+=fade*(lum-p[i])+lift;
            if(texture>0)enamelContrast(p,k,texture);
        }
    }
}
