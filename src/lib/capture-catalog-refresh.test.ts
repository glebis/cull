import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { ImageWithFile, SelectionRun } from './api';
import { invalidateImageCache, loadImagesForCurrentScope, refreshAfterSessionImport, refreshAfterMcpImport, resetImagePaging } from './image-loading';
import {
    activeFolder, focusedImage, focusedImageOverride, focusedIndex, gridScrollTop, images, selectedIds, selectionAnchorIndex,
    selectionRun, showRejected, similarityViewActive, totalCount, viewMode
} from './stores';

const api = vi.hoisted(() => ({
    getImageCount: vi.fn(), listImages: vi.fn(), listImagesByFolder: vi.fn()
}));
vi.mock('./api', () => api);

const photo = (id: string) => ({image: {id}, path: id + '.RAF', thumbnail_path: id + '.jpg'} as ImageWithFile);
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

describe('MCP imports while the library is open', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        resetImagePaging();
        invalidateImageCache();
        images.set([]);
        selectionRun.set(null);
        selectedIds.set(new Set());
        focusedIndex.set(0);
        activeFolder.set(null);
        showRejected.set(false);
        similarityViewActive.set(false);
        viewMode.set('grid');
        api.getImageCount.mockResolvedValue(2);
    });

    it('keeps the focused thumbnail when an import pushes it past the first page', async () => {
        images.set([original]);
        api.listImages.mockResolvedValueOnce(Array.from({ length: 200 }, (_, i) => photo(String(i))))
            .mockResolvedValueOnce([original]);
        await refreshAfterMcpImport();
        expect(get(images)[0].thumbnail_path).toBe('0.jpg');
        expect(get(focusedIndex)).toBe(200);
        expect(get(focusedImage)).toBe(original);
    });

    it('shows the first thumbnail and ignores a late page and count from an earlier import', async () => {
        let finishPage!: (items: ImageWithFile[]) => void;
        let finishCount!: (count: number) => void;
        api.listImages.mockReturnValueOnce(new Promise(resolve => finishPage = resolve))
            .mockResolvedValueOnce([imported, original]);
        api.getImageCount.mockReturnValueOnce(new Promise(resolve => finishCount = resolve));
        const first = refreshAfterMcpImport();
        await refreshAfterMcpImport();
        finishPage([original]);
        finishCount(1);
        await first;
        expect(get(images)).toEqual([imported, original]);
        expect(get(totalCount)).toBe(2);
    });

    it('retains filtered folder, selection, range anchor and focused ID when a row is inserted', async () => {
        activeFolder.set('/active');
        showRejected.set(true);
        images.set([original]);
        selectedIds.set(new Set([original.image.id]));
        selectionAnchorIndex.set(0);
        gridScrollTop.set(45);
        api.listImagesByFolder.mockResolvedValueOnce([imported, original]);
        await refreshAfterMcpImport();
        expect(api.listImagesByFolder).toHaveBeenCalledWith('/active', 200, 0, true);
        expect(get(images)).toEqual([imported, original]);
        expect(get(focusedImage)).toBe(original);
        expect(get(selectionAnchorIndex)).toBe(1);
        expect(get(selectedIds)).toEqual(new Set([original.image.id]));
        expect(get(gridScrollTop)).toBe(45);
    });

    it('never replaces a photo opened in Loupe while an import refresh was in flight', async () => {
        images.set([original]);
        api.listImages.mockResolvedValueOnce([imported, original]);
        const pending = refreshAfterMcpImport();
        viewMode.set('loupe');
        await pending;
        expect(get(focusedImage)).toBe(original);
    });
});
