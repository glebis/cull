// Display-referred corrections. A 16-subdivision grid hits every 8-bit knot exactly.
// Preview and native export use the same float transfer tables.
export const span=4080, stride=span+1;
export const fields=[
 ['Kelvin',2000,12000,10,5500],['Tint',-100,100,.1,0],
 ['Exposure',-4,4,.01,0],['Contrast',-100,100,1,0],['Brightness',-100,100,1,0],['Saturation',-100,100,1,0],
 ['Highlights',-100,100,1,0],['Shadows',-100,100,1,0],['Whites',-100,100,1,0],['Blacks',-100,100,1,0]
] as const;
export type Point=[number,number];
export type Adjust={vignette?:number,circular?:boolean,basic:number[],levels:number[][],points:(Point[]|null)[]};
export const flat=()=>[0,0,255,0,255];
export function defaultsAdjust():Adjust{return {basic:fields.map(f=>f[4]),levels:Array.from({length:4},flat),points:Array(5).fill(null)}}
const byte=(n:number)=>Number.isInteger(n)&&n>=0&&n<=255;
export function validate(a:Adjust){
    if(!a||(a.vignette!==undefined&&(!Number.isFinite(a.vignette)||Math.abs(a.vignette)>4))||
       (a.circular!==undefined&&typeof a.circular!=='boolean')||!Array.isArray(a.basic)||a.basic.length!==10||a.basic.some((v,i)=>!Number.isFinite(v)||v<fields[i][1]||v>fields[i][2])||
       !Array.isArray(a.levels)||a.levels.length!==4||a.levels.some(l=>!Array.isArray(l)||l.length!==5||![l[0],l[2],l[3],l[4]].every(byte)||!Number.isFinite(l[1])||Math.abs(l[1])>2||l[0]>=l[2]||l[3]>l[4])||
       !Array.isArray(a.points)||a.points.length!==5||a.points.some(p=>p!==null&&(!Array.isArray(p)||p.length<2||p.length>32||p[0][0]!==0||p.at(-1)![0]!==255||p.some((q,i)=>!Array.isArray(q)||q.length!==2||!q.every(byte)||(i>0&&q[0]<=p[i-1][0])))))
       throw Error('Invalid tonal adjustments');
}
export const clamp=(n:number)=>Math.min(1,Math.max(0,n));
const linear=(v:number)=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4;
const encode=(v:number)=>v<=.0031308?v*12.92:1.055*v**(1/2.4)-.055;
export function neutral(r:number,g:number,b:number){
    if(Math.min(r,g,b)<5||Math.max(r,g,b)>250)throw Error('Choose a neutral midtone away from clipping');
    const [R,G,B]=[r,g,b].map(x=>Math.log2(linear(x/255)));
    const k=10*Math.round(550*2**((B-R)/2)),t=Math.round(1000*(G-(R+B)/2))/10;
    if(k<2000||k>12000||Math.abs(t)>100)throw Error('Choose a less saturated patch');
    return [k,t];
}
// Shape-preserving Hermite segments, with zero tangent at local extrema.
export function interpolate(p:Point[],x:number,smooth=true){
    let i=0;
    while(i<p.length-2&&x>p[i+1][0])i++;
    const [a,y]=p[i],[b,z]=p[i+1],t=(x-a)/(b-a);
    if(!smooth)return y+(z-y)*t;
    const slope=(j:number)=>(p[j+1][1]-p[j][1])/(p[j+1][0]-p[j][0]);
    function tangent(j:number){
        if(!j||j===p.length-1)return slope(j?j-1:0);
        const u=slope(j-1),v=slope(j);
        return u*v<=0?0:2*u*v/(u+v);
    }
    return y+(z-y)*t*t*(3-2*t)+(b-a)*t*(1-t)*((1-t)*tangent(i)-t*tangent(i+1));
}
export function knots(curves:number[][],i:number):Point[]{
    return i===4?[[0,0],[255,255]]:curves[i].map((y,j)=>[Math.min(255,j*64),y]);
}
export function transfer(a:Adjust,curves:number[][]){
    validate(a);
    if(a.basic.every((x,i)=>x===fields[i][4])&&!a.points.some(Boolean)&&a.levels.every(l=>l.join()===flat().join()))return new Float32Array();
    const [k,t,ev,...tone]=a.basic, gains=[k/5500,2**(-t/100),5500/k];
    const out=new Float32Array(8*stride+7);
    for(let c=0;c<3;c++)for(let j=0;j<=span;j++)out[c*stride+j]=clamp(encode(linear(j/span)*2**ev*gains[c]));
    for(let c=0;c<5;c++){
        const [lo,mid,hi,black,white]=a.levels[c]??flat(),p=a.points[c]??knots(curves,c);
        for(let j=0;j<=span;j++){
            const x=black+(white-black)*clamp((j/16-lo)/(hi-lo))**(2**(-mid));
            out[(3+c)*stride+j]=clamp(interpolate(p,x,!!a.points[c])/255);
        }
    }
    out.set(tone.map(x=>x/100),8*stride);
    return out;
}
export function sample(d:Float32Array,c:number,x:number){
    const f=clamp(x)*span,i=Math.min(span-1,Math.floor(f)),j=c*stride+i;
    return d[j]+(f-i)*(d[j+1]-d[j]);
}
export function light(p:Uint8ClampedArray,i:number,d:Float32Array){
    const r=sample(d,0,p[i]/255),g=sample(d,1,p[i+1]/255),b=sample(d,2,p[i+2]/255);
    const y=.2126*r+.7152*g+.0722*b,h=1-y,m=4*y*h,j=8*stride;
    const shift=m*((y-.5)*d[j]*.8+.28*d[j+1]+.45*y*y*d[j+3]+.45*h*h*d[j+4])+.22*(y**4*d[j+5]+h**4*d[j+6]);
    const sat=1+d[j+2];
    p[i]=255*(y+shift+sat*(r-y));p[i+1]=255*(y+shift+sat*(g-y));p[i+2]=255*(y+shift+sat*(b-y));
}

// Final display-referred edit. The amount is the corner gain in stops,
// centred on the developed crop, before any export sizing or padding.
export function vignette(px:Uint8ClampedArray,w:number,h:number,a:Adjust){
    if(!a.vignette)return;
    const dx=Math.max(1,w-1),dy=Math.max(1,h-1);
    const scale=a.circular?dx*dx/(dx*dx+dy*dy):.5;
    for(let y=0,i=0;y<h;y++){
        const yy=(2*y/dy-1)**2*(1-scale);
        for(let x=0;x<w;x++,i+=4){
            const r2=scale*(2*x/dx-1)**2+yy,ev=a.vignette*r2*r2;
            const gain=2**(ev/2.4);
            for(let c=0;c<3;c++){
                const v=px[i+c]/255,hi=(v+.055)*gain-.055;
                px[i+c]=255*(v>.04045&&hi>.04045?hi:encode(linear(v)*2**ev));
            }
        }
    }
}
