import { onMount, tick } from 'svelte';

export type DevelopRequest = {
    image_id:string; action:'state'|'apply'|'open'|'export'; revision?:string;
    recipe?:string; renderer?:string; format?:string; name?:string; confirm?:boolean;
};
export type TrackRequest = {
    action:'state'|'load'|'remove'|'show'|'hide'; revision?:string; vtt?:string; confirm?:boolean;
};
export type PairRequest = { left?:string; right?:string; active?:string };
export type Workflow = { develop?:DevelopRequest; captions?:TrackRequest; compare?:PairRequest };
type Handle = () => Promise<object> | object;
const owners = new Set<(request:Workflow)=>Handle | undefined>();

// Resolve ownership before mutating anything. A second mounted player must never
// receive the same captions, even during a route transition.
export function workflowOwner(resolve:(request:Workflow)=>Handle|undefined) {
    onMount(()=>{
        owners.add(resolve);
        return ()=>{owners.delete(resolve)};
    });
}
export async function runWorkflow(request:Workflow){
    const matches=Array.from(owners,resolve=>resolve(request)).filter((fn):fn is Handle=>!!fn);
    if(matches.length!==1)throw Error('Open exactly one matching view and check the target ID');
    const result=await matches[0]();
    await tick();
    return result;
}

// Never disclose a file URL or the underlying recipe in a client token.
export function versionToken(){
    let current:string|undefined, token='';
    return (value:string)=>{
        if(value!==current){current=value;token=crypto.randomUUID()}
        return token;
    };
}

export function selectPair(p:PairRequest,left:string,right:string,active:0|1) {
    if(!left||!right||left===right)throw Error('Two different photos required');
    if(p.active==null && p.left==null && p.right==null)return active;
    if(p.left!==left || p.right!==right || (p.active!==left && p.active!==right))
        throw Error('Compare changed. Read the current pair first');
    return p.active===left?0:1;
}
