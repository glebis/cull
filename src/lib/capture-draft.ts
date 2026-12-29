import {fresh,restore} from './develop';
import type {Point} from './adjustments';

const number=(s:string)=>s?.trim()?Number(s):NaN;
export function fromCos(e:Record<string,string>) {
    const r=fresh(), skipped:string[]=[];
    const ev=number(e.Exposure);
    if(Math.abs(ev)<=4) r.adjust.basic[2]=ev;
    else if(e.Exposure) skipped.push('Exposure');
    if(e.Vignetting){
        const [amount,...mode]=e.Vignetting.split('|');
        if(mode.join('|')==='1|0|1' && Math.abs(number(amount))<=4) r.adjust.vignette=Number(amount);
        else skipped.push('Vignette');
    }
    function level(key:string,fallback:number){
        if(!e[key]) return fallback;
        const v=e[key].split(';').map(number);
        if(v.length!==4) return NaN;
        if(v.slice(0,3).some(x=>x!==fallback/255)) skipped.push(key+' channels');
        return v[3]>=0&&v[3]<=1?Math.round(v[3]*255):NaN;
    }
    const black=level('Shadow',0),white=level('Highlight',255),target=level('TargetHighlight',255);
    if(black<white && target>0) r.adjust.levels[0]=[black,0,white,0,target];
    else skipped.push('Levels');
    if(e.Midtone) skipped.push('Midtone');
    if(e.GradationCurve){
        try {
            r.adjust.points[0]=e.GradationCurve.split(';').map(pair=>{
                const v=pair.split(',').map(number);
                if(v.length!==2||!v.every(x=>x>=0&&x<=1)) throw Error();
                return v.map(x=>Math.round(x*255)) as Point;
            });
            restore(JSON.stringify(r));
        } catch {r.adjust.points[0]=null;skipped.push('Curve')}
    }
    if(e.Crop){
        const [x,y,w,h]=e.Crop.split(';').map(number), W=number(e.Width), H=number(e.Height);
        // Empirical center/size mapping. Fit the original aspect within the available sensor area.
        const z=Math.min(w/W,h/H,2*(1-x/W),2*x/W,2*(1-y/H),2*y/H);
        if(W>0&&H>0&&z>=.05&&Math.abs((w/W)/(h/H)-1)<.001&&e.Crop.split(';').length===4)
            r.crop=[x/W-z/2,y/H-z/2,1-x/W-z/2,1-y/H-z/2].map(n=>Math.max(0,100*n));
        else skipped.push('Crop');
    }
    return {recipe:restore(JSON.stringify(r)),skipped};
}
