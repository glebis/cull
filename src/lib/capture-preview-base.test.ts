import { describe, expect, it, vi } from 'vitest';
import { fresh } from './develop';
import { emptyWork } from './retouch';
import { CapturePreviewBase } from './capture-preview-base';
import type { CaptureDraft } from './capture-match';

function frame() {
    return {width:1,height:1,data:new Uint8ClampedArray([12,37,123,255])} as ImageData;
}

describe('Session preview reuse',()=>{
    it('restores the exact base for every mask or local amount change',()=>{
        const source={}, render=vi.fn(frame), cache=new CapturePreviewBase();
        const draft:CaptureDraft=fresh();
        cache.paint(source,draft,render).data.fill(0);
        draft.captureRetouch={source:'a'.repeat(64),amounts:[20,15,5,55],enamelDetail:89};
        expect(cache.paint(source,draft,render).data).toEqual(frame().data);
        draft.captureRetouch.amounts[2]=41;
        draft.captureRetouch.cuts=[{add:false,radius:34,points:[[23,65]]}];
        cache.paint(source,draft,render).data[2]=252;
        draft.captureRetouch.disabled=true;
        expect(cache.paint(source,draft,render).data).toEqual(frame().data);
        expect(render).toHaveBeenCalledTimes(1);
    });

    it('never reuses the grade across source, exposure, color, crop, brush or Heal',()=>{
        const source={}, render=vi.fn(frame), cache=new CapturePreviewBase();
        const draft:CaptureDraft=fresh();
        const edit=()=>cache.paint(source,draft,render);
        edit(); draft.adjust.basic[2]=-.39;
        edit(); draft.captureColor={version:1,red:[0,.1,0,0,0,0],blue:[0,0,0,0,0,0],mix:80};
        edit(); draft.crop[0]=4;
        edit(); draft.retouch=emptyWork();
        draft.retouch.strokes.push({add:true,radius:82,points:[[100,200]]});
        edit(); draft.retouch.heals.push({from:[345,568],to:[13345,9568],mix:90,radius:80});
        edit(); draft.retouch.heals[0].mix=68;
        edit(); draft.captureBase='srgb16-highlight-v2';
        edit(); cache.clear();
        edit(); cache.paint({},draft,render);
        expect(render).toHaveBeenCalledTimes(10);
    });

    it('does not keep stale pixels if creating a new base fails',()=>{
        const source={}, cache=new CapturePreviewBase(), draft:CaptureDraft=fresh();
        const render=vi.fn(frame);
        cache.paint(source,draft,render);
        expect(()=>cache.paint({},draft,()=>{throw Error('changed')})).toThrow('changed');
        cache.paint(source,draft,render);
        expect(render).toHaveBeenCalledTimes(2);
    });
});
