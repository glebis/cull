// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import Develop from './Develop.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('$lib/api', () => ({ getRafSensorPreview: vi.fn() }));

afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    localStorage.clear();
});

it('keeps the Loupe handoff out of PNG export even when both previews have identical sizes', async () => {
    // WKWebView can reject toDataURL on a canvas that ever drew the Loupe asset.
    const initial = new Image();
    Object.defineProperties(initial, {
        naturalWidth: {value: 32}, naturalHeight: {value: 24}, complete: {value: true}
    });
    const loupe = new Set<HTMLCanvasElement>();
    const rendered = new Set<HTMLCanvasElement>();
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    Object.assign(HTMLDialogElement.prototype, {
        showModal(this: HTMLDialogElement) { this.open = true; },
        close(this: HTMLDialogElement) { this.open = false; }
    });
    HTMLElement.prototype.scrollIntoView = vi.fn();
    const pixels = (width: number, height: number) => ({
        width, height, data: new Uint8ClampedArray(width * height * 4)
    });
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function(this: HTMLCanvasElement) {
        return {
            drawImage: (img: CanvasImageSource) => { if (img === initial) loupe.add(this); },
            createImageData: pixels,
            getImageData: (_x: number, _y: number, w: number, h: number) => pixels(w, h),
            putImageData: () => rendered.add(this)
        } as unknown as CanvasRenderingContext2D;
    });
    vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockImplementation(function(this: HTMLCanvasElement) {
        if (loupe.has(this)) throw new DOMException('Loupe surface', 'SecurityError');
        return rendered.has(this) ? 'data:image/png;base64,UkFX' : '';
    });

    const raw = new ArrayBuffer(28 + 32 * 24 * 6);
    const header = new DataView(raw);
    for (const [pos, value] of [[0,32],[4,24],[12,32],[16,24]]) header.setUint32(pos, value, true);
    header.setUint32(8, 0x484c4432);
    header.setFloat64(20, 1, true);
    let resolve!: (packet: ArrayBuffer) => void;
    const pending = new Promise<ArrayBuffer>(r => { resolve = r; });
    vi.mocked(invoke).mockImplementation(async (command, args) => {
        if (command === 'develop_export') return 'test.png';
        const route = (args as {route?: string}).route;
        if (route === 'film') return new ArrayBuffer(0);
        if (route === 'libraw-highlights') return pending;
        throw Error('Unsupported Apple RAW');
    });
    render(Develop, { id:'test', hash:'test', filename:'test.RAF', raf:true, close:vi.fn(), initial });
    expect(loupe.size).toBe(1);
    expect([...loupe][0].hidden).toBe(false);
    const publish = screen.getByRole('button', {name:'Export…'});
    expect(publish.hasAttribute('disabled')).toBe(true);
    resolve(raw);
    await waitFor(() => expect(publish.hasAttribute('disabled')).toBe(false));
    await fireEvent.click(publish);
    await fireEvent.click(screen.getByRole('button', {name:'Export PNG copy'}));
    expect(invoke).toHaveBeenCalledWith('develop_export', expect.objectContaining({png:'UkFX'}));
    expect([...loupe][0].hidden).toBe(true);
});
