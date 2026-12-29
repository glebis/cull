// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const mocks = vi.hoisted(() => ({
    dialogOpen: vi.fn(),
    importFolder: vi.fn(),
    importFiles: vi.fn(),
    listen: vi.fn(),
    loadAllImages: vi.fn(),
    loadImagesForCurrentScope: vi.fn(),
    loadImagesUntil: vi.fn(),
    invalidateImageCache: vi.fn(),
    openUrl: vi.fn(),
    openPath: vi.fn(),
    resolveImageOriginalPath: vi.fn(),
    listOpenWithApplications: vi.fn(),
    updateMenuState: vi.fn(),
    getPreviewDisplayWebStreamStatus: vi.fn(),
    checkForUpdates: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({
    listen: mocks.listen,
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
    open: mocks.dialogOpen,
}));

vi.mock('@tauri-apps/plugin-opener', () => ({
    openUrl: mocks.openUrl,
    openPath: mocks.openPath,
    revealItemInDir: vi.fn(),
}));

vi.mock('./api', () => ({
    importFolder: mocks.importFolder,
    importFiles: mocks.importFiles,
    redo: vi.fn(),
    undo: vi.fn(),
    moveImage: vi.fn(),
    resolveImageOriginalPath: mocks.resolveImageOriginalPath,
    listOpenWithApplications: mocks.listOpenWithApplications,
    openImagesWithApplication: vi.fn(),
    renameImage: vi.fn(),
    shareImages: vi.fn(),
    trashImages: vi.fn(),
    listCollections: vi.fn().mockResolvedValue([]),
    listFolders: vi.fn(),
    updateMenuState: mocks.updateMenuState,
    openPreviewDisplay: vi.fn(),
    listPreviewDisplayMonitors: vi.fn(),
    placePreviewDisplay: vi.fn(),
    startPreviewDisplayWebStream: vi.fn(),
    stopPreviewDisplayWebStream: vi.fn(),
    getPreviewDisplayWebStreamStatus: mocks.getPreviewDisplayWebStreamStatus,
    setAppSetting: vi.fn(),
}));

vi.mock('./image-loading', () => ({
    invalidateImageCache: mocks.invalidateImageCache,
    loadAllImages: mocks.loadAllImages,
    loadImagesForCurrentScope: mocks.loadImagesForCurrentScope,
    loadImagesUntil: mocks.loadImagesUntil,
}));

vi.mock('./update-manager', () => ({
    checkForUpdates: mocks.checkForUpdates,
}));

function makeImage(id: string) {
    return {
        image: {
            id,
            sha256_hash: '',
            width: 100,
            height: 100,
            format: 'jpeg',
            file_size: 1000,
            created_at: '',
            imported_at: '',
            ai_prompt: null,
            raw_metadata: null,
        },
        source_label: null,
        path: `/photos/${id}.jpg`,
        thumbnail_path: null,
        selection: null,
        missing_at: null,
    };
}

async function flushMicrotasks() {
    await Promise.resolve();
    await Promise.resolve();
}

