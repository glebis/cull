import { invoke } from '@tauri-apps/api/core';
export interface Destination {token:string;path:string}
export interface FileExportRequest {
    destination_token:string;image_ids:string[];collection:string|null;session:string|null;
    job:string|null;folder_template:string;filename_template:string;
}
export interface FileExportRow {
    image_id:string;source:string;destination:string;bytes:number;
    status:'ready'|'saved'|'failed';error:string|null;
}
export interface FileExportReceipt {
    id:string;destination:string;rows:FileExportRow[];ready:number;bytes:number;
    saved:number;failed:number;complete:boolean;receipt_error:string|null;free_bytes:number|null;blocked:string|null;
}
export const chooseFileExportFolder=()=>invoke<Destination|null>('choose_file_export_folder');
export const previewFileExport=(request:FileExportRequest)=>invoke<FileExportReceipt>('preview_file_export',{request});
export const runFileExportNext=(planId:string)=>invoke<FileExportReceipt>('run_file_export_next',{planId});
export const retryFileExport=(planId:string)=>invoke<FileExportReceipt>('retry_file_export',{planId});
export const revealFileExport=(planId:string)=>invoke<void>('reveal_file_export',{planId});
export const latestFileExportReceipt=()=>invoke<FileExportReceipt|null>('latest_file_export_receipt');
export function groupExportPaths(rows:FileExportRow[]){
    const groups=new Map<string,{path:string;count:number;example:string}>();
    for(const row of rows){
        if(!row.destination)continue;
        const sep=Math.max(row.destination.lastIndexOf('/'),row.destination.lastIndexOf('\\'));
        const path=row.destination.slice(0,sep), current=groups.get(path);
        if(current)current.count++;
        else groups.set(path,{path,count:1,example:row.destination.slice(sep+1)});
    }
    return [...groups.values()];
}
export function displayBytes(bytes:number){
    if(bytes<1024)return bytes+' B';
    if(bytes<1024**2)return (bytes/1024).toFixed(1)+' KiB';
    if(bytes<1024**3)return (bytes/1024**2).toFixed(1)+' MiB';
    return (bytes/1024**3).toFixed(2)+' GiB';
}
