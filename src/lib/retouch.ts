// Coordinates live on the uncropped source. An edit never stores a preview
// size, filename or donor pixels. Mirror commands/retouch.rs in the master.
export type Pin = [number, number];
export type Stroke = { add: boolean; radius: number; points: Pin[] };
export type Spot = { from: Pin; to: Pin; radius: number; mix: number };
export type Retouch = { v: 1; ev: number; strokes: Stroke[]; heals: Spot[] };
export type LocalEdits = { work: Retouch; cuts: Stroke[] };
export const emptyWork = (): Retouch => ({ v: 1, ev: .35, strokes: [], heals: [] });
export const hasWork = (r?: Retouch) => !!r && (r.strokes.length > 0 || r.heals.length > 0);
export const unit = 65535;
export const clamp = (x: number, a: number, b: number) => Math.min(b, Math.max(a, x));
const integer = (x: number, a: number, b: number) => Number.isInteger(x) && x >= a && x <= b;
const pinOK = (p: Pin) => Array.isArray(p) && p.length === 2 && p.every(v => integer(v, 0, unit));
const radiusOK = (r: number) => integer(r, 8, 1000);
const plain = (o: unknown, keys: string[]) => !!o && typeof o === 'object' &&
    Object.keys(o).length === keys.length && keys.every(k => Object.hasOwn(o, k));

export function checkStrokes(list: Stroke[]) {
    let count = 0, cost = 0;
    if (!Array.isArray(list) || list.length > 128) throw Error('A mask can have up to 128 strokes.');
    for (const s of list) {
        if (!plain(s, ['add','radius','points']) || typeof s.add !== 'boolean' || !radiusOK(s.radius) ||
            !Array.isArray(s.points) || !s.points.length || !s.points.every(pinOK))
            throw Error('Invalid mask stroke.');
        count += s.points.length;
        if (count > 4096) throw Error('Mask is too complex. Use fewer strokes.');
        // Bound the amount of work even for a hand-edited, zig-zagging path.
        for (let i=0; i<s.points.length; i++) {
            const [x,y] = s.points[i], [u,v] = s.points[Math.max(0,i-1)];
            cost += ((Math.abs(u-x)+Math.abs(v-y))/unit + 2*s.radius/10000) * (2*s.radius/10000);
        }
    }
    if (cost > 6) throw Error('Mask is too complex. Use smaller or shorter strokes.');
}

export function checkWork(work: Retouch) {
    if (!plain(work, ['v','ev','strokes','heals']) || work.v !== 1 || !Number.isFinite(work.ev) || Math.abs(work.ev)>2)
        throw Error('Unsupported local adjustments.');
    checkStrokes(work.strokes);
    if (!Array.isArray(work.heals) || work.heals.length > 48) throw Error('You can add up to 48 Heal spots.');
    for (const h of work.heals) {
        if (!plain(h, ['from','to','mix','radius']) || !pinOK(h.from) || !pinOK(h.to) ||
            !radiusOK(h.radius) || !integer(h.mix,1,100) || (h.from[0]===h.to[0] && h.from[1]===h.to[1]))
            throw Error('Invalid Heal spot.');
    }
}

export function projection(width: number, height: number, centerX = width/2, centerY = height/2, angle = 0) {
    const cos = Math.cos(angle), sin = Math.sin(angle);
    const radius = (r:number) => r * Math.min(width,height) / 10000;
    function project([u,v]:Pin):Pin {
        const a = (u/unit - .5)*width, b = (v/unit - .5)*height;
        return [centerX + cos*a - sin*b, centerY + sin*a + cos*b];
    }
    function unproject(x:number, y:number):Pin {
        const a=x-centerX, b=y-centerY;
        return [
            Math.round(unit*clamp((cos*a+sin*b)/width+.5,0,1)),
            Math.round(unit*clamp((-sin*a+cos*b)/height+.5,0,1))
        ];
    }
    return {width,height,radius,project,unproject};
}
export type Projection = ReturnType<typeof projection>;

function smooth(x:number) {
    x=clamp(x,0,1);
    return x*x*(3-2*x);
}

// Capsules cover the complete segment between samples, even if a trackpad
// emits only the down and up events. Repeated dabs don't build up opacity.
export function coverage(w:number,h:number,view:Projection,strokes:Stroke[],full=false) {
    const alpha=new Uint8Array(w*h);
    if (full) alpha.fill(255);
    for (const stroke of strokes) {
        const radius=view.radius(stroke.radius);
        let [x0,y0]=view.project(stroke.points[0]);
        for (const pt of stroke.points) {
            const [x1,y1]=view.project(pt);
            const dx=x1-x0,dy=y1-y0,len=dx*dx+dy*dy;
            const yMin=Math.max(0,Math.floor(Math.min(y0,y1)-radius));
            const yMax=Math.min(h,Math.ceil(Math.max(y0,y1)+radius));
            for (let y=yMin; y<yMax; y++) {
                const u=dy ? clamp((y+.5-radius-y0)/dy,0,1) : 0;
                const v=dy ? clamp((y+.5+radius-y0)/dy,0,1) : 1;
                const a=x0+dx*u, b=x0+dx*v;
                const left=Math.max(0,Math.floor(Math.min(a,b)-radius));
                const right=Math.min(w,Math.ceil(Math.max(a,b)+radius));
                for (let x=left; x<right; x++) {
                    const px=x+.5-x0, py=y+.5-y0;
                    const t=len?clamp((px*dx+py*dy)/len,0,1):0;
                    const d=(px-t*dx)**2+(py-t*dy)**2;
                    if (d>=radius*radius) continue;
                    const brush=Math.round(255*smooth((1-Math.sqrt(d)/radius)/.4));
                    const i=y*w+x;
                    alpha[i]=stroke.add?Math.max(alpha[i],brush):Math.min(alpha[i],255-brush);
                }
            }
            x0=x1; y0=y1;
        }
    }
    return alpha;
}

