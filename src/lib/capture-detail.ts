// Coordinates are in the uncropped active area, just like Heal and masks.
// The camera crop is rounded once, using the same rule as Frame::crop.
export type Area = [number, number, number, number];
export function activeCrop(w: number, h: number, [l, t, r, b]: number[]): Area {
    return [Math.round(w*l/100), Math.round(h*t/100),
        Math.round(w*(1-(l+r)/100)), Math.round(h*(1-(t+b)/100))];
}

// At high display scales request only a bounded window. The canvas is
// sized to the returned raster, never stretched to fill a larger slot.
export function detailArea(w: number, h: number, current: number[], original: number[],
    focus: { x:number; y:number; scale:number }, view: [number, number]): Area {
    const [x,y,a,b] = activeCrop(w,h,current);
    const [l,t,c,d] = activeCrop(w,h,original);
    const left=Math.max(x,l), top=Math.max(y,t);
    const width=Math.min(Math.floor(view[0]),1600,Math.min(x+a,l+c)-left);
    const height=Math.min(Math.floor(view[1]),1000,Math.min(y+b,t+d)-top);
    if (!(width>=1 && height>=1)) throw Error('This area is outside the common crop.');
    const align=(n:number,lo:number,hi:number)=>Math.max(lo,Math.min(Math.round(n),hi));
    return [align(w*(focus.x+focus.scale/2)-width/2,left,Math.min(x+a,l+c)-width),
        align(h*(focus.y+focus.scale/2)-height/2,top,Math.min(y+b,t+d)-height),width,height];
}

export function detailPair(buffer:ArrayBuffer, area:Area) {
    const [,,width,height]=area;
    if (buffer.byteLength!==20+width*height*6) throw Error('Incomplete master detail.');
    const meta=new DataView(buffer);
    if (meta.getUint32(0)!==0x43445431 || area.some((n,i)=>meta.getUint32(4+4*i,true)!==n)) {
        throw Error('The rendered area changed. Try again.');
    }
    const p=new Uint8Array(buffer);
    let at=20;
    function rgba() {
        const out=new Uint8ClampedArray(width*height*4);
        for(let i=0;i<out.length;i+=4) {
            out[i]=p[at++]; out[i+1]=p[at++]; out[i+2]=p[at++]; out[i+3]=255;
        }
        return out;
    }
    return { original:rgba(), edited:rgba() };
}
