// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import Loupe from './Loupe.svelte';
import { focusedIndex, images } from '$lib/stores';
import type { ImageWithFile } from '$lib/api';

const sensor = vi.hoisted(() => vi.fn());

vi.mock('@tauri-apps/api/core', () => ({
    convertFileSrc: (path: string) => `asset://${path}`,
}));
vi.mock('$lib/api', () => ({
    cropImage: vi.fn(),
    getDetections: vi.fn().mockResolvedValue([]),
    getGenerationRun: vi.fn().mockResolvedValue(null),
    getImageFileBytes: vi.fn(() => new Promise(() => {})),
    getImageHistogram: vi.fn(),
    getImagesByIds: vi.fn().mockResolvedValue([]),
    getMediaAssetForImage: vi.fn(),
    getRafSensorPreview: sensor,
    getVisionMetadata: vi.fn().mockResolvedValue([]),
    isRawFormat: (format: string) => format.toLowerCase() === 'raf',
    listPdfPages: vi.fn(),
    regenerateSingleThumbnail: vi.fn(),
}));

function raf(id: string): ImageWithFile {
    return {
        image: {
            id, sha256_hash: id, width: 4000, height: 3000, format: 'RAF',
            file_size: 4096, created_at: '', imported_at: '', ai_prompt: null,
            raw_metadata: null,
        },
        path: `/test/${id}.raf`,
        thumbnail_path: `/Users/test/Library/Application Support/com.glebkalinin.cull/thumbnails/${id}.jpg`,
        selection: null, source_label: null, missing_at: null,
    };
}

function payload() {
    const bytes = new ArrayBuffer(12);
    const view = new DataView(bytes);
    view.setUint32(0, 11648, true);
    view.setUint32(4, 8736, true);
    view.setUint16(8, 0xffd8);
    return bytes;
}

beforeEach(() => {
    vi.stubGlobal('ResizeObserver', class {
        observe() {}
        disconnect() {}
    });
    vi.stubGlobal('URL', class extends URL {
        static createObjectURL = vi.fn(() => 'blob:raw-render');
        static revokeObjectURL = vi.fn();
    });
    images.set([raf('first')]);
    focusedIndex.set(0);
});

afterEach(() => {
    cleanup();
    sensor.mockReset();
    images.set([]);
    focusedIndex.set(0);
    vi.unstubAllGlobals();
});

describe('Fuji RAW Loupe', () => {
    it('shows the embedded preview immediately and replaces it with the sensor render', async () => {
        sensor.mockResolvedValue(payload());
        render(Loupe);
        expect(screen.getByAltText('first.raf')).toHaveAttribute('src', 'asset:///Users/test/Library/Application Support/com.glebkalinin.cull/thumbnails/first.jpg');
        expect(await screen.findByText('RAW sensor')).toBeVisible();
        expect(screen.getByText('11648x8736')).toBeVisible();
        expect(document.querySelector('.overlay-bar .fmt')).toBeNull();
        expect(screen.getByAltText('first.raf')).toHaveAttribute('src', 'blob:raw-render');
    });

    it('keeps the existing image until the sensor JPEG is decoded', async () => {
        let finish!: () => void;
        const pending = new Promise<void>(resolve => { finish = resolve; });
        const decode = vi.fn(() => pending);
        vi.stubGlobal('Image', class { decode = decode; });
        sensor.mockResolvedValue(payload());
        render(Loupe);
        await waitFor(() => expect(decode).toHaveBeenCalledOnce());
        expect(screen.queryByText('RAW sensor')).toBeNull();
        expect(screen.getByAltText('first.raf').getAttribute('src')).toContain('first.jpg');
        finish();
        expect(await screen.findByText('RAW sensor')).toBeVisible();
    });

    it('does not apply a late result to a newer photo and labels an offline fallback', async () => {
        let finish!: (value: ArrayBuffer) => void;
        sensor.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
        sensor.mockRejectedValueOnce('Reconnect the card');
        images.set([raf('first'), raf('second')]);
        render(Loupe);
        await waitFor(() => expect(sensor).toHaveBeenCalledWith('first'));
        focusedIndex.set(1);
        await tick();
        finish(payload());
        expect(await screen.findByText('Embedded preview · RAW unavailable')).toBeVisible();
        expect(screen.getByAltText('second.raf')).toHaveAttribute('src', 'asset:///Users/test/Library/Application Support/com.glebkalinin.cull/thumbnails/second.jpg');
        expect(URL.createObjectURL).not.toHaveBeenCalled();
    });
});

it('omits redundant JPEG but preserves mismatched format and dimensions', async () => {
    const file = raf('photograph');
    file.path = '/test/photograph.JPG';
    file.image.format = 'jpeg';
    images.set([file]);
    const { container } = render(Loupe);
    await tick();
    const strip = container.querySelector('.overlay-bar')!;
    expect(strip.querySelector('.fmt')).toBeNull();
    expect(strip.querySelector('.dim')).toHaveTextContent('4000x3000');
    expect(strip.textContent).not.toMatch(/\|\s*\|/);
    images.set([{ ...file, path: '/test/extensionless' }]);
    await tick();
    expect(strip.querySelector('.fmt')).toHaveTextContent('jpeg');
});