type Raster = Uint8ClampedArray | Uint16Array;

export function checkSpot(spot: Spot, view: Projection) {
    // Bounds are those of the source. A valid sample may sit outside a
    // later crop or rotate off screen while its destination remains visible.
    const input=projection(view.width,view.height);
    const [x,y]=input.project(spot.to), [a,b]=input.project(spot.from);
    const r=input.radius(spot.radius);
    if (r<.95) throw Error('Increase size to see the repair on this preview.');
    if (Math.min(x,a,view.width-x,view.width-a,y,b,view.height-y,view.height-b) < r+.5)
        throw Error('Keep both circles inside the photo.');
    if (Math.hypot(a-x,b-y) < 2*r+1.5)
        throw Error('Choose a source farther away from the spot.');
}

// Match the local RGB gradient at the boundary, retaining actual donor
// texture inside. The sample comes from the same photo, never another image.
function heal(data:Raster, channels:number, view:Projection, spot:Spot) {
    checkSpot(spot,view);
    const [x,y]=view.project(spot.to), [a,b]=view.project(spot.from), r=view.radius(spot.radius);
    const dx=Math.round(a-x), dy=Math.round(b-y);
    const w=view.width, offset=channels*(dy*w+dx);
    const flat=[0,0,0], sx=[0,0,0], sy=[0,0,0];
    const max=data instanceof Uint16Array?65535:255;
    const n=64;
    for (let i=0; i<n; i++) {
        const angle=i*2*Math.PI/n;
        const u=Math.cos(angle)*.9, v=Math.sin(angle)*.9;
        const k=(Math.floor(y+r*v)*w+Math.floor(x+r*u))*channels;
        for (let c=0;c<3;c++) {
            const diff=(data[k+c]-data[k+c+offset])/n;
            flat[c]+=diff;
            sx[c]+=2*u*diff/.81;
            sy[c]+=2*v*diff/.81;
        }
    }
    for (let row=Math.floor(y-r); row<Math.ceil(y+r); row++) {
        const v=(row+.5-y)/r;
        for (let col=Math.floor(x-r); col<Math.ceil(x+r); col++) {
            const u=(col+.5-x)/r, d=Math.hypot(u,v);
            if (d>=1) continue;
            const weight=smooth((1-d)/.4)*spot.mix/100;
            const k=(row*w+col)*channels;
            for(let c=0;c<3;c++){
                const dest=data[k+c];
                const texture=data[k+c+offset]+flat[c]+sx[c]*u+sy[c]*v;
                data[k+c]=Math.round(clamp(dest+weight*(texture-dest),0,max));
            }
        }
    }
}

export function paintWork(data:Raster,w:number,h:number,channels:3|4,work?:Retouch) {
    if (!work || !hasWork(work)) return;
    if (data.length !== w*h*channels) throw Error('Wrong retouch raster.');
    checkWork(work);
    const view=projection(w,h);
    for(const spot of work.heals) heal(data,channels,view,spot);
    if (!work.strokes.length || work.ev === 0) return;
    const alpha=coverage(w,h,view,work.strokes);
    const max=data instanceof Uint16Array?65535:255;
    const gain=2**work.ev;
    for (let i=0;i<alpha.length;i++) {
        if(!alpha[i]) continue;
        for(let k=i*channels;k<i*channels+3;k++){
            const v=data[k]/max;
            const linear=v<=.04045?v/12.92:((v+.055)/1.055)**2.4;
            const a=linear*(1+alpha[i]/255*(gain-1));
            const code=a<=.0031308?a*12.92:1.055*a**(1/2.4)-.055;
            data[k]=Math.round(clamp(code,0,1)*max);
        }
    }
}

export function paintedSource(base: HTMLCanvasElement, work?: Retouch) {
    if (!hasWork(work)) return base;
    const c=document.createElement('canvas');
    c.width=base.width;
    c.height=base.height;
    const pixels=base.getContext('2d')!.getImageData(0,0,c.width,c.height);
    paintWork(pixels.data,c.width,c.height,4,work);
    c.getContext('2d')!.putImageData(pixels,0,0);
    return c;
}
