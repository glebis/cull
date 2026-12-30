export type Naming = {title:string,file:string,folder:string};
export const defaults:Naming[]=[
    {title:'Edited copy',file:'{image}-edit',folder:''},
    {title:'Original name',file:'{image}',folder:''},
    {title:'By size',file:'{image}-{size}',folder:'{size}'},
    {title:'By format',file:'{image}',folder:'{format}'},
    {title:'Dated folder',file:'{image}-edit',folder:'{date}'},
    {title:'By job',file:'{job}-{image}',folder:'{job}'}
];
export const validPart=(s:string)=>!!s.trim()&&s.trim()===s&&!s.startsWith('.')&&!/[\\/:\p{Cc}]/u.test(s)&&new TextEncoder().encode(s).length<=160;
export function resolveNames(pattern:Naming,tokens:Record<string,string>){
    let error='';
    const render=(s:string)=>s.replace(/\{([^{}]*)\}/g,(_,k:string)=>{
        if(!Object.hasOwn(tokens,k)||!tokens[k])error=k==='job'?'Enter a job name':'Unknown naming token';
        return Object.hasOwn(tokens,k)?tokens[k]:'';
    });
    const file=render(pattern.file),folder=render(pattern.folder);
    if(!error&&(!validPart(file)||(pattern.folder&&!validPart(folder))))error='Use a single name without slashes, up to 160 bytes';
    return {file,folder,error};
}
export function savedPatterns():Naming[]{
    try{
        const list:unknown=JSON.parse(localStorage.getItem('develop.naming.v1')||'[]');
        if(Array.isArray(list))return list.filter(x=>x&&typeof x.title==='string'&&typeof x.file==='string'&&typeof x.folder==='string');
    }catch{ /* Storage unavailable */ }
    return [];
}
