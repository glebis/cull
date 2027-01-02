// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import type { ExportManifest } from '$lib/export-types';
import type { ImageWithFile } from '$lib/api';
import { proofTarget, orderProofManifest, type ProofTargetId } from '$lib/proof-export';

const mocks = vi.hoisted(() => ({
    create: vi.fn(), asset: vi.fn(), invoke: vi.fn(), toPng: vi.fn(), reveal: vi.fn(),
}));
vi.mock('$lib/export-api', () => ({createExportManifest: mocks.create, getExportAsset: mocks.asset}));
vi.mock('@tauri-apps/api/core', () => ({invoke: mocks.invoke, convertFileSrc: (path: string) => path}));
vi.mock('@tauri-apps/plugin-opener', () => ({revealItemInDir: mocks.reveal}));
vi.mock('html-to-image', () => ({toPng: mocks.toPng}));

import Export from './Export.svelte';
import { images, selectedIds, zenMode, exportImageOnly } from '$lib/stores';

let run = 0;
const file = (id: string): ImageWithFile => ({
    image: {id}, path: `/mock/${id}.jpg`,
} as ImageWithFile);

function createFixture(ids: string[], preset: ProofTargetId, omitted?: string): ExportManifest {
    const target = proofTarget(preset);
    const returned = ids.filter(id => id !== omitted).reverse();
    return {
        id: `proof-${++run}`, source: {image_ids: ids},
        defaults: {template: 'editorial', colors: {background:'#fff',foreground:'#111',accent:'#555'}, safe_area:{top:10,right:10,bottom:10,left:10}},
        targets: [{id:preset,width:target.width,height:target.height,mime:target.pdf?'application/pdf':'image/jpeg'}],
        assets: returned.map(id => ({id:`asset-${id}`,kind:'source',uri:`cull://images/${id}/original`})),
        slides: returned.map(id => ({
            id:`slide-${id}`,image:{asset_id:`asset-${id}`},text:{headline:`Photo ${id}`,body:'',caption:`Caption ${id}`},
            metadata:{alt:`Image ${id}`},overlay:{scrim:{direction:'to top',from:'transparent',to:'black'},text_color:'white'},
        })),
    } as ExportManifest;
}

beforeEach(() => {
    vi.clearAllMocks();
    vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
    images.set([file('z'),file('a'),file('unselected')]);
    selectedIds.reset(new Set());
    zenMode.set(false);
    exportImageOnly.set(false);
    mocks.create.mockImplementation(async (ids: string[], presets: ProofTargetId[]) => createFixture(ids,presets[0]));
    mocks.asset.mockImplementation(async (uri: string) => ({data_url:`data:image/png;base64,${uri.split('/')[3]}`}));
    mocks.toPng.mockResolvedValue('data:image/png;base64,AAAA');
    mocks.invoke.mockImplementation(async (command: string, args: Record<string,string>) =>
        command === 'assemble_export_pdf' ? '/mock/proof.pdf' : `/mock/${args.slideId}.png`);
    mocks.reveal.mockResolvedValue(undefined);
    vi.spyOn(HTMLImageElement.prototype,'complete','get').mockReturnValue(true);
    vi.spyOn(HTMLImageElement.prototype,'naturalWidth','get').mockReturnValue(800);
});
afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    selectedIds.reset();
    images.set([]);
    zenMode.set(false);
    exportImageOnly.set(false);
});

