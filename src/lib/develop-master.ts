import { transfer } from './adjustments';
import { afterExposure } from './capture-highlights';
import { parseCube, restore, type Recipe } from './develop';
import { fujiCube } from './fuji-luts';
import { looks } from './fuji-look';

export const recipeKey = (hash:string, id:string) => 'develop.v1.' + (hash || id);

type Settings = {
    route:'apple'|'compat'|'jpeg'|'camera';
    lens:boolean;
    highlights:boolean;
    format:'tif'|'jpg';
    quality:number;
    target:[number,number]|null;
    fill:boolean;
    position:[number,number];
    upscale:boolean;
    print:boolean;
};

// The UI and the local MCP tools submit exactly the same validated job.
// The embed, linear film step, final geometry and encoder live in Rust.
export function masterJob(r:Recipe, settings:Settings) {
    const {route, highlights, ...output} = settings;
    if (route==='camera') throw Error('A camera preview is not a RAW master.');
    const recipe=restore(JSON.stringify(r));
    const {film,mask,turns,angle,crop,curves,amount,retouch,adjust}=recipe;
    const lookAllowed=route!=='jpeg' && film==='off';
    const lut=recipe.fujiLut && lookAllowed ? fujiCube(recipe.fujiLut) : recipe.lut?parseCube(recipe.lut):null;
    const layers=highlights?afterExposure(recipe):recipe;
    return {
        ...output, route, crop_aspect:recipe.cropAspect, retouch,
        highlightEv:highlights?adjust.basic[2]:undefined,
        vignette:adjust.vignette??0, circular:!!adjust.circular,
        transfer:Array.from(transfer(layers.adjust,curves)),
        look:looks[lookAllowed?recipe.look:'off'], film,mask,turns,angle,crop,curves,amount,
        size:lut?.size??0, values:lut?Array.from(lut.values):[],
    };
}
