import type { ImageWithFile } from './api';

export type Choice = 'pending'|'keeper'|'deferred'|'restored';
export interface Frame {
    id:string; group:string|null; focus:number|null; brightness:number|null; clipping:number|null;
    protected:string|null; warning:string|null; sharpest:string|null; choice:Choice;
}
export interface Review {frames:Frame[];preview_token:string}
export interface Criteria {
    image_ids:string[]; collection_id:string; preset:'event-v1'; min_focus:number;
    min_exposure:number; min_stars:number; group_cap:number;
}
export interface Picks {
    selected_ids:string[]; ranked_ids:string[]; added:number; request:Criteria; preview_token:string;
    items:Record<string,{status:string;reasons:string[];rank?:number}>;
}
export function reviewScope(images:ImageWithFile[],selected:Set<string>){
    const rows=images.filter(i=>!selected.size||selected.has(i.image.id));
    if(selected.size && selected.size!==rows.length) throw Error('Selection includes hidden frames. Select visible photos only.');
    if(!rows.length||rows.length>100)throw Error('Select 1–100 photos in the grid to start a first pass.');
    if(rows.some(i=>/^(pdf|mp4|mov|webm|m4v)$/i.test(i.image.format)))throw Error('Select still photographs only.');
    return rows;
}
export function nextWarning(queue:Frame[],id:string){
    const i=queue.findIndex(f=>f.id===id);
    return queue.length>1&&i>=0?queue[(i+1)%queue.length].id:null;
}
export type Transform={x:number;y:number;s:number};
export function zoom(t:Transform,factor:number,x:number,y:number):Transform{
    return {x:x+(t.x-x)*factor,y:y+(t.y-y)*factor,s:t.s*factor};
}

// A snapshot can be out of date before its companion collection read finishes.
// Remember invalidations until the dialog can read again, including during writes.
export function reviewUpdates(isBusy: () => boolean, refresh: () => void) {
    let pending = false;
    function flush() {
        if (!pending || isBusy()) return;
        pending = false;
        refresh();
    }
    function request() {
        pending = true;
        flush();
    }
    return { request, flush };
}
