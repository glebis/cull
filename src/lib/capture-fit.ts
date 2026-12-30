import type { Area } from './capture-detail';

// WebKit can choose different sampling quality for the 102 MP JPEG, the
// cached RAF canvas and the live result. Paint them to physical view size
// on the same sRGB path. Never feed these display canvases into the grade.
export function fitPixels(w:number,h:number,slot:[number,number],ratio:number) {
    const width = Math.max(1,Math.floor(slot[0]*ratio));
    const height = Math.max(1,Math.floor(slot[1]*ratio));
    const size = Math.min(width/w,height/h,2160/Math.max(w,h));
    return [Math.max(1,Math.round(w*size)),Math.max(1,Math.round(h*size))] as const;
}

// One large reduction can alias eyelashes, hair and frame edges. Take
// intermediate samples at integral multiples of the display size. Cap the
// scratch raster even for a high-DPI screen or a very large reference.
export function sampleFactor(w:number,h:number,ow:number,oh:number) {
    const limit=Math.min(w/ow,h/oh,Math.sqrt(4194304/(ow*oh)));
    return limit>=4 ? 4 : limit>=2 ? 2 : 1;
}

function draw(canvas:HTMLCanvasElement, source:HTMLImageElement|HTMLCanvasElement,
    [x,y,w,h]:Area, width:number,height:number) {
    canvas.width=width;
    canvas.height=height;
    const ctx=canvas.getContext('2d',{colorSpace:'srgb'})!;
    ctx.imageSmoothingEnabled=true;
    ctx.imageSmoothingQuality='high';
    ctx.drawImage(source,x,y,w,h,0,0,width,height);
}

export function paintAtFit(canvas:HTMLCanvasElement, image:HTMLImageElement|HTMLCanvasElement,
    area:Area, slot:[number,number], ratio:number) {
    const [,,w,h]=area;
    const [ow,oh]=fitPixels(w,h,slot,ratio);
    let tmp:HTMLCanvasElement|undefined;
    try {
        for (let f=sampleFactor(w,h,ow,oh);f>=2;f/=2) {
            const stage=document.createElement('canvas');
            draw(stage,tmp??image,area,ow*f,oh*f);
            if (tmp) tmp.width=1;
            tmp=stage;
            area=[0,0,ow*f,oh*f];
        }
        draw(canvas,tmp??image,area,ow,oh);
    } finally {
        if(tmp)tmp.width=1;
    }
}
