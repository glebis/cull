// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, waitFor, fireEvent } from '@testing-library/svelte';
import { exportFolderOpen, activeCollection, activeFolder, activeSmartCollection, selectedIds, collections, exportFolderSmartCollection, images, showRejected } from '$lib/stores';
import type {FileExportReceipt} from '$lib/file-export-api';

const mocks=vi.hoisted(()=>({choose:vi.fn(),preview:vi.fn(),run:vi.fn(),retry:vi.fn(),latest:vi.fn(),reveal:vi.fn(),scope:vi.fn()}));
vi.mock('$lib/file-export-api',async(importOriginal)=>({
    ...(await importOriginal<typeof import('$lib/file-export-api')>()),
    chooseFileExportFolder:mocks.choose,previewFileExport:mocks.preview,runFileExportNext:mocks.run,
    retryFileExport:mocks.retry,latestFileExportReceipt:mocks.latest,revealFileExport:mocks.reveal,
}));
vi.mock('$lib/embedding-scope',()=>({listImageIdsForScope:mocks.scope}));
import ExportFolderDialog from './ExportFolderDialog.svelte';
import FileExport from './FileExport.svelte';

function plan(statuses:['ready'|'saved'|'failed','ready'|'saved'|'failed']=['ready','ready']):FileExportReceipt{
    const rows=statuses.map((status,i)=>({image_id:'smart-'+(i?'b':'a'),source:'/mock/'+i+'.png',destination:'/exports/20260607 Event/'+i+'.png',bytes:12,status,error:status==='failed'?'Fixture failure':null}));
    return {id:'plan',destination:'/exports',rows,ready:rows.filter(r=>r.status==='ready').length,saved:rows.filter(r=>r.status==='saved').length,failed:rows.filter(r=>r.status==='failed').length,bytes:24,free_bytes:9000,blocked:null,complete:statuses.every(s=>s==='saved'),receipt_error:null};
}
beforeEach(()=>{
    vi.clearAllMocks(); activeCollection.set(null);activeFolder.set(null);activeSmartCollection.set(null);collections.set([]);
    selectedIds.set(new Set());images.set([]);showRejected.set(false);exportFolderOpen.set(false);exportFolderSmartCollection.set(null);
    mocks.choose.mockResolvedValue({token:'grant',path:'/exports'});mocks.scope.mockResolvedValue(['smart-a','smart-b']);
    mocks.preview.mockResolvedValue(plan());mocks.latest.mockResolvedValue(null);
    mocks.retry.mockResolvedValue(plan(['saved','ready']));
});
afterEach(()=>cleanup());

describe('File export scope, preview and receipt',()=>{
    it('never falls back to the entire library without explicit scope',async()=>{
        render(FileExport);
        expect(screen.getByText('Select images in Grid first.')).toBeVisible();
        expect(screen.getByRole('button',{name:'Preview destinations'})).toBeDisabled();
        expect(mocks.scope).not.toHaveBeenCalled();expect(mocks.preview).not.toHaveBeenCalled();
    });
    it('explicit smart collection beats incidental selection and freezes IDs before destination/preview',async()=>{
        selectedIds.set(new Set(['unrelated-selection']));
        exportFolderSmartCollection.set({id:'smart-1',name:'Five Stars',description:null,collection_type:'smart',filter_json:'{"type":"rule","field":"rating","op":"eq","value":5}',nl_query:null,is_preset:false,sort_order:1,created_at:'2026-01-01',image_count:2});
        exportFolderOpen.set(true);render(ExportFolderDialog);
        await screen.findByText('2 images · Five Stars');
        expect(mocks.scope).toHaveBeenCalledWith({type:'smart',id:'smart-1',filter_json:'{"type":"rule","field":"rating","op":"eq","value":5}',include_rejected:false});
        await fireEvent.click(screen.getByRole('button',{name:'Choose…'}));
        await screen.findByText('/exports');
        selectedIds.set(new Set(['later-selection']));
        await fireEvent.input(screen.getByRole('textbox',{name:'Subfolder template'}),{target:{value:'{collection}/{recipe}'}});
        await fireEvent.click(screen.getByRole('button',{name:'Preview destinations'}));
        await screen.findByText('2 ready · 0 need attention · 24 B');
        expect(mocks.preview).toHaveBeenCalledWith(expect.objectContaining({destination_token:'grant',image_ids:['smart-a','smart-b'],collection:'Five Stars',folder_template:'{collection}/{recipe}'}));
        expect(mocks.run).not.toHaveBeenCalled();
        expect(screen.getByRole('button',{name:'Copy 2 files'})).toBeEnabled();
    });
    it('missing metadata blocks commit; changing a template invalidates the plan',async()=>{
        selectedIds.set(new Set(['smart-a','smart-b']));
        const invalid=plan(['failed','ready']);invalid.rows[0].destination='';invalid.rows[0].error='Missing verified source session';
        mocks.preview.mockResolvedValueOnce(invalid).mockResolvedValueOnce(plan());
        render(FileExport);
        await fireEvent.click(screen.getByRole('button',{name:'Choose…'}));
        await screen.findByText('/exports');
        await fireEvent.input(screen.getByRole('textbox',{name:'Subfolder template'}),{target:{value:'{source_session}'}});
        await fireEvent.click(screen.getByRole('button',{name:'Preview destinations'}));
        await screen.findByText('Missing verified source session');
        expect(screen.getByRole('button',{name:'Copy 1 files'})).toBeDisabled();
        await fireEvent.input(screen.getByRole('textbox',{name:'Subfolder template'}),{target:{value:'Explicit session'}});
        expect(screen.getByRole('button',{name:'Preview destinations'})).toBeEnabled();
        expect(mocks.run).not.toHaveBeenCalled();
        await fireEvent.click(screen.getByRole('button',{name:'Preview destinations'}));
        await screen.findByRole('button',{name:'Copy 2 files'});
    });
    it('partial receipt remains visible; retry does not resubmit successful IDs',async()=>{
        selectedIds.set(new Set(['smart-a','smart-b']));
        mocks.run.mockResolvedValueOnce(plan(['saved','ready'])).mockResolvedValueOnce(plan(['saved','failed'])).mockResolvedValueOnce(plan(['saved','saved']));
        render(FileExport);
        await fireEvent.click(screen.getByRole('button',{name:'Choose…'}));await screen.findByText('/exports');
        await fireEvent.click(screen.getByRole('button',{name:'Preview destinations'}));await fireEvent.click(await screen.findByRole('button',{name:'Copy 2 files'}));
        await screen.findByText('Export incomplete');
        expect(screen.getByText('1 of 2 copied · 1 failed · 0 remaining')).toBeVisible();
        await fireEvent.click(screen.getByRole('button',{name:'Retry failed / remaining'}));
        await screen.findByText('Export complete');
        expect(mocks.retry).toHaveBeenCalledWith('plan');expect(mocks.run).toHaveBeenCalledTimes(3);
        expect(screen.getByText('2 of 2 copied · 0 failed · 0 remaining')).toBeVisible();
    });
});
