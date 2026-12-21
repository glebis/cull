/** Collect unique cloud IDs from the supplied presentation in grid order. */
export function cloudViewIds(items: readonly {id:string; cloud?:boolean}[]): string[] {
    return [...new Set(items.filter(item=>item.cloud).map(item=>item.id))];
}

export type DownloadBatchResult = {total:number; ready:number; failed:number; stopped:boolean; waiting:boolean; reason:string};

/** Request at most one original at a time; don't stack unreserved writes after a timeout. */
export async function downloadCloudView(ids: readonly string[], options: {
    ensure: (id:string)=>Promise<boolean>;
    current: ()=>boolean;
    stop: ()=>boolean;
    progress: (state:DownloadBatchResult)=>void;
}): Promise<DownloadBatchResult> {
    const queue=[...new Set(ids)];
    const state:DownloadBatchResult={total:queue.length,ready:0,failed:0,stopped:false,waiting:false,reason:''};
    for(const id of queue){
        if(!options.current()||options.stop()){state.stopped=true;break}
        try{
            const ready=await options.ensure(id);
            if(!options.current()){state.stopped=true;break}
            if(!ready){state.waiting=true;break}
            state.ready++;
        }catch(error){
            if(!options.current()){state.stopped=true;break}
            state.failed++;
            const message=String(error);
            state.reason=message;
            if(/not enough (?:free )?space|cannot check (?:free space|preview storage)/i.test(message)){
                state.stopped=true;break
            }
        }
        options.progress({...state});
    }
    return state;
}
