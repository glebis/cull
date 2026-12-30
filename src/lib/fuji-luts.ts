// Adapted from Darkroom's Fuji-inspired recipes and colour shader, MIT.
// https://github.com/hmimiaymane-scarface/darkroom-film-looks/blob/325221253458eac9ff97cc6b8e86cb8ac4a32dca/darkroom.html
// See darkroom-license.txt. Only per-pixel colour is baked, no grain or vignette.
// Version the IDs when changing transforms so saved edits stay reproducible.
import type { Cube } from './develop';

type Profile = {
    name:string; sat:number; contrast:number; hs:number[];
    hh?:number[]; hl?:number[]; shadow?:number[]; high?:number[];
    lift?:number; fade?:number;
};
const profiles:Record<string,Profile> = {
    'chrome-v1': {name:'Chrome Classic', sat:.78, contrast:.38, fade:.02,
        hs:[.85,.78,.72,.9,.95,.8], hh:[0,0,.02,0,-.015,0], hl:[0,-.04,-.08,-.05,-.15,0],
        shadow:[-.01,.006,.016], high:[.014,.008,-.01]},
    'neg-v1': {name:'Nostalgic Neg', sat:.85, contrast:.55, fade:.03,
        hs:[.9,.85,.8,1,.9,.85], hh:[.015,-.02,.05,0,-.01,0], hl:[0,0,-.1,0,-.1,0],
        shadow:[-.025,.01,.022], high:[.03,.01,-.025]},
    'cine-v1': {name:'Cine Soft', sat:.7, contrast:-.15, fade:.04,
        hs:[.85,.75,.7,.9,.85,.8], hh:[0,-.01,.03,0,0,0],
        shadow:[-.02,.005,.02], high:[.01,.008,-.005]},
    'portrait-v1': {name:'Portrait Soft', sat:.95, contrast:.12, fade:.01,
        hs:[1,1.05,.9,.95,.95,.95], hh:[.01,-.005,.01,0,0,0], hl:[.05,.04,0,0,-.03,0],
        high:[.012,.006,0]},
    'slide-v1': {name:'Vivid Slide', sat:1.3, contrast:.5,
        hs:[1.2,1.1,1.35,1.3,1.3,1.2], hh:[-.01,-.01,.01,0,.01,0], hl:[-.05,0,-.08,-.05,-.12,-.05],
        lift:-.01},
    'ace-v1': {name:'Natural Ace', sat:1, contrast:.2, hs:[.95,1,1,1.05,1.05,1], shadow:[-.005,0,.01]}
};
// Additional Cull colour recipes. Keep the two earlier slide/portrait looks accessible.
Object.assign(profiles,{
    'forte-v1': {name:'FORTE CHROME',sat:.94,contrast:.62,hs:[1,.92,.78,.9,1.08,.94],
        shadow:[-.012,0,.011],high:[.01,.004,-.012]},
    'std-v1': {name:'PRO Neg. Std',sat:.83,contrast:-.19,hs:[.95,.94,.9,.95,.94,.96],fade:.012},
    'hi-v1': {name:'PRO Neg. Hi',sat:.91,contrast:.29,hs:[.98,.96,.93,.97,.98,.98]},
    'classic-neg-v1': {name:'Classic Neg.',sat:.88,contrast:.61,hs:[1.06,.82,.8,.93,.91,.9],
        shadow:[-.022,.022,.009],high:[.023,-.01,-.018],fade:.016},
    'bleach-v1': {name:'ETERNA Bleach Bypass',sat:.39,contrast:.76,hs:[1,1,1,1,1,1],shadow:[-.01,0,.009]}
} satisfies Record<string,Profile>);
const weights:Record<string,number[]>={'':[.29,.59,.12],ye:[.41,.56,.03],r:[.78,.19,.03],g:[.13,.81,.06]};
const monochromes=new Map<string,number[]>();
for(const family of ['acros','mono'])for(const [suffix,w] of Object.entries(weights))
    monochromes.set(family+(suffix?'-'+suffix:'')+'-v1',w);
monochromes.set('sepia-v1',weights['']);
export const fujiLuts=Object.entries(profiles).map(([id,p])=>({id,name:p.name}));
export const isFujiLut=(id:string)=>Object.hasOwn(profiles,id)||monochromes.has(id);
const clamp=(v:number)=>Math.max(0,Math.min(1,v));
const smooth=(v:number)=>v*v*(3-2*v);
const linear=(v:number)=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4;
const encoded=(v:number)=>v<=.0031308?12.92*v:1.055*v**(1/2.4)-.055;
const luma=(v:number[])=>.2126*v[0]+.7152*v[1]+.0722*v[2];
function band(a:number[]|undefined,h:number){
    if(!a)return 0;
    const i=Math.floor(h);
    return a[i%6]+(a[(i+1)%6]-a[i%6])*(h-i);
}
function colour(p:Profile,r:number,g:number,b:number){
    const v=Math.max(r,g,b), d=v-Math.min(r,g,b), s=v?d/v:0;
    let h=!d?0:v===r?(g-b)/d:v===g?(b-r)/d+2:(r-g)/d+4;
    h=(h+6)%6;
    h=(6+h+6*band(p.hh,h)*smooth(clamp(s*5)))%6;
    const sat=clamp(s*band(p.hs,h)), value=v*(1+s*band(p.hl,h));
    const rgb=[0,4,2].map(k=>value*(1-sat*clamp(2-Math.abs((h+k)%6-3))));
    const y=luma(rgb);
    const tone=rgb.map(c=>{
        const x=clamp(y+(c-y)*p.sat);
        return x+p.contrast*(smooth(x)-x);
    });
    const l=luma(tone.map(clamp)),fade=p.fade??0;
    return tone.map((c,i)=>{
        const x=clamp(c+(p.shadow?.[i]??0)*(1-l)**2+(p.high?.[i]??0)*l*l);
        return clamp(fade+Math.max(0,x+(p.lift??0)*(1-x))*(1-1.3*fade));
    });
}
const cache=new Map<string,Cube>();
export function fujiCube(id:string):Cube {
    if(!isFujiLut(id))throw Error('Unknown Fuji LUT');
    const cached=cache.get(id);
    if(cached)return cached;
    const size=33, values=new Float32Array(3*size**3);
    const w=monochromes.get(id);
    let offset=0;
    for(let b=0;b<size;b++)for(let g=0;g<size;g++)for(let r=0;r<size;r++){
        let R=r/32,B=b/32;
        const G=g/32;
        if(id==='neg-v1'){
            R=clamp(encoded(1.02*linear(R)-.02*linear(G)));
            B=clamp(encoded(.04*linear(G)+.96*linear(B)));
        }
        if(w){
            const y=w[0]*R+w[1]*G+w[2]*B;
            const x=id.startsWith('acros-')?y+.46*(smooth(y)-y):y;
            const tint=id==='sepia-v1'?x*(1-x):0;
            values.set([x+.34*tint,x+.04*tint,x-.43*tint],offset);
        }else values.set(colour(profiles[id],R,G,B),offset);
        offset+=3;
    }
    const result={size,values};
    cache.set(id,result);
    return result;
}