describe('native menu bridge', () => {
    beforeEach(() => {
        vi.resetModules();
        vi.useFakeTimers();
        vi.clearAllMocks();
        mocks.updateMenuState.mockResolvedValue(undefined);
        mocks.getPreviewDisplayWebStreamStatus.mockResolvedValue({
            active: false,
            url: null,
            host: null,
            bound_host: null,
            port: null,
            remote_access: false,
        });
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it('pushes menu state even when menu-action listener setup stalls', async () => {
        mocks.listen.mockReturnValue(new Promise(() => {}) as never);
        const [{ initMenu }, { focusedIndex, images }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        images.set([makeImage('img-1')]);
        focusedIndex.set(0);
        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        expect(mocks.updateMenuState).toHaveBeenCalledWith(
            expect.objectContaining({
                hasFocusedImage: true,
            })
        );
    });

    it('restarts the menu-action listener after setup times out', async () => {
        let restartedHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen
            .mockReturnValueOnce(new Promise(() => {}) as never)
            .mockImplementationOnce(async (_eventName, handler) => {
                restartedHandler = handler as (event: { payload: string }) => void;
                return vi.fn();
            });

        const [{ initMenu }, { viewMode }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();
        expect(mocks.listen).toHaveBeenCalledTimes(1);

        await vi.advanceTimersByTimeAsync(60);
        await vi.advanceTimersByTimeAsync(10);
        await flushMicrotasks();

        expect(mocks.listen).toHaveBeenCalledTimes(2);
        restartedHandler?.({ payload: 'view_loupe' });
        expect(get(viewMode)).toBe('loupe');
    });

    it('opens the command palette in commands mode from the native menu', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, { commandPaletteMode, commandPaletteOpen }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        menuHandler?.({ payload: 'command_palette' });

        expect(get(commandPaletteOpen)).toBe(true);
        expect(get(commandPaletteMode)).toBe('commands');
    });

    it('routes the native Trash action through the shared confirmation request', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });
        const requestListener = vi.fn();
        window.addEventListener('trash-images-requested', requestListener);
        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);
        stores.images.set([makeImage('img-1'), makeImage('img-2')]);
        stores.focusedIndex.set(0);
        stores.selectedIds.set(new Set(['img-1', 'img-2']));

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        menuHandler?.({ payload: 'image_trash' });

        expect(requestListener).toHaveBeenCalledTimes(1);
        expect((requestListener.mock.calls[0][0] as CustomEvent).detail).toEqual({
            imageIds: ['img-1', 'img-2'],
        });
        window.removeEventListener('trash-images-requested', requestListener);
    });

    it('opens the resolver-provided original for the native default-open action', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });
        mocks.resolveImageOriginalPath.mockResolvedValue('/Pictures/kept.jpg');

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);
        stores.images.set([makeImage('img-1')]);
        stores.focusedIndex.set(0);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        menuHandler?.({ payload: 'image_open_default' });
        await flushMicrotasks();

        expect(mocks.openPath).toHaveBeenCalledWith('/Pictures/kept.jpg');
    });

    it('shows reconnect guidance when the native default-open action cannot resolve an original', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });
        mocks.resolveImageOriginalPath.mockRejectedValue(new Error('Reconnect UNTITLED to open originals'));

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);
        const showToast = vi.spyOn(stores, 'showToast');
        stores.images.set([makeImage('img-1')]);
        stores.focusedIndex.set(0);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        menuHandler?.({ payload: 'image_open_default' });
        await flushMicrotasks();

        expect(showToast).toHaveBeenCalledWith(
            'Reconnect UNTITLED to open originals',
            expect.objectContaining({ type: 'warning' }),
        );
    });

    it('does not open the app chooser when Open With needs a source reconnection', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });
        mocks.listOpenWithApplications.mockRejectedValue(
            new Error('Reconnect UNTITLED to open originals'),
        );

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);
        stores.images.set([makeImage('img-1')]);
        stores.focusedIndex.set(0);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        menuHandler?.({ payload: 'image_open_with' });
        await flushMicrotasks();

        expect(mocks.dialogOpen).not.toHaveBeenCalled();
    });

    it('opens the app chooser when Open With has a generic lookup failure', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });
        mocks.listOpenWithApplications.mockRejectedValue(new Error('Lookup unavailable'));
        mocks.dialogOpen.mockResolvedValue(null);

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);
        stores.images.set([makeImage('img-1')]);
        stores.focusedIndex.set(0);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        menuHandler?.({ payload: 'image_open_with' });
        await flushMicrotasks();

        expect(mocks.dialogOpen).toHaveBeenCalledWith(expect.objectContaining({
            title: 'Open With',
        }));
    });

    it('opens the Capture One preview without starting a regular folder import', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, callback) => {
            handler = callback;
            return vi.fn();
        });
        const start = vi.fn();
        window.addEventListener('open-capture-one', start, { once: true });
        const { initMenu } = await import('./menu');
        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();
        handler?.({ payload: 'import_capture_one' });
        expect(start).toHaveBeenCalledTimes(1);
        expect(mocks.importFolder).not.toHaveBeenCalled();
    });

    it('imports the selected folder from the native Import Folder menu action', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        mocks.dialogOpen.mockResolvedValue('/photos/new-import' as never);
        mocks.importFolder.mockResolvedValue({
            imported: 1,
            skipped: 0,
            errors: [],
            batch_id: null,
            image_ids: ['img-1'],
        } as never);
        mocks.loadImagesForCurrentScope.mockResolvedValue(undefined as never);

        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        menuHandler?.({ payload: 'import_folder' });
        await flushMicrotasks();

        expect(mocks.dialogOpen).toHaveBeenCalledWith({ directory: true });
        expect(mocks.importFolder).toHaveBeenCalledWith('/photos/new-import');
        expect(get(stores.activeFolder)).toBe('/photos/new-import');
        expect(get(stores.viewMode)).toBe('grid');
    });

    it('opens the Apple Photos catalog from the native File menu', async () => {
        let menuHandler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, handler) => {
            menuHandler = handler as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, { applePhotosCatalogOpen }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        applePhotosCatalogOpen.set(false);
        await initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        menuHandler?.({ payload: 'import_apple_photos' });

        expect(get(applePhotosCatalogOpen)).toBe(true);
    });

    it('opens the GitHub wiki when the native Help menu action fires', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => {
            handler = next as (event: { payload: string }) => void;
            return vi.fn();
        });

        const { initMenu } = await import('./menu');

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        handler?.({ payload: 'github_wiki' });
        await flushMicrotasks();

        expect(mocks.openUrl).toHaveBeenCalledWith('https://github.com/glebis/cull/wiki');
    });

    it('opens the agent skills dialog when the native Help menu action fires', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => {
            handler = next as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, { agentSkillsOpen }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        handler?.({ payload: 'agent_skills' });

        expect(get(agentSkillsOpen)).toBe(true);
    });

    it('runs a manual update check when the native Cull menu action fires', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => {
            handler = next as (event: { payload: string }) => void;
            return vi.fn();
        });

        const { initMenu } = await import('./menu');

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        handler?.({ payload: 'check_update' });
        await flushMicrotasks();

        expect(mocks.checkForUpdates).toHaveBeenCalledWith('manual');
    });

    it('toggles the Loupe histogram from the native View menu and syncs checked state', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => {
            handler = next as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, { showLoupeHistogram }] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        expect(mocks.updateMenuState).toHaveBeenCalledWith(
            expect.objectContaining({
                showLoupeHistogram: false,
            })
        );

        handler?.({ payload: 'view_loupe_histogram' });
        await flushMicrotasks();

        expect(get(showLoupeHistogram)).toBe(true);
        expect(mocks.updateMenuState).toHaveBeenCalledWith(
            expect.objectContaining({
                showLoupeHistogram: true,
            })
        );
    });

    it('toggles rejected visibility, reloads the active scope, and syncs checked state', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => { handler = next as (event: { payload: string }) => void; return vi.fn(); });
        mocks.loadImagesForCurrentScope.mockResolvedValue(undefined as never);
        const [{ initMenu }, { showRejected }] = await Promise.all([import('./menu'), import('./stores')]);
        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 }); await flushMicrotasks();
        expect(mocks.updateMenuState).toHaveBeenCalledWith(expect.objectContaining({ showRejected: false }));
        handler?.({ payload: 'view_show_rejected' }); await flushMicrotasks();
        expect(get(showRejected)).toBe(true);
        expect(mocks.invalidateImageCache).toHaveBeenCalled();
        expect(mocks.loadImagesForCurrentScope).toHaveBeenCalledWith({ resetFocus: true, force: true, invalidateCache: true });
        expect(mocks.updateMenuState).toHaveBeenCalledWith(expect.objectContaining({ showRejected: true }));
    });

    it('routes native Loupe zoom mode actions', async () => {
        let handler: ((event: { payload: string }) => void) | undefined;
        mocks.listen.mockImplementation(async (_eventName, next) => {
            handler = next as (event: { payload: string }) => void;
            return vi.fn();
        });

        const [{ initMenu }, stores] = await Promise.all([
            import('./menu'),
            import('./stores'),
        ]);

        stores.viewMode.set('loupe');
        stores.loupeScale.set(2);
        stores.loupePanX.set(30);
        stores.loupePanY.set(-20);

        void initMenu({ listenTimeoutMs: 50, retryDelayMs: 10 });
        await flushMicrotasks();

        handler?.({ payload: 'actual_size' });
        expect(get(stores.loupeZoomRequest)?.mode).toBe('actual-size');
        expect(get(stores.loupeScale)).toBe(2);

        handler?.({ payload: 'fit_in' });
        expect(get(stores.loupeZoomRequest)?.mode).toBe('fit-in');
        expect(get(stores.loupeScale)).toBe(1);
        expect(get(stores.loupePanX)).toBe(0);
        expect(get(stores.loupePanY)).toBe(0);
    });
});

it('routes native undo and redo to Develop without touching the catalog', async () => {
    vi.resetModules();
    let action: ((event:{payload:string})=>void)|undefined;
    mocks.listen.mockImplementationOnce(async (_,handler)=>{action=handler;return ()=>{}});
    mocks.getPreviewDisplayWebStreamStatus.mockResolvedValue({active:false});
    const {initMenu}=await import('./menu');
    const api=await import('./api');
    const dialog=document.createElement('dialog');
    dialog.dataset.develop='';dialog.open=true;document.body.append(dialog);
    const received:string[]=[];
    const handle=(e:Event)=>received.push((e as CustomEvent).detail);
    window.addEventListener('develop-history',handle);
    try {
        await initMenu();
        action?.({payload:'undo'});action?.({payload:'redo'});
        expect(received).toEqual(['undo','redo']);
        expect(api.undo).not.toHaveBeenCalled();expect(api.redo).not.toHaveBeenCalled();
    } finally {dialog.remove();window.removeEventListener('develop-history',handle)}
});