async function ready() {
    await waitFor(() => expect(screen.getByRole('button',{name:'Create proof PDF'})).toBeEnabled());
}
describe('truthful proof composition', () => {
    it('has no preview or export IPC when no images are explicitly selected', async () => {
        render(Export);
        expect(screen.getByText('Select images in Grid to create a proof.')).toBeVisible();
        expect(screen.getByRole('button',{name:'Create proof PDF'})).toBeDisabled();
        window.dispatchEvent(new CustomEvent('cull-export-launch'));
        expect(mocks.create).not.toHaveBeenCalled();
        expect(mocks.invoke).not.toHaveBeenCalled();
    });

    it('refuses partial off-page selection rather than silently dropping an ID', () => {
        selectedIds.reset(new Set(['z','not-loaded']));
        render(Export);
        expect(screen.getByText(/Some selected images are not loaded/)).toBeVisible();
        expect(screen.getByRole('button',{name:'Create proof PDF'})).toBeDisabled();
        expect(mocks.create).not.toHaveBeenCalled();
    });

    it('preserves selected grid order against unordered native manifest; captions bind to the correct ID and can be cleared', async () => {
        selectedIds.reset(new Set(['a','z']));
        const {container} = render(Export);
        await ready();
        expect(mocks.create).toHaveBeenCalledWith(['z','a'],['portfolio_pdf'],undefined,'editorial');
        expect(mocks.asset.mock.calls.every((args) => args[1]==='preview')).toBe(true);
        const cards = container.querySelectorAll('.preview-card');
        expect(cards).toHaveLength(2);
        expect(cards[0]).toHaveTextContent('z.jpg');
        expect(cards[0]).toHaveTextContent('Photo z');
        expect(cards[1]).toHaveTextContent('a.jpg');
        await fireEvent.click(screen.getByRole('button',{name:/Page text/}));
        await fireEvent.input(screen.getByRole('textbox',{name:'Caption for z.jpg'}),{target:{value:''}});
        expect(cards[0]).not.toHaveTextContent('Caption z');
        expect(cards[1]).toHaveTextContent('Caption a');
        await fireEvent.click(screen.getByRole('button',{name:'Create proof PDF'}));
        await screen.findByText('Proof PDF · 2 pages');
        expect(mocks.toPng).toHaveBeenCalledTimes(2);
        expect(mocks.invoke.mock.calls.map(([command,args])=>[command,args.slideId??args.slideIds])).toEqual([
            ['save_export_image','slide-z'],['save_export_image','slide-a'],['assemble_export_pdf',['slide-z','slide-a']],
        ]);
        await fireEvent.click(screen.getByRole('button',{name:'Reveal in Finder'}));
        expect(mocks.reveal).toHaveBeenCalledWith('/mock/proof.pdf');
    });

    it('blocks an incomplete backend manifest, instead of rendering only the available subset', async () => {
        selectedIds.reset(new Set(['z','a']));
        mocks.create.mockImplementationOnce(async (ids, presets)=>createFixture(ids,presets[0],'a'));
        render(Export);
        expect(await screen.findByRole('alert')).toHaveTextContent('One or more selected images are unavailable');
        expect(screen.getByRole('button',{name:'Create proof PDF'})).toBeDisabled();
        expect(mocks.asset).not.toHaveBeenCalled();
        expect(mocks.invoke).not.toHaveBeenCalled();
    });

    it('refuses duplicate and foreign asset IDs rather than guessing which image is intended', () => {
        const duplicate = createFixture(['z','a'],'portfolio_pdf');
        duplicate.slides[1].image.asset_id = duplicate.slides[0].image.asset_id;
        expect(() => orderProofManifest(duplicate,['z','a'],'portfolio_pdf')).toThrow(/duplicate/);
        const foreign = createFixture(['z','a'],'portfolio_pdf');
        foreign.assets[0].uri = 'cull://images/unselected/original';
        expect(() => orderProofManifest(foreign,['z','a'],'portfolio_pdf')).toThrow(/unexpected source/);
    });

    it('stops before writing if a selection changes during the render', async () => {
        selectedIds.reset(new Set(['z']));
        let release!: (value:string) => void;
        mocks.toPng.mockImplementationOnce(() => new Promise<string>(resolve => { release = resolve; }));
        render(Export);
        await ready();
        await fireEvent.click(screen.getByRole('button',{name:'Create proof PDF'}));
        await waitFor(()=>expect(mocks.toPng).toHaveBeenCalledTimes(1));
        selectedIds.reset(new Set(['a']));
        release('data:image/png;base64,AAAA');
        await screen.findByText('Proof export incomplete');
        expect(mocks.invoke).not.toHaveBeenCalled();
    });

    it('reports the true PNG output, not the backend preset’s JPEG label', async () => {
        selectedIds.reset(new Set(['z']));
        render(Export);
        await ready();
        await fireEvent.change(screen.getByRole('combobox',{name:'Output'}),{target:{value:'web_responsive'}});
        const save = await screen.findByRole('button',{name:'Save PNG slides'});
        await waitFor(()=>expect(save).toBeEnabled());
        await fireEvent.click(save);
        await screen.findByText('1 PNG slide saved');
        expect(mocks.invoke.mock.calls.map(([command])=>command)).toEqual(['save_export_image']);
        expect(mocks.toPng.mock.calls[0][1]).toMatchObject({width:1600,height:1000});
    });

    it('exposes an honest partial PNG result on PDF failure, then creates a new output folder', async () => {
        selectedIds.reset(new Set(['z']));
        mocks.invoke.mockImplementationOnce(async () => '/mock/saved-page.png');
        mocks.invoke.mockRejectedValueOnce(new Error('PDF assembly failed'));
        render(Export);
        await ready();
        await fireEvent.click(screen.getByRole('button',{name:'Create proof PDF'}));
        await screen.findByText('Proof export incomplete');
        expect(screen.getByText(/1 PNG page was saved/)).toBeVisible();
        const firstId = mocks.invoke.mock.calls[0][1].manifestId;
        await fireEvent.click(screen.getByRole('button',{name:'Create proof PDF'}));
        await screen.findByText('Proof PDF · 1 page');
        expect(mocks.invoke.mock.calls[2][1].manifestId).not.toBe(firstId);
    });

    it('preserves image-only presentation without export controls or page text', async () => {
        selectedIds.reset(new Set(['z']));
        const {container} = render(Export);
        await ready();
        zenMode.set(true);
        exportImageOnly.set(true);
        await waitFor(()=>expect(container.querySelector('.image-only-grid img')).toBeVisible());
        expect(screen.queryByRole('button',{name:'Create proof PDF'})).not.toBeInTheDocument();
        expect(screen.queryByText('Photo z')).not.toBeInTheDocument();
        window.dispatchEvent(new CustomEvent('cull-export-launch'));
        expect(mocks.invoke).not.toHaveBeenCalled();
    });
});
