// @vitest-environment jsdom
import {afterEach,beforeEach,describe,expect,it,vi} from 'vitest';
import '@testing-library/jest-dom/vitest';
import {cleanup,render,screen,waitFor} from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import {get} from 'svelte/store';

const task=vi.hoisted(()=>({
    open:vi.fn(), preview:vi.fn(), confirm:vi.fn(), refresh:vi.fn(), toast:vi.fn(),
}));
vi.mock('@tauri-apps/api/core',()=>({Channel:class {}}));
vi.mock('@tauri-apps/plugin-dialog',()=>({open:task.open}));
vi.mock('$lib/api',()=>({
    previewCaptureOne:task.preview, importCaptureOne:task.confirm, listCollections:async()=>[],
}));
vi.mock('$lib/image-loading',()=>({loadImagesForCurrentScope:task.refresh}));
vi.mock('$lib/stores',async()=>{
    const {writable}=await import('svelte/store');
    return {
        activeCanvas:writable(), activeCollection:writable(), activeDetectedClass:writable(),
        activeFolder:writable(), activeSession:writable(), activeSmartCollection:writable(),
        collections:writable(), focusedIndex:writable(), importBatchFilter:writable(),
        importBatchImageIds:writable(), selectedIds:writable(), sessionCanvases:writable(),
        showRejected:writable(false), showToast:task.toast, viewMode:writable(),
    };
});

import {activeCollection,viewMode} from '$lib/stores';
import CaptureOneImport from './CaptureOneImport.svelte';

const source='/disposable/October/Photo.cosessiondb';
const plan={
    root:'/disposable/October',token:'validated',originals:19,rated:5,settings:19,
    linked:6,outputs:7,drafts:3,masks:2,trash:10,warnings:['Review the mask before export.'],
};
const action=(name:string)=>screen.getByRole('button',{name});
const heading=()=>screen.getByRole('heading',{name:'Import Capture One Session'});
async function setup(){
    const user=userEvent.setup();
    render(CaptureOneImport);
    window.dispatchEvent(new Event('open-capture-one'));
    await waitFor(()=>expect(heading()).toHaveFocus());
    return user;
}

describe('Session preview and confirmation',()=>{
    beforeEach(()=>{
        vi.clearAllMocks();
        task.open.mockResolvedValue(source);
        task.preview.mockResolvedValue(plan);
    });
    afterEach(cleanup);

    it('returns focus after cancelling the picker, previewing and going back',async()=>{
        const user=await setup();
        task.open.mockResolvedValueOnce(null);
        await user.click(action('Choose session…'));
        await waitFor(()=>expect(heading()).toHaveFocus());
        expect(task.preview).not.toHaveBeenCalled();
        await user.click(action('Choose session…'));
        expect(task.preview).toHaveBeenCalledWith(source);
        expect(screen.getByText('Photo.cosessiondb')).toBeVisible();
        expect(screen.getByText(/Skipping 10 in Trash/)).toBeVisible();
        expect(screen.getByText(/1 unlinked output/)).toBeVisible();
        await waitFor(()=>expect(heading()).toHaveFocus());
        await user.click(screen.getByText('Review import notes (1)'));
        expect(screen.getByText(plan.warnings[0])).toBeVisible();
        await user.click(action('Back'));
        await waitFor(()=>expect(heading()).toHaveFocus());
        await user.keyboard('{Escape}');
        expect(screen.queryByRole('dialog')).toBeNull();
        expect(task.confirm).not.toHaveBeenCalled();
    });
    it('keeps zero-source and failed previews out of the importer',async()=>{
        const user=await setup();
        task.preview.mockRejectedValueOnce('Unsupported catalog.').mockResolvedValueOnce({...plan,originals:0});
        await user.click(action('Choose folder…'));
        expect(task.open).toHaveBeenCalledWith({directory:true});
        expect(await screen.findByRole('alert')).toHaveTextContent('Unsupported catalog');
        await user.click(action('Choose folder…'));
        expect(action('Import collection')).toBeDisabled();
        expect(screen.getByRole('alert')).toHaveTextContent('No supported originals');
        await user.keyboard('{Escape}');
        expect(screen.queryByRole('dialog')).toBeNull();
        expect(task.confirm).not.toHaveBeenCalled();
    });
    it('commits once against the checked source and ignores late or backwards progress',async()=>{
        const user=await setup();
        let done!:(value:unknown)=>void;
        task.confirm.mockImplementationOnce(()=>new Promise(resolve=>{done=resolve}));
        await user.click(action('Choose session…'));
        expect(task.confirm).not.toHaveBeenCalled();
        await user.click(action('Import collection'));
        const progress=task.confirm.mock.calls[0][2];
        expect(task.confirm).toHaveBeenCalledWith(source,plan.token,progress);
        expect(action('Cancel')).toBeDisabled();
        await user.keyboard('{Escape}');
        await user.click(action('Import collection'));
        expect(task.confirm).toHaveBeenCalledTimes(1);
        progress.onmessage(12);progress.onmessage(3);progress.onmessage(21);
        await waitFor(()=>expect(screen.getByRole('progressbar')).toHaveValue(12));
        progress.onmessage(19);
        await waitFor(()=>expect(screen.getByRole('status')).toHaveTextContent('Finishing import'));
        done({collection:'only-october',added:19,existing:0,cache_errors:0});
        await waitFor(()=>expect(task.refresh).toHaveBeenCalledTimes(1));
        expect(get(activeCollection)).toBe('only-october');
        expect(get(viewMode)).toBe('grid');
        progress.onmessage(18);
        expect(screen.queryByRole('dialog')).toBeNull();
        expect(screen.queryByRole('status')).toBeNull();
    });
    it('reopens source selection after a stale token and keeps the keyboard in the modal',async()=>{
        const user=await setup();
        task.confirm.mockRejectedValueOnce('Session changed. Preview again.');
        await user.click(action('Choose session…'));
        await user.click(action('Import collection'));
        expect(await screen.findByRole('alert')).toHaveTextContent('Session changed');
        expect(screen.queryByRole('button',{name:'Import collection'})).toBeNull();
        await waitFor(()=>expect(heading()).toHaveFocus());
        await user.keyboard('{Escape}');
        expect(screen.queryByRole('dialog')).toBeNull();
        expect(task.refresh).not.toHaveBeenCalled();
    });
});
