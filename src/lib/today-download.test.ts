import { describe, expect, it, vi } from 'vitest';
import { cloudViewIds, downloadCloudView } from './today-download';

describe('Today iCloud view downloads',()=>{
    it('uses the filtered view without requiring rendered rows or selected items',()=>{
        const view=Array.from({length:52},(_,i)=>({id:String(i),cloud:i%2===0}));
        expect(cloudViewIds([...view,view[50]])).toEqual(view.filter(i=>i.cloud).map(i=>i.id));
        expect(cloudViewIds(view)).toContain('50');
        expect(cloudViewIds(view)).not.toContain('49');
    });
    function setup(ensure:(id:string)=>Promise<boolean>){
        const flags={current:true,stop:false};
        return {flags,options:{ensure:vi.fn(ensure),current:()=>flags.current,stop:()=>flags.stop,progress:vi.fn()}};
    }
    it('takes a single frozen queue, awaits each file, and reports each ready result',async()=>{
        let complete:(value:boolean)=>void=()=>{};
        const {options}=setup(id=>id==='a'?new Promise<boolean>(resolve=>{complete=resolve}):Promise.resolve(true));
        const ids=['a','b','a'];
        const result=downloadCloudView(ids,options);
        ids.push('outside');
        expect(options.ensure.mock.calls).toEqual([['a']]);
        complete(true);
        expect(await result).toMatchObject({total:2,ready:2,failed:0,waiting:false});
        expect(options.ensure.mock.calls).toEqual([['a'],['b']]);
    });
    it('does not request another original when iCloud is still working',async()=>{
        const {options}=setup(async()=>false);
        expect(await downloadCloudView(['a','b'],options)).toMatchObject({ready:0,waiting:true});
        expect(options.ensure).toHaveBeenCalledTimes(1);
    });
    it('stops at the native disk-space guard but continues past an ordinary per-file failure',async()=>{
        const {options}=setup(async id=>{
            if(id==='a')throw new Error('File changed');
            if(id==='c')throw new Error('Not enough free space to download');
            return true;
        });
        expect(await downloadCloudView(['a','b','c','d'],options)).toMatchObject({ready:1,failed:2,stopped:true});
        expect(options.ensure.mock.calls).toEqual([['a'],['b'],['c']]);
    });
    it('honors stop after the in-progress item and never starts another after closing',async()=>{
        const {flags,options}=setup(async()=>{flags.stop=true;return true});
        expect(await downloadCloudView(['a','b'],options)).toMatchObject({ready:1,stopped:true});
        expect(options.ensure).toHaveBeenCalledTimes(1);
        const closed=setup(async()=>{closed.flags.current=false;return true});
        expect(await downloadCloudView(['a','b'],closed.options)).toMatchObject({ready:0,stopped:true});
        expect(closed.options.progress).not.toHaveBeenCalled();
    });
});
