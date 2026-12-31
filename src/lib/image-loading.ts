import { get } from 'svelte/store';
import {
    activeCollection,
    activeDetectedClass,
    activeFolder,
    activeReferencedFolder,
    activeSmartCollection,
    focusedImageOverride,
    focusedIndex,
    gridScrollTop,
    imageLoadState,
    images,
    importBatchFilter,
    importBatchImageIds,
    minSizeFilter,
    selectionAnchorIndex,
    selectionRun,
    showMissing,
    showRejected,
    similarityViewActive,
    totalCount,
    viewMode,
} from './stores';
import {
    evaluateSmartCollection,
    getBatchImages,
    getImageCount,
    listCollectionImages,
    listImagesByDetectedClass,
    listImages,
    listImagesByFolder,
    listImagesFiltered,
    listImagesInReferencedFolder,
    type ImageWithFile,
} from './api';
import { formatLibraryLoadError } from './library-view-state';
import { currentLibraryScope, libraryScopeKey, type LibraryScope } from './library-scope';

export const IMAGE_PAGE_SIZE = 200;
export const IMAGE_OVERVIEW_PAGE_SIZE = 5_000;
const MAX_SCOPE_CACHE_ENTRIES = 5;
const LIBRARY_LOAD_TIMEOUT_MS = 15_000;

export interface ImageLoadOptions {
    resetFocus?: boolean;
    force?: boolean;
    minItems?: number;
    invalidateCache?: boolean;
    throwOnError?: boolean;
    preserveGridTarget?: boolean;
}

interface PageResult {
    items: ImageWithFile[];
    rawCount: number;
}

interface CachedScopeState {
    items: ImageWithFile[];
    nextOffset: number;
    hasMore: boolean;
    focusedIndex: number;
    scrollTop: number;
}

async function withLibraryLoadTimeout<T>(operation: Promise<T>): Promise<T> {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<never>((_, reject) => {
        timer = setTimeout(() => {
            reject(new Error('Library load timed out after 15 seconds'));
        }, LIBRARY_LOAD_TIMEOUT_MS);
    });

    try {
        return await Promise.race([operation, timeout]);
    } finally {
        if (timer !== undefined) clearTimeout(timer);
    }
}

let activeScopeKey = '';
let nextOffset = 0;
let hasMore = false;
let loading = false;
let loadingMore = false;
let loadError: string | null = null;
let loadedOnce = false;
let requestSeq = 0;
let countSeq = 0;
// Focus, scrolling and paging update the current scope cache. A Session
// arriving in the background must keep the old page usable but uncacheable
// until a new first page has actually come back.
let sessionVersion = 0;
let pageVersion = 0;
const scopeCache = new Map<string, CachedScopeState>();

function scopeKey(scope: LibraryScope): string {
    const missingKey = get(showMissing) ? 'with-missing' : 'without-missing';
    return `${libraryScopeKey(scope)}:${missingKey}`;
}

function applyMissingFilter(items: ImageWithFile[]): ImageWithFile[] {
    if (get(showMissing)) return items;
    return items.filter(img => !img.missing_at);
}

