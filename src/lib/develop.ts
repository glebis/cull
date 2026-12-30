import {checkWork, type Retouch} from './retouch';
import {defaultsAdjust,validate,transfer,sample,light,type Adjust} from './adjustments';
import {isFujiLut} from './fuji-luts';
import {looks,type Look} from './fuji-look';
export type Cube = {size:number, values:Float32Array};
export type Recipe = {libRawHighlights?:boolean,retouch?:Retouch,adjust:Adjust,asShot?:boolean,fujiLut?:string,look:Look,film:'off'|'mono'|'colour',mask:number[]|null,turns:number,angle:number,curves:number[][], crop:number[], cropAspect?:number, cropOriginal?:boolean, amount:number, lut:string, label:string};
export const identity = () => [0,64,128,192,255];
// Original Cull tone maps at the same encoded sRGB knots used in master.m.
// Store the actual points so a future preset change can't alter an old edit.
export const tonePresets = [
    {name:'Linear', points:identity()},
    {name:'Film Standard', points:[0,54,132,205,255]},
    {name:'Film Extra Shadow', points:[0,73,132,205,255]},
    {name:'Film High Contrast', points:[0,40,132,219,255]},
    {name:'Low Contrast', points:[0,78,128,179,255]}
] as const;
export function toneName(nodes:number[]){
    return tonePresets.find(p=>p.points.every((v,i)=>nodes[i]===v))?.name??'Custom';
}
export function fresh():Recipe {
    return {adjust:defaultsAdjust(),look:'off',film:'off',mask:null,turns:0,angle:0,curves:Array.from({length:4},identity),crop:[0,0,0,0],amount:100,lut:'',label:''};
}

export function parseCube(text:string):Cube {
    if (text.length>2_000_000) throw Error('LUT exceeds 2 MB');
    let size=0;
    const data:number[]=[];
    const seen = new Set<string>();
    for(const raw of text.split(/\r?\n/)){
        const line=raw.split('#')[0].trim();
        if(!line) continue;
        const [key,...args]=line.split(/\s+/);
        if(key==='TITLE') continue;
        if(key==='LUT_3D_SIZE'){
            size=Number(args[0]);
            if(seen.has(key)||args.length!==1||!Number.isInteger(size)||size<2||size>33) throw Error('Expected one 3D LUT, size 2–33');
            seen.add(key);continue;
        }
        if(key==='DOMAIN_MIN'||key==='DOMAIN_MAX'){
            if(seen.has(key)||args.length!==3||args.some(x=>Number(x)!==(key==='DOMAIN_MIN'?0:1))) throw Error('Only 0–1 LUT domains supported');
            seen.add(key); continue;
        }
        const rgb=[key,...args].map(Number);
        if(!size||rgb.length!==3||rgb.some(x=>!Number.isFinite(x)||Math.abs(x)>65504)||data.length>=3*size**3) throw Error('Invalid 3D LUT data');
        data.push(...rgb);
    }
    if(!size||data.length!==3*size**3) throw Error('Incomplete 3D LUT');
    return {size,values:new Float32Array(data)};
}
export function restore(text:string|null):Recipe {
    if(!text)return fresh();
    const r=JSON.parse(text) as Recipe;
    if(r.libRawHighlights!==undefined && typeof r.libRawHighlights!=='boolean')throw Error('Invalid LibRaw highlight setting');
    if(r.asShot!==undefined&&typeof r.asShot!=='boolean')throw Error('Invalid As Shot flag');
    if(r.adjust===undefined)r.adjust=defaultsAdjust();
    validate(r.adjust);
    if (r.retouch !== undefined) checkWork(r.retouch);
    r.look??='off';
    if(typeof r.look!=='string'||!Object.hasOwn(looks,r.look))throw Error('Unknown look');
    r.film??='off';r.mask??=null;
    if(!['off','mono','colour'].includes(r.film)||(r.mask!==null&&(!Array.isArray(r.mask)||r.mask.length!==3||r.mask.some(v=>!Number.isFinite(v)||v<=0.001||v>=0.995))))throw Error('Invalid film recipe');
    r.turns??=0;r.angle??=0;
    if(!Number.isInteger(r.turns)||r.turns<0||r.turns>3||!Number.isFinite(r.angle)||Math.abs(r.angle)>45) throw Error('Invalid orientation');
    const valid=(a:number[],n:number,max:number)=>Array.isArray(a)&&a.length===n&&a.every(x=>Number.isInteger(x)&&x>=0&&x<=max);
    if(r.cropOriginal!==undefined && (r.cropOriginal!==true||r.cropAspect!==undefined)) throw Error('Invalid Original crop lock');
    if(r.cropAspect!==undefined && (!Number.isFinite(r.cropAspect)||r.cropAspect<=0)) throw Error('Invalid crop aspect');
    if(!Array.isArray(r.crop)||r.crop.length!==4||r.crop.some(v=>!Number.isFinite(v)||v<0||v>95)||r.crop[0]+r.crop[2]>95.0000001||r.crop[1]+r.crop[3]>95.0000001||
       !Array.isArray(r.curves)||r.curves.length!==4||!r.curves.every(a=>valid(a,5,255))||
       !valid([r.amount],1,100)||typeof r.lut!=='string'||typeof r.label!=='string')throw Error('Invalid saved edit');
    if(r.fujiLut!==undefined && (typeof r.fujiLut!=='string'||!isFujiLut(r.fujiLut)||r.look!=='off'||r.lut))
        throw Error('Invalid Fuji LUT');
    if(r.lut)parseCube(r.lut);
    return r;
}

