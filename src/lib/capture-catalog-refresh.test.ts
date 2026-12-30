import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { ImageWithFile, SelectionRun } from './api';
import { invalidateImageCache, loadImagesForCurrentScope, refreshAfterSessionImport, resetImagePaging } from './image-loading';
import {
    activeFolder, focusedImage, focusedImageOverride, focusedIndex, gridScrollTop, images, selectedIds,
    selectionRun, showRejected, similarityViewActive, totalCount, viewMode
} from './stores';

const api = vi.hoisted(() => ({
    getImageCount: vi.fn(), listImages: vi.fn(), listImagesByFolder: vi.fn()
}));
vi.mock('./api', () => api);

const photo = (id: string) => ({image: {id}, path: id + '.RAF'} as ImageWithFile);
const original = photo('in-progress');
const imported = photo('new-session');

describe('remote Session arrival in the desktop catalog', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        resetImagePaging();
        invalidateImageCache();
        images.set([]);
        selectionRun.set(null);
        selectedIds.set(new Set());
        focusedIndex.set(0);
        focusedImageOverride.set(null);
        activeFolder.set(null);
        showRejected.set(false);
        similarityViewActive.set(false);
        viewMode.set('grid');
        totalCount.set(0);
        api.listImages.mockResolvedValue([imported, original]);
        api.getImageCount.mockResolvedValue(2);
    });

    it('fills an empty All Images grid and count even if its earlier empty page was cached', async () => {
        api.listImages.mockResolvedValueOnce([]);
        api.getImageCount.mockResolvedValueOnce(0);
        await loadImagesForCurrentScope();
        await refreshAfterSessionImport();
        expect(get(images)).toEqual([imported, original]);
        expect(get(totalCount)).toBe(2);
        expect(api.listImages).toHaveBeenCalledTimes(2);
        expect(get(viewMode)).toBe('grid');
    });

    it('leaves the photo in Loupe selected when the new first page would shift its index', async () => {
        api.listImages.mockResolvedValueOnce([original]);
        await loadImagesForCurrentScope();
        viewMode.set('loupe');
        selectedIds.set(new Set([original.image.id]));
        await refreshAfterSessionImport();
        expect(get(focusedImage)).toBe(original);
        expect(get(totalCount)).toBe(2);
        expect(get(selectedIds)).toEqual(new Set([original.image.id]));
        expect(api.listImages).toHaveBeenCalledTimes(1);
        viewMode.set('grid');
        await loadImagesForCurrentScope();
        expect(get(images)).toEqual([imported, original]);
    });

    it('refreshes counts without clearing a direct target, a folder filter or a similarity result', async () => {
        focusedImageOverride.set(original);
        await refreshAfterSessionImport();
        expect(get(focusedImage)).toBe(original);
        focusedImageOverride.set(null);
        activeFolder.set('/active');
        showRejected.set(true);
        await refreshAfterSessionImport();
        expect(api.getImageCount).toHaveBeenLastCalledWith(true);
        expect(get(activeFolder)).toBe('/active');
        activeFolder.set(null);
        similarityViewActive.set(true);
        await refreshAfterSessionImport();
        expect(get(similarityViewActive)).toBe(true);
        expect(api.listImages).not.toHaveBeenCalled();
        expect(api.listImagesByFolder).not.toHaveBeenCalled();
    });

    it('keeps a Session cache invalid even after focus and scroll move in the old list', async () => {
        const next = photo('beside');
        api.listImages.mockResolvedValueOnce([original, next]);
        await loadImagesForCurrentScope();
        viewMode.set('loupe');
        await refreshAfterSessionImport();
        focusedIndex.set(1);
        gridScrollTop.set(30);
        expect(get(focusedImage)).toBe(next);
        expect(api.listImages).toHaveBeenCalledTimes(1);
        viewMode.set('grid');
        await loadImagesForCurrentScope();
        expect(get(images)).toEqual([imported, original]);
        await loadImagesForCurrentScope();
        expect(api.listImages).toHaveBeenCalledTimes(2);
    });

    it('does not take over a Selection Mode run', async () => {
        selectionRun.set({id: 'working'} as SelectionRun);
        totalCount.set(8);
        await refreshAfterSessionImport();
        expect(get(totalCount)).toBe(8);
        expect(api.getImageCount).not.toHaveBeenCalled();
        expect(api.listImages).not.toHaveBeenCalled();
    });
});