async function fetchPage(scope: LibraryScope, offset: number, limit: number): Promise<PageResult> {
    const includeRejected = scope.include_rejected;
    switch (scope.type) {
        case 'import_batch': {
            const items = offset === 0 ? await getBatchImages(scope.batch_id, includeRejected) : [];
            return { items: applyMissingFilter(items), rawCount: 0 };
        }
        case 'smart': {
            const items = await evaluateSmartCollection(scope.filter_json, limit, offset, includeRejected);
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
        case 'collection': {
            const items = await listCollectionImages(scope.id, limit, offset, includeRejected);
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
        case 'detected_class': {
            const items = await listImagesByDetectedClass(scope.class_name, limit, offset, includeRejected);
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
        case 'folder': {
            const items = await listImagesByFolder(scope.path, limit, offset, includeRejected);
            const filtered = scope.min_size > 0
                ? items.filter(img => img.image.width >= scope.min_size && img.image.height >= scope.min_size)
                : items;
            return { items: applyMissingFilter(filtered), rawCount: items.length };
        }
        case 'referenced_folder': {
            const items = await listImagesInReferencedFolder(
                scope.source_id,
                scope.relative_path,
                scope.recursive,
                limit,
                offset,
                includeRejected,
            );
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
        case 'filtered': {
            const items = await listImagesFiltered(scope.min_size, scope.min_size, limit, offset, includeRejected);
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
        case 'all': {
            const items = await listImages(limit, offset, includeRejected);
            return { items: applyMissingFilter(items), rawCount: items.length };
        }
    }
}

function setLoadState() {
    imageLoadState.set({ loading, loadingMore, hasMore, error: loadError, loaded: loadedOnce });
}

function rememberScopeState(key = activeScopeKey) {
    if (!key || pageVersion !== sessionVersion) return;
    const cached: CachedScopeState = {
        items: get(images),
        nextOffset,
        hasMore,
        focusedIndex: get(focusedIndex),
        scrollTop: get(gridScrollTop),
    };
    scopeCache.delete(key);
    scopeCache.set(key, cached);
    while (scopeCache.size > MAX_SCOPE_CACHE_ENTRIES) {
        const oldest = scopeCache.keys().next().value;
        if (!oldest) break;
        scopeCache.delete(oldest);
    }
}

images.subscribe(() => {
    rememberScopeState();
});

focusedIndex.subscribe(() => {
    rememberScopeState();
});

gridScrollTop.subscribe(() => {
    rememberScopeState();
});

export function resetImagePaging() {
    activeScopeKey = '';
    nextOffset = 0;
    hasMore = false;
    loading = false;
    loadingMore = false;
    loadError = null;
    requestSeq++;
    setLoadState();
}

/** While a Selection Mode run owns the view, library scope loads are paused;
 *  the run's own loaders fill the shared image stores instead. Leaving the
 *  mode clears the run before reloading the library scope. */
function selectionModeOwnsView(): boolean {
    return get(selectionRun) !== null;
}

export function invalidateImageCache() {
    scopeCache.clear();
}

export function clearImageScope() {
    importBatchFilter.set(null);
    importBatchImageIds.set([]);
    activeSmartCollection.set(null);
    activeCollection.set(null);
    activeDetectedClass.set(null);
    activeFolder.set(null);
    activeReferencedFolder.set(null);
    minSizeFilter.set(0);
}

export async function refreshImageCount() {
    const seq = ++countSeq;
    const count = await getImageCount(get(showRejected));
    if (seq === countSeq) totalCount.set(count);
}

function libraryGridActive() {
    return get(viewMode) === 'grid' && !selectionModeOwnsView()
        && !get(focusedImageOverride) && !get(similarityViewActive);
}

export async function refreshAfterMcpImport() {
    sessionVersion++;
    invalidateImageCache();
    if (!libraryGridActive()) return refreshImageCount();
    await loadImagesForCurrentScope({
        resetFocus: false, force: true, throwOnError: true,
        minItems: get(images).length, preserveGridTarget: true,
    });
}

/** A local tool can finish a Session import before the user opens the tray.
 * Populate an empty default grid. Reloading a populated grid by index could
 * replace the photo in Loupe or Develop with a different image. */
export async function refreshAfterSessionImport() {
    sessionVersion++;
    invalidateImageCache();
    if (selectionModeOwnsView()) return;
    if (get(viewMode) === 'grid' && !get(images).length && !get(focusedImageOverride)
        && !get(similarityViewActive) && currentLibraryScope().type === 'all') {
        await loadImagesForCurrentScope({ resetFocus: false, force: true, throwOnError: true });
    } else {
        await refreshImageCount();
    }
}

export async function loadAllImages(options: ImageLoadOptions = {}) {
    clearImageScope();
    await loadImagesForCurrentScope(options);
}

export async function loadImagesForCurrentScope(options: ImageLoadOptions = {}) {
    if (selectionModeOwnsView()) return;
    const resetFocus = options.resetFocus ?? true;
    const force = options.force ?? false;
    const minItems = Math.max(0, options.minItems ?? 0);
    const scope = currentLibraryScope();
    const key = scopeKey(scope);
    const seq = ++requestSeq;
    const version = sessionVersion;

    if (options.invalidateCache) {
        invalidateImageCache();
    }

    activeScopeKey = key;
    nextOffset = 0;
    hasMore = false;
    loading = true;
    loadingMore = false;
    loadError = null;
    setLoadState();

    const cached = !force ? scopeCache.get(key) : undefined;
    if (cached && cached.items.length >= minItems) {
        nextOffset = cached.nextOffset;
        hasMore = cached.hasMore;
        images.set(cached.items);
        if (scope.type === 'import_batch') {
            importBatchImageIds.set(cached.items.map(item => item.image.id));
        }
        if (resetFocus) focusedIndex.set(cached.focusedIndex);
        gridScrollTop.set(cached.scrollTop);
        loading = false;
        loadedOnce = true;
        similarityViewActive.set(false);
        setLoadState();
        return;
    }

    refreshImageCount().catch(e => console.error('Failed to refresh image count:', e));

    try {
        const loaded: ImageWithFile[] = [];
        let offset = 0;
        let lastRawCount = 0;
        let focus = -1;
        let anchor = -1;
        let displaced = false;

        do {
            const page = await withLibraryLoadTimeout(fetchPage(scope, offset, IMAGE_PAGE_SIZE));
            if (seq !== requestSeq || key !== activeScopeKey) return;

            lastRawCount = page.rawCount;
            const seen = new Set(loaded.map(img => img.image.id));
            loaded.push(...page.items.filter(img => !seen.has(img.image.id)));
            offset += IMAGE_PAGE_SIZE;

            // Imports can push the old target onto the next page. Recheck the
            // current IDs after IPC, since the user may have moved meanwhile.
            if (options.preserveGridTarget) {
                if (!libraryGridActive() || key !== scopeKey(currentLibraryScope())) return;
                const prior = get(images);
                const focusId = prior[get(focusedIndex)]?.image.id;
                const anchorId = prior[get(selectionAnchorIndex) ?? -1]?.image.id;
                focus = loaded.findIndex(row => row.image.id === focusId);
                anchor = loaded.findIndex(row => row.image.id === anchorId);
                displaced = (focusId != null && focus < 0) || (anchorId != null && anchor < 0);
            }
        } while (lastRawCount === IMAGE_PAGE_SIZE && (loaded.length < minItems || displaced));

        // The accepted row may disappear from a smart collection. Anchor the
        // photo now on screen, including navigation during the query.
        const loupe = !resetFocus && scope.type === 'smart' && get(viewMode) === 'loupe'
            && !get(focusedImageOverride);
        const index = get(focusedIndex);
        const id = loupe ? get(images)[index]?.image.id : undefined;
        pageVersion = version;
        images.set(loaded);
        if (id) {
            if (lastRawCount < IMAGE_PAGE_SIZE && key === scopeKey(currentLibraryScope())) {
                activeSmartCollection.update(current => current && { ...current, image_count: loaded.length });
            }
            const retained = loaded.findIndex(row => row.image.id === id);
            focusedIndex.set(retained >= 0 ? retained : Math.max(0, Math.min(index, loaded.length - 1)));
        }
        if (options.preserveGridTarget) {
            focusedIndex.set(Math.max(0, focus));
            selectionAnchorIndex.set(anchor < 0 ? null : anchor);
        }
        if (scope.type === 'import_batch') {
            importBatchImageIds.set(loaded.map(item => item.image.id));
        }
        nextOffset = offset;
        hasMore = lastRawCount === IMAGE_PAGE_SIZE;
        loadedOnce = true;
        similarityViewActive.set(false);
        if (resetFocus) {
            focusedIndex.set(0);
            gridScrollTop.set(0);
        }
        rememberScopeState(key);
    } catch (e) {
        const isCurrentRequest = seq === requestSeq && key === activeScopeKey;
        if (isCurrentRequest) {
            loadError = formatLibraryLoadError(e);
            console.error('Failed to load images:', e);
        }
        if (options.throwOnError && isCurrentRequest) throw e;
    } finally {
        if (seq === requestSeq && key === activeScopeKey) {
            loading = false;
            setLoadState();
        }
    }
}

export async function loadMoreImagesForCurrentScope(pageSize = IMAGE_PAGE_SIZE) {
    if (selectionModeOwnsView()) return;
    const scope = currentLibraryScope();
    const key = scopeKey(scope);
    if (key !== activeScopeKey) {
        await loadImagesForCurrentScope({ resetFocus: false });
        return;
    }
    if (!hasMore || loading || loadingMore) return;

    const offset = nextOffset;
    const seq = requestSeq;
    loadingMore = true;
    setLoadState();

    try {
        const normalizedPageSize = Math.max(1, Math.trunc(pageSize) || IMAGE_PAGE_SIZE);
        const page = await withLibraryLoadTimeout(fetchPage(scope, offset, normalizedPageSize));
        if (seq !== requestSeq || key !== activeScopeKey) return;

        nextOffset += normalizedPageSize;
        hasMore = page.rawCount === normalizedPageSize;
        if (page.items.length > 0) {
            images.update(existing => {
                const seen = new Set(existing.map(img => img.image.id));
                const appended = page.items.filter(img => !seen.has(img.image.id));
                return appended.length > 0 ? [...existing, ...appended] : existing;
            });
        }
        rememberScopeState(key);
    } finally {
        if (seq === requestSeq && key === activeScopeKey) {
            loadingMore = false;
            setLoadState();
        }
    }
}

export async function loadImagesUntil(
    predicate: (image: ImageWithFile) => boolean,
    maxPages = 20,
): Promise<number> {
    if (selectionModeOwnsView()) return -1;
    for (let page = 0; page <= maxPages; page++) {
        const foundIndex = get(images).findIndex(predicate);
        if (foundIndex >= 0) return foundIndex;
        if (!hasMore || loading || loadingMore) return -1;
        await loadMoreImagesForCurrentScope();
    }
    return get(images).findIndex(predicate);
}
