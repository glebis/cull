// Coordinates are percentages of the *whole oriented frame*, never the last crop.
const clamp=(v:number,lo:number,hi:number)=>Math.min(hi,Math.max(lo,v));
const clean=(values:number[])=>values.map(v=>+clamp(v,0,95).toFixed(5));
type Trim = {crop:number[]; cropAspect?:number};
export const cropRatios = [[1,1],[4,5],[3,4],[4,3],[3,2],[2,3],[16,9],[9,16],[5,4]] as const;

// Preserve the subject and area when changing proportions. Starting from
// the entire photo still gives the largest possible inscribed rectangle.
export function centered(width:number,height:number,aspect:number,crop=[0,0,0,0]){
    const ratio=aspect*height/width;
    const [l,t,r,b]=crop;
    const area=(100-l-r)*(100-t-b);
    const w=clamp(Math.sqrt(area*ratio),Math.max(5,5*ratio),Math.min(100,100*ratio));
    const h=w/ratio;
    const x=clamp((100+l-r-w)/2,0,100-w),y=clamp((100+t-b-h)/2,0,100-h);
    return clean([x,y,100-x-w,100-y-h]);
}

// A saved crop can come from another decoder or the local editing API.
// Match master.rs even when its trim is wider/taller than the aspect lock.
export function cropPixels(width:number,height:number,{crop,cropAspect}:Trim){
    const [l,t,r,b]=crop;
    let x=Math.round(width*l/100),y=Math.round(height*t/100);
    let w=Math.max(1,width-x-Math.round(width*r/100));
    let h=Math.max(1,height-y-Math.round(height*b/100));
    if(cropAspect){
        const cw=Math.min(w,Math.max(1,Math.round(h*cropAspect)));
        const ch=Math.min(h,Math.max(1,Math.round(w/cropAspect)));
        x+=Math.round((w-cw)/2);y+=Math.round((h-ch)/2);
        w=cw;h=ch;
    }
    return {x,y,w,h};
}

export function lockedFrame(width:number,height:number,{crop,cropAspect}:Trim) {
    if(!cropAspect)return [...crop];
    const [l,t,r,b]=crop;
    const w=100-l-r,h=100-t-b,ratio=cropAspect*height/width;
    const fitW=Math.min(w,h*ratio),fitH=Math.min(h,w/ratio);
    if(fitW<5||fitH<5)return [...crop];
    const dx=(w-fitW)/2,dy=(h-fitH)/2;
    return clean([l+dx,t+dy,r+dx,b+dy]);
}
export function resizeCrop(start:number[],grip:string,dx:number,dy:number,ratio=0){
    const [l,t,r,b]=start,w=100-l-r,h=100-t-b;
    if(grip==='move'){
        const x=clamp(dx,-l,r),y=clamp(dy,-t,b);
        return clean([l+x,t+y,r-x,b-y]);
    }
    const sx=grip.includes('w')?-1:grip.includes('e')?1:0;
    const sy=grip.includes('n')?-1:grip.includes('s')?1:0;
    const maxW=w+(sx===1?r:sx===-1?l:2*Math.min(l,r));
    const maxH=h+(sy===1?b:sy===-1?t:2*Math.min(t,b));
    let nw=clamp(w+sx*dx,5,maxW),nh=clamp(h+sy*dy,5,maxH);
    if(ratio){
        const low=Math.max(5,5*ratio),high=Math.min(maxW,maxH*ratio);
        if(high<low)return start;
        nw=clamp(!sx||(sy&&Math.abs(dy*ratio)>Math.abs(dx))?nh*ratio:nw,low,high);
        nh=nw/ratio;
    }
    const x=l+(w-nw)*(1-sx)/2,y=t+(h-nh)*(1-sy)/2;
    return clean([x,y,100-x-nw,100-y-nh]);
}

// When the frame covers the entire image there is nowhere to pan.
// Start a new selection at the pointer instead. Keep its anchor fixed.
export function drawCrop(x:number,y:number,u:number,v:number,ratio=0){
    const dx=u-x,dy=v-y;
    const maxW=dx<0?x:100-x,maxH=dy<0?y:100-y;
    let w=Math.min(Math.abs(dx),maxW),h=Math.min(Math.abs(dy),maxH);
    if(ratio){
        w=Math.min(Math.max(w,h*ratio),maxW,maxH*ratio);
        h=w/ratio;
    }
    if(w<5||h<5)return [0,0,0,0];
    const l=dx<0?x-w:x,t=dy<0?y-h:y;
    return clean([l,t,100-l-w,100-t-h]);
}