function table(nodes:number[]){
    const x=identity(), t=new Uint8ClampedArray(256);
    for(let i=0;i<4;i++)for(let j=x[i];j<=x[i+1];j++)
        t[j]=nodes[i]+(nodes[i+1]-nodes[i])*(j-x[i])/(x[i+1]-x[i]);
    return t;
}
// Encoded sRGB, master then per-channel curves, red-fastest trilinear LUT.
export function grade(p:Uint8ClampedArray,recipe:Recipe,lut:Cube|null,enabled=true){
    const d=transfer(recipe.adjust,recipe.curves);
    const [master,R,G,B]=recipe.curves.map(table), mix=recipe.amount/100;
    const [contrast,saturation,lift]=looks[enabled&&recipe.film==='off'?recipe.look:'off'];
    // Exposure, WB and per-channel transforms do not depend on neighbouring
    // channels. Evaluate all possible preview codes once, retaining the same
    // intermediate Uint8ClampedArray rounding as the pixel path.
    const separate=d.length&&!contrast&&!saturation&&!lift&&!recipe.adjust.points[4]
        &&recipe.adjust.basic.slice(3).every(n=>n===0);
    if(separate){
        const map=new Uint8ClampedArray(768);
        for(let x=0;x<256;x++)for(let c=0;c<3;c++){
            const j=x+256*c;
            map[j]=255*sample(d,c,x/255);
            map[j]=255*sample(d,4+c,sample(d,3,map[j]/255));
        }
        for(let i=0;i<p.length;i+=4){
            p[i]=map[p[i]];p[i+1]=map[p[i+1]+256];p[i+2]=map[p[i+2]+512];
        }
    }else if(d.length||contrast||saturation||lift||recipe.curves.some(row=>toneName(row)!=='Linear')){
        for(let i=0;i<p.length;i+=4){
            if(d.length)light(p,i,d);
            if(contrast||saturation||lift){
                const y=(.2126*p[i]+.7152*p[i+1]+.0722*p[i+2])/255;
                const shift=(4*contrast*(y-.5)+lift)*y*(1-y)*255;
                for(let c=i;c<i+3;c++)p[c]+=saturation*(p[c]-255*y)+shift;
            }
            if(d.length){
                const y=(.2126*p[i]+.7152*p[i+1]+.0722*p[i+2])/255;
                const lift=sample(d,7,y)-y;
                for(let c=0;c<3;c++)p[i+c]=255*sample(d,4+c,sample(d,3,p[i+c]/255+lift));
            }else{
                p[i]=R[master[p[i]]];p[i+1]=G[master[p[i+1]]];p[i+2]=B[master[p[i+2]]];
            }
        }
    }
    if(!lut||!mix)return;
    const n=lut.size, a=lut.values, s=(n-1)/255,dy=3*n,dz=dy*n;
    const cell=new Uint8Array(256),fraction=new Float64Array(256);
    for(let j=0;j<256;j++){
        cell[j]=Math.min(n-2,Math.floor(j*s));
        fraction[j]=j*s-cell[j];
    }
    for(let i=0;i<p.length;i+=4){
        const r=p[i],g=p[i+1],b=p[i+2];
        const u=fraction[r],v=fraction[g],w=fraction[b],start=3*cell[r]+dy*cell[g]+dz*cell[b];
        for(let c=0;c<3;c++){
            const j=start+c,k=j+dz;
            const low=(a[j]*(1-u)+a[j+3]*u)*(1-v)+(a[j+dy]*(1-u)+a[j+dy+3]*u)*v;
            const high=(a[k]*(1-u)+a[k+3]*u)*(1-v)+(a[k+dy]*(1-u)+a[k+dy+3]*u)*v;
            p[i+c]=p[i+c]*(1-mix)+mix*255*(low*(1-w)+high*w);
        }
    }
}

// Canvas coordinates grow downwards. Snap a marked vertical to vertical, not sideways.
export function levelDelta(dx:number,dy:number) {
    if(!Number.isFinite(dx+dy)||Math.hypot(dx,dy)<12)return null;
    const deg=Math.atan2(dy,dx)*180/Math.PI;
    return Math.round(deg/90)*90-deg;
}
export function rotatedBounds(width:number,height:number,turns:number,angle:number) {
    const w=turns%2?height:width,h=turns%2?width:height;
    const a=angle*Math.PI/180,s=Math.abs(Math.sin(a)),c=Math.abs(Math.cos(a));
    // Inverse-transform all four corners, retaining the oriented aspect ratio.
    const k=Math.min(w/(c*w+s*h),h/(s*w+c*h));
    return {width:Math.max(1,Math.floor(w*k)),height:Math.max(1,Math.floor(h*k)),radians:turns*Math.PI/2+a};
}
