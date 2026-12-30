// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import PreviewDisplay from './PreviewDisplay.svelte';

const api = vi.hoisted(() => ({
    events: new Map<string, (event: unknown) => void>(),
    getPreviewState: vi.fn(),
    renderPdfPage: vi.fn(),
    getImagesByIds: vi.fn(),
    getImageHistogram: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({
    emit: vi.fn(),
    listen: async (name: string, handler: (event: unknown) => void) => {
        api.events.set(name,handler);
        return () => api.events.delete(name);
    },
}));
vi.mock('$lib/api', () => ({
    ...api, isRawFormat: () => true,
    getMediaAssetForImage: async () => ({id:'asset',page_count:12}),
    listPdfPages: async () => [{page_index:6,width_points:400,height_points:600}],
}));
vi.mock('@tauri-apps/api/core', () => ({convertFileSrc: (path:string) => path}));
afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

it('keeps a newer event, refreshes metadata, releases replaced frames and invalidates rendering on blank', async () => {
    let resize!: (entries: unknown[]) => void;
    vi.stubGlobal('ResizeObserver', class {
        constructor(handler: typeof resize) { resize = handler; }
        observe() {}
        disconnect() {}
    });
    vi.stubGlobal('matchMedia', () => ({ addEventListener() {}, removeEventListener() {} }));
    vi.stubGlobal('Image', class {
        naturalWidth=1024;
        naturalHeight=1536;
        async decode() {}
    });
    let count = 0;
    const revoke = vi.fn();
    vi.stubGlobal('URL', class extends URL {
        static createObjectURL() { return 'blob:frame-' + ++count; }
        static revokeObjectURL = revoke;
    });
    const initial = { image_id:'pdf',image_ids:['pdf'],layout:'single',version:2,pdf_page_index:6,
        overlay:{showFilename:true,showHistogram:true,showDimensions:true,showRating:true,showDecision:true} };
    const publish = (changes: object) => api.events.get('preview:state-changed')!({payload:{...initial,...changes}});
    let failInitial!: () => void;
    api.getPreviewState.mockImplementation(() => new Promise((_resolve,reject) => { failInitial = () => reject(Error('late')); }));
    const item = {image:{id:'pdf',format:'pdf'},path:'/fixture.pdf'};
    api.getImagesByIds.mockResolvedValue([item]);
    api.renderPdfPage.mockResolvedValue(new ArrayBuffer(16));
    const {container} = render(PreviewDisplay);
    await waitFor(() => expect(api.getPreviewState).toHaveBeenCalledOnce());
    publish({});
    await screen.findByText('Page 7/12');
    failInitial();
    await tick();
    expect(screen.getByText('400 × 600 pt · 1024 × 1536 px')).toBeTruthy();
    expect(api.getImageHistogram).not.toHaveBeenCalled();
    expect(container.querySelector('.histogram-panel')).toBeNull();
    api.getImagesByIds.mockResolvedValue([{...item,selection:{star_rating:4,decision:'pick'}}]);
    await screen.findByText('4 stars',{}, {timeout:3000});
    expect(screen.getByText('pick')).toBeTruthy();
    expect(api.renderPdfPage).toHaveBeenCalledOnce();
    for (const width of [2500,3500]) {
        const previous = count;
        resize([{contentRect:{width,height:900}}]);
        await waitFor(() => expect(revoke).toHaveBeenCalledWith('blob:frame-' + previous));
    }
    let complete!: () => void;
    api.renderPdfPage.mockImplementationOnce(() => new Promise(resolve => {complete = () => resolve(new ArrayBuffer(16));}));
    publish({version:3,pdf_page_index:7});
    await waitFor(() => expect(complete).toBeTypeOf('function'));
    publish({version:4,blanked:true});
    complete();
    await tick();
    await new Promise(resolve => setTimeout(resolve,10));
    expect(container.querySelector('[data-state=blanked]')).toBeTruthy();
    expect(container.querySelector('img')).toBeNull();
    expect(revoke).toHaveBeenCalledTimes(count);
});
