import type { Recipe } from './develop';

// Crop margins follow the displayed content, including 180° as one undo step.
export function turnFrame(recipe:Recipe, turns:number) {
    if (!Number.isInteger(turns) || ![-1,1,2,3].includes(turns)) throw Error('Invalid turn');
    const n=(turns+4)%4;
    recipe.turns=(recipe.turns+n)%4;
    if(n%2 && recipe.cropAspect) recipe.cropAspect=1/recipe.cropAspect;
    const c=recipe.crop;
    recipe.crop=[...c.slice(4-n),...c.slice(0,4-n)];
}

export function previewJpeg(canvas:HTMLCanvasElement) {
    const out=document.createElement('canvas');
    const scale=Math.min(1,1024/Math.max(canvas.width,canvas.height));
    out.width=Math.max(1,Math.round(canvas.width*scale));
    out.height=Math.max(1,Math.round(canvas.height*scale));
    const ctx=out.getContext('2d')!;
    ctx.imageSmoothingQuality='high';
    ctx.drawImage(canvas,0,0,out.width,out.height);
    return out.toDataURL('image/jpeg',.9).split(',')[1];
}
