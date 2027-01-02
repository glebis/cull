import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import {
    canAssignCommandHotkey,
    commandForKeyboardEvent,
    commandShortcutHints,
    eventMatchesShortcut,
    findDuplicateCommandHotkeys,
    getCommandPaletteItems,
    getShortcutConflict,
    listCommandShortcuts,
    pruneStalePins,
    readCommandFrequencies,
    readCommandHotkeys,
    readRecentCommandIds,
    recordCommandUse,
    resetCommandHotkeys,
    scoreCommandPaletteItem,
    setCommandHotkey,
    shortcutFromKeyboardEvent,
    setCommandPinned,
    readPinnedCommandIds,
    sortCommandPaletteItems,
    type CommandPaletteItem,
} from './command-palette';
import {
    activeCollection,
    activeCanvas,
    activeDetectedClass,
    activeFolder,
    activeSession,
    activeSmartCollection,
    agentPanelPinned,
    agentPanelVisible,
    agentSkillsOpen,
    agentVisualLevel,
    collections,
    detectedClasses,
    focusedIndex,
    folders,
    images,
    importBatchFilter,
    importBatchImageIds,
    selectedIds,
    selectionRun,
    sessions,
    sessionCanvases,
    smartCollections,
} from './stores';
import { loadImagesForCurrentScope } from './image-loading';
import { getBatchImages } from './api';
import { clearPluginTabs, registerCoreTabs, registerPluginTab } from './plugins/tab-registry';

vi.mock('./image-loading', () => ({
    clearImageScope: vi.fn(() => {
        activeSmartCollection.set(null);
        activeCollection.set(null);
        activeDetectedClass.set(null);
        activeFolder.set(null);
    }),
    invalidateImageCache: vi.fn(),
    loadAllImages: vi.fn(),
    loadImagesForCurrentScope: vi.fn(),
    resetImagePaging: vi.fn(),
}));

vi.mock('./api', async (importOriginal) => ({
    ...await importOriginal<typeof import('./api')>(),
    getBatchImages: vi.fn(),
}));

function keyEvent(key: string, modifiers: Partial<KeyboardEvent> = {}): KeyboardEvent {
    return {
        key,
        metaKey: false,
        ctrlKey: false,
        altKey: false,
        shiftKey: false,
        ...modifiers,
    } as KeyboardEvent;
}

function item(id: string, title: string, category = 'Command', extra: Partial<CommandPaletteItem> = {}): CommandPaletteItem {
    return {
        id,
        title,
        category,
        kind: 'command',
        run: () => undefined,
        ...extra,
    };
}

describe('command palette helpers', () => {
    beforeEach(() => {
        const store = new Map<string, string>();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => store.get(key) ?? null,
            setItem: (key: string, value: string) => store.set(key, value),
            removeItem: (key: string) => store.delete(key),
            clear: () => store.clear(),
        });
    });

    function resetCommandContext() {
        images.set([]);
        focusedIndex.set(0);
        selectedIds.set(new Set());
        collections.set([]);
        selectionRun.set(null);
        agentPanelPinned.set(false);
        agentPanelVisible.set(false);
        agentVisualLevel.set('tiny');
        clearPluginTabs();
        registerCoreTabs();
    }

    it('resolves context-menu image shortcuts from the command registry', () => {
        resetCommandContext();
        images.set([{
            image: {
                id: 'image-one',
                sha256_hash: 'hash-one',
                width: 100,
                height: 100,
                format: 'png',
                file_size: 100,
                created_at: '2026-08-08T00:00:00Z',
                imported_at: '2026-08-08T00:00:00Z',
                ai_prompt: null,
                raw_metadata: null,
            },
            path: '/images/one.png',
            thumbnail_path: null,
            selection: null,
            source_label: null,
            missing_at: null,
        }]);

        expect(commandShortcutHints([
            'image.rating.0',
            'image.rating.3',
            'image.decision.accept',
            'image.decision.reject',
            'image.decision.undecided',
            'image.copy',
            'image.trash',
        ])).toEqual({
            'image.rating.0': '0',
            'image.rating.3': '3',
            'image.decision.accept': 'A',
            'image.decision.reject': 'X',
            'image.decision.undecided': 'U',
            'image.copy': 'Cmd+C',
            'image.trash': 'Backspace',
        });

        setCommandHotkey('image.decision.accept', 'Shift+A');
        expect(commandShortcutHints(['image.decision.accept'])).toEqual({
            'image.decision.accept': 'Shift+A',
        });
    });

    it('uses custom image shortcuts as replacements for registry defaults', () => {
        resetCommandContext();
        images.set([{
            image: {
                id: 'image-one', sha256_hash: 'hash-one', width: 100, height: 100,
                format: 'png', file_size: 100, created_at: '2026-08-08T00:00:00Z',
                imported_at: '2026-08-08T00:00:00Z', ai_prompt: null, raw_metadata: null,
            },
            path: '/images/one.png', thumbnail_path: null, selection: null,
            source_label: null, missing_at: null,
        }]);

        expect(commandForKeyboardEvent(keyEvent('c', { metaKey: true }))?.id).toBe('image.copy');
        expect(commandForKeyboardEvent(keyEvent('z', { metaKey: true }))).toBeNull();
        setCommandHotkey('image.copy', 'Shift+C');
        expect(commandForKeyboardEvent(keyEvent('c', { metaKey: true }))).toBeNull();
        expect(commandForKeyboardEvent(keyEvent('C', { shiftKey: true }))?.id).toBe('image.copy');

        expect(commandForKeyboardEvent(keyEvent('a'))?.id).toBe('image.decision.accept');
        setCommandHotkey('image.decision.accept', 'Shift+A');
        expect(commandForKeyboardEvent(keyEvent('a'))).toBeNull();
        expect(commandForKeyboardEvent(keyEvent('A', { shiftKey: true }))?.id)
            .toBe('image.decision.accept');
    });

    it('scores title, category, keyword, and acronym matches', () => {
        const grid = item('view.grid', 'Grid View', 'View', { keywords: ['gallery'] });
        const smart = item('scope.smart.best', 'Best Midjourney Picks', 'Smart Collection');

        expect(scoreCommandPaletteItem('grid', grid)).toBeGreaterThan(0);
        expect(scoreCommandPaletteItem('view grid', grid)).toBeGreaterThan(0);
        expect(scoreCommandPaletteItem('gallery', grid)).toBeGreaterThan(0);
        expect(scoreCommandPaletteItem('bmp', smart)).toBeGreaterThan(0);
        expect(scoreCommandPaletteItem('missing', grid)).toBe(0);
    });

    it('sorts pinned items before otherwise stronger matches', () => {
        const items = [
            item('app.search', 'Search Images'),
            item('view.grid', 'Grid View'),
        ];

        expect(sortCommandPaletteItems(items, '', { pinnedIds: ['view.grid'] }).map(i => i.id)).toEqual([
            'view.grid',
            'app.search',
        ]);
    });

    it('shows the five most recent palette commands at the top before other empty-query results', () => {
        const items = [
            item('app.search', 'Search Images'),
            item('view.grid', 'Grid View'),
            item('view.loupe', 'Loupe View'),
            item('view.compare', 'Compare View'),
            item('view.canvas', 'Canvas View'),
            item('view.lineage', 'Lineage View'),
            item('view.export', 'Export View'),
        ];

        expect(sortCommandPaletteItems(items, '', {
            recentIds: ['view.canvas', 'view.loupe', 'view.export', 'view.compare', 'view.grid'],
        }).map(i => i.id).slice(0, 5)).toEqual([
            'view.canvas',
            'view.loupe',
            'view.export',
            'view.compare',
            'view.grid',
        ]);
    });

    it('hides recent commands that do not match a non-empty query', () => {
        const items = [
            item('app.search', 'Search Images'),
            item('view.grid', 'Grid View'),
            item('view.loupe', 'Loupe View'),
        ];

        expect(sortCommandPaletteItems(items, 'grid', {
            recentIds: ['view.loupe', 'app.search'],
        }).map(i => i.id)).toEqual(['view.grid']);
    });

    it('keeps only the five last palette-used commands in recents', () => {
        for (const id of ['one', 'two', 'three', 'four', 'five', 'six']) {
            recordCommandUse(id);
        }

        expect(readRecentCommandIds()).toEqual(['six', 'five', 'four', 'three', 'two']);
    });

    it('filters destinations in command-only mode', () => {
        const items: CommandPaletteItem[] = [
            item('app.search', 'Search Images'),
            item('scope.collection.a', 'A Collection', 'Collection', { kind: 'destination' }),
        ];

        expect(sortCommandPaletteItems(items, '', { mode: 'commands' }).map(i => i.id)).toEqual(['app.search']);
    });

    it('filters items hidden by context predicates', () => {
        const items = [
            item('app.visible', 'Visible Command', 'App', { when: () => true }),
            item('app.hidden', 'Hidden Command', 'App', { when: () => false }),
        ];

        expect(sortCommandPaletteItems(items, '').map(i => i.id)).toEqual(['app.visible']);
    });

    it('formats and matches keyboard shortcuts', () => {
        const event = keyEvent('P', { metaKey: true, shiftKey: true });

        expect(shortcutFromKeyboardEvent(event)).toBe('Cmd+Shift+P');
        expect(eventMatchesShortcut(event, 'Cmd+Shift+P')).toBe(true);
        expect(eventMatchesShortcut(event, 'Cmd+P')).toBe(false);
    });

    it('detects hotkey conflicts against default and custom assignments', () => {
        const items = [
            item('app.search', 'Search Images', 'App', { defaultShortcut: 'Cmd+F' }),
            item('view.grid', 'Grid View'),
            item('view.loupe', 'Loupe View'),
        ];

        expect(getShortcutConflict('Cmd+F', 'view.grid', items, {})).toBe('Search Images');
        expect(getShortcutConflict('Cmd+F', 'app.search', items, {})).toBeNull();
        expect(getShortcutConflict('Cmd+P', 'view.grid', items, {})).toBe('Open command palette');
        expect(getShortcutConflict('Ctrl+Tab', 'view.grid', items, {})).toBe('Cycle to next view');
        expect(getShortcutConflict('Ctrl+Shift+Tab', 'view.grid', items, {})).toBe('Cycle to previous view');
        // Bare Tab is no longer reserved — it belongs to native focus traversal.
        expect(getShortcutConflict('Tab', 'view.grid', items, {})).toBeNull();
        expect(getShortcutConflict('Cmd+L', 'view.grid', items, { 'view.loupe': 'Cmd+L' })).toBe('Loupe View');
        expect(getShortcutConflict('Cmd+L', 'view.grid', items, {})).toBeNull();
    });

    it('blocks assigning shortcuts already owned by another command or reserved action', () => {
        const items = [
            item('view.grid', 'Grid View', 'View', { defaultShortcut: 'Cmd+1' }),
            item('view.loupe', 'Loupe View'),
        ];

        expect(canAssignCommandHotkey('Cmd+1', 'view.grid', items, {})).toBe(true);
        expect(canAssignCommandHotkey('Cmd+1', 'view.loupe', items, {})).toBe(false);
        expect(canAssignCommandHotkey('Cmd+P', 'view.loupe', items, {})).toBe(false);
        expect(canAssignCommandHotkey('Cmd+L', 'view.loupe', items, {})).toBe(true);
    });

    it('reports duplicate command hotkeys', () => {
        const items = [
            item('view.grid', 'Grid View', 'View', { defaultShortcut: 'Cmd+1' }),
            item('view.loupe', 'Loupe View', 'View', { defaultShortcut: 'Cmd+2' }),
            item('view.compare', 'Compare View', 'View'),
        ];

        expect(findDuplicateCommandHotkeys(items, {
            'view.compare': 'Cmd+1',
        })).toEqual([
            {
                shortcut: 'Cmd+1',
                commandIds: ['view.grid', 'view.compare'],
                titles: ['Grid View', 'Compare View'],
            },
        ]);
    });

    it('assigns Cmd+0 to Actual Size and moves Export files to Cmd+7', () => {
        resetCommandContext();
        const items = getCommandPaletteItems('commands');
        const exportView = items.find(i => i.id === 'view.export');
        const actualSize = items.find(i => i.id === 'view.actual-size');
        const fitIn = items.find(i => i.id === 'view.fit-in');

        expect(actualSize?.defaultShortcut).toBe('Cmd+0');
        expect(fitIn?.title).toBe('Fit In');
        expect(fitIn?.defaultShortcut).toBeUndefined();
        expect(exportView?.defaultShortcut).toBe('Cmd+7');
        expect(getShortcutConflict('Cmd+0', 'view.grid', items, {})).toBe('Actual Size');
        expect(exportView?.title).toBe('Export files');
        expect(getShortcutConflict('Cmd+7', 'view.grid', items, {})).toBe('Export files');
        expect(findDuplicateCommandHotkeys(items, {})).toEqual([]);
    });

    it('registers the agent snapshot command with a dedicated default shortcut', () => {
        resetCommandContext();
        const items = getCommandPaletteItems('commands');
        const command = items.find(i => i.id === 'agent.capture-view-snapshot');

        expect(command).toMatchObject({
            title: 'Capture Agent Snapshot',
            category: 'Agent',
            defaultShortcut: 'Cmd+Shift+C',
        });
        expect(getShortcutConflict('Cmd+Shift+C', 'view.grid', items, {})).toBe('Capture Agent Snapshot');
        expect(findDuplicateCommandHotkeys(items, {})).toEqual([]);
    });

    it('registers agent panel and proposal commands in the command palette', () => {
        resetCommandContext();
        const items = getCommandPaletteItems('commands');
        const ids = items.map(i => i.id);

        expect(ids).toContain('agent.toggle-panel');
        expect(ids).toContain('agent.cycle-visual-level');
        expect(ids).toContain('agent.create-test-proposal');
        expect(items.find(i => i.id === 'agent.create-test-proposal')?.disabled).toBe(true);

        items.find(i => i.id === 'agent.toggle-panel')?.run();
        expect(get(agentPanelVisible)).toBe(true);
        expect(get(agentPanelPinned)).toBe(true);
    });

    it('opens the Agent Skills guide from the command palette', () => {
        resetCommandContext();
        agentSkillsOpen.set(false);
        const command = getCommandPaletteItems('commands')
            .find(item => item.id === 'agent.install-skills');

        expect(command).toMatchObject({
            title: 'Install Agent Skills',
            category: 'Agent',
        });
        command?.run();
        expect(get(agentSkillsOpen)).toBe(true);
    });

    it('shows Publish View as a command only when a plugin registers the publish tab', () => {
        resetCommandContext();
        expect(getCommandPaletteItems('commands').map(i => i.id)).not.toContain('view.publish');

        registerPluginTab({ id: 'publish', label: 'Publish View', subtitle: 'Build a static site package', mountView: () => {} });
        const items = getCommandPaletteItems('commands');
        const ids = items.map(i => i.id);

        expect(ids).toContain('view.publish');
        expect(items.find(i => i.id === 'view.publish')?.title).toBe('Publish View');
    });

    it('includes collection workflow commands', () => {
        resetCommandContext();
        const ids = getCommandPaletteItems('commands').map(i => i.id);

        expect(ids).toContain('collection.create-from-selection');
        expect(ids).toContain('collection.create-from-unselected');
        // Collect Mode was retired and must not appear in the user-facing palette.
        expect(ids).not.toContain('collection.toggle-collect-mode');
        expect(ids).not.toContain('collection.add-focused-to-collect-target');
    });

    it('exposes Selection Mode commands and disables start while a run is active', () => {
        resetCommandContext();
        const ids = getCommandPaletteItems('commands').map(i => i.id);

        expect(ids).toContain('selection.start');
        expect(ids).toContain('selection.resume');
        expect(ids).toContain('selection.finish');
        expect(ids).toContain('selection.archive');
        expect(ids).toContain('selection.leave');
        expect(ids).toContain('selection.add-highlighted');
        expect(ids).toContain('selection.remove-highlighted');

        selectionRun.set({
            id: 'run-1',
            name: 'Client final',
            status: 'active',
            source_count: 300,
            shortlist_count: 2,
            target_count: 5,
            source_scope: { type: 'all', include_rejected: false },
            created_at: '2026-09-05T00:00:00Z',
            updated_at: '2026-09-05T00:00:00Z',
            finished_at: null,
            rejected_shortlist_count: 0,
        });
        const items = getCommandPaletteItems('commands');
        expect(items.find(i => i.id === 'selection.start')?.disabled).toBe(true);
        expect(items.find(i => i.id === 'selection.start')?.subtitle).toContain('already active');
        // Group commands name the highlighted count in their titles.
        selectedIds.set(new Set(['a', 'b']));
        const next = getCommandPaletteItems('commands');
        expect(next.find(i => i.id === 'selection.add-highlighted')?.title).toContain('2 Highlighted');
    });

    it('disables shortlist group commands without an active run', () => {
        resetCommandContext();
        selectedIds.set(new Set(['img-1']));
        const command = getCommandPaletteItems('commands')
            .find(i => i.id === 'selection.add-highlighted');

        expect(command?.disabled).toBe(true);
    });
});

describe('command palette destination providers', () => {
    function resetDestinations() {
        images.set([]);
        focusedIndex.set(0);
        collections.set([]);
        smartCollections.set([]);
        folders.set([]);
        sessions.set([]);
        sessionCanvases.set([]);
        detectedClasses.set([]);
        activeCollection.set(null);
        activeCanvas.set(null);
        activeFolder.set(null);
        activeSession.set(null);
        activeSmartCollection.set(null);
        activeDetectedClass.set(null);
        importBatchFilter.set(null);
        importBatchImageIds.set([]);
        vi.mocked(loadImagesForCurrentScope).mockClear();
        vi.mocked(getBatchImages).mockReset();
    }

    it('always offers the All Images destination', () => {
        resetDestinations();
        const ids = getCommandPaletteItems('all').map(i => i.id);
        expect(ids).toContain('scope.all');
    });

    it('exposes sessions as destinations with image counts', () => {
        resetDestinations();
        sessions.set([
            { id: 's1', name: 'Wedding Shoot', description: null, folder_path: '/p', settings_json: null, created_at: '', image_count: 42 },
        ] as never);

        const session = getCommandPaletteItems('all').find(i => i.id === 'scope.session.s1');
        expect(session).toBeTruthy();
        expect(session?.kind).toBe('destination');
        expect(session?.category).toBe('Session');
        expect(session?.title).toBe('Wedding Shoot');
        expect(session?.subtitle).toContain('42');
    });

    it('exposes canvases of the active session as destinations', () => {
        resetDestinations();
        sessionCanvases.set([
            { id: 'c1', session_id: 's1', name: 'Hero Wall', canvas_type: 'manual', layout_json: '{}', filter_json: null, grid_config_json: null, sort_order: 0, created_at: '', updated_at: '' },
        ] as never);

        const canvas = getCommandPaletteItems('all').find(i => i.id === 'scope.canvas.c1');
        expect(canvas).toBeTruthy();
        expect(canvas?.category).toBe('Canvas');
        expect(canvas?.title).toBe('Hero Wall');
    });

    it('exposes detected classes as destinations with counts', () => {
        resetDestinations();
        detectedClasses.set([['person', 12], ['dog', 3]]);

        const person = getCommandPaletteItems('all').find(i => i.id === 'scope.detected.person');
        expect(person).toBeTruthy();
        expect(person?.category).toBe('Detection');
        expect(person?.subtitle).toContain('12');
    });

    it('exposes folder, manual collection, and saved smart collection destinations', () => {
        resetDestinations();
        folders.set([['/photos/portraits', 9]]);
        collections.set([['collection-1', 'Portfolio', 7]]);
        smartCollections.set([{
            id: 'smart-1',
            name: 'Five Stars',
            description: 'Top picks',
            filter_json: '{"type":"rule"}',
            nl_query: 'five stars',
            image_count: 5,
        }] as never);

        const items = getCommandPaletteItems('all');
        expect(items.find(i => i.id === 'scope.folder./photos/portraits')).toMatchObject({
            title: 'portraits', category: 'Folder', kind: 'destination',
        });
        expect(items.find(i => i.id === 'scope.collection.collection-1')).toMatchObject({
            title: 'Portfolio', subtitle: '7 images', category: 'Collection', kind: 'destination',
        });
        expect(items.find(i => i.id === 'scope.smart.smart-1')).toMatchObject({
            title: 'Five Stars', subtitle: '5 images', category: 'Smart Collection', kind: 'destination',
        });
    });

    it('exposes the current import batch and clears conflicting scopes when selected', async () => {
        resetDestinations();
        activeCollection.set('collection-1');
        activeFolder.set('/photos');
        activeSession.set({ id: 'session-1' } as never);
        activeCanvas.set({ id: 'canvas-1' } as never);
        importBatchFilter.set('batch-42');
        importBatchImageIds.set(['image-1', 'image-2']);
        vi.mocked(getBatchImages).mockResolvedValue([{
            image: { id: 'image-1' }, path: '/photos/one.png', thumbnail_path: null, selection: null,
        }] as never);
        vi.mocked(loadImagesForCurrentScope).mockImplementationOnce(async () => {
            const batchImages = await getBatchImages('batch-42');
            images.set(batchImages);
            importBatchImageIds.set(batchImages.map(item => item.image.id));
        });

        const batch = getCommandPaletteItems('all').find(i => i.id === 'scope.import.batch-42');

        expect(batch?.kind).toBe('destination');
        expect(batch?.category).toBe('Import');
        expect(batch?.title).toBe('Current Import');
        expect(batch?.subtitle).toContain('2 images');
        await batch?.run();
        expect(get(activeCollection)).toBeNull();
        expect(get(activeFolder)).toBeNull();
        expect(get(activeSession)).toBeNull();
        expect(get(activeCanvas)).toBeNull();
        expect(get(importBatchFilter)).toBe('batch-42');
        expect(get(images).map(item => item.image.id)).toEqual(['image-1']);
        expect(get(importBatchImageIds)).toEqual(['image-1']);
    });

    it('clears conflicting session and import scopes before opening a collection', async () => {
        resetDestinations();
        collections.set([['collection-1', 'Portfolio', 7]]);
        activeSession.set({ id: 'session-1' } as never);
        activeCanvas.set({ id: 'canvas-1' } as never);
        importBatchFilter.set('batch-42');
        importBatchImageIds.set(['image-1']);

        const collection = getCommandPaletteItems('all')
            .find(i => i.id === 'scope.collection.collection-1');
        await collection?.run();

        expect(get(activeCollection)).toBe('collection-1');
        expect(get(activeSession)).toBeNull();
        expect(get(activeCanvas)).toBeNull();
        expect(get(importBatchFilter)).toBeNull();
        expect(get(importBatchImageIds)).toEqual([]);
        expect(loadImagesForCurrentScope).toHaveBeenCalledOnce();
    });

    it('clears the transient import scope before opening a canvas', async () => {
        resetDestinations();
        sessionCanvases.set([{
            id: 'canvas-1', session_id: 'session-1', name: 'Selects', canvas_type: 'manual',
            layout_json: '{}', filter_json: null, grid_config_json: null,
            sort_order: 0, created_at: '', updated_at: '',
        }] as never);
        importBatchFilter.set('batch-42');
        importBatchImageIds.set(['image-1']);

        const canvas = getCommandPaletteItems('all').find(i => i.id === 'scope.canvas.canvas-1');
        await canvas?.run();

        expect(get(activeCanvas)?.id).toBe('canvas-1');
        expect(get(importBatchFilter)).toBeNull();
        expect(get(importBatchImageIds)).toEqual([]);
    });

    it('omits destinations in command-only mode', () => {
        resetDestinations();
        sessions.set([
            { id: 's1', name: 'Wedding Shoot', description: null, folder_path: '/p', settings_json: null, created_at: '', image_count: 1 },
        ] as never);
        detectedClasses.set([['person', 1]]);

        const ids = getCommandPaletteItems('commands').map(i => i.id);
        expect(ids).not.toContain('scope.session.s1');
        expect(ids).not.toContain('scope.detected.person');
        expect(ids).not.toContain('scope.all');
    });
});

describe('command palette frequency and pin persistence', () => {
    beforeEach(() => {
        const store = new Map<string, string>();
        const stub = {
            getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
            setItem: (k: string, v: string) => void store.set(k, String(v)),
            removeItem: (k: string) => void store.delete(k),
            clear: () => store.clear(),
        };
        (globalThis as { localStorage?: unknown }).localStorage = stub;
    });

    it('counts command usage frequency across calls', () => {
        recordCommandUse('view.grid');
        recordCommandUse('view.grid');
        recordCommandUse('view.loupe');

        const freq = readCommandFrequencies();
        expect(freq['view.grid']).toBe(2);
        expect(freq['view.loupe']).toBe(1);
    });

    it('ranks more frequently used items above less frequent ones at equal score', () => {
        const items = [
            item('view.grid', 'Grid View'),
            item('view.loupe', 'Loupe View'),
        ];
        // Same fuzzy score (empty query), differ only by frequency.
        const sorted = sortCommandPaletteItems(items, '', {
            frequencies: { 'view.loupe': 5, 'view.grid': 1 },
        });
        expect(sorted.map(i => i.id)).toEqual(['view.loupe', 'view.grid']);
    });

    it('still ranks pinned items above more frequent unpinned items', () => {
        const items = [
            item('view.grid', 'Grid View'),
            item('view.loupe', 'Loupe View'),
        ];
        const sorted = sortCommandPaletteItems(items, '', {
            pinnedIds: ['view.grid'],
            frequencies: { 'view.loupe': 99 },
        });
        expect(sorted[0].id).toBe('view.grid');
    });

    it('prunes pinned ids that no longer correspond to live items', () => {
        setCommandPinned('view.grid', true);
        setCommandPinned('scope.collection.deleted', true);
        expect(readPinnedCommandIds()).toContain('scope.collection.deleted');

        const kept = pruneStalePins(['view.grid', 'view.loupe']);
        expect(kept).toContain('view.grid');
        expect(kept).not.toContain('scope.collection.deleted');
        expect(readPinnedCommandIds()).not.toContain('scope.collection.deleted');
    });
});

describe('command palette shortcut inspection', () => {
    beforeEach(() => {
        const store = new Map<string, string>();
        (globalThis as { localStorage?: unknown }).localStorage = {
            getItem: (k: string) => (store.has(k) ? store.get(k)! : null),
            setItem: (k: string, v: string) => void store.set(k, String(v)),
            removeItem: (k: string) => void store.delete(k),
            clear: () => store.clear(),
        };
    });

    it('lists every command with its effective shortcut and custom/default origin', () => {
        const items = [
            item('view.grid', 'Grid View', 'View', { defaultShortcut: 'Cmd+1' }),
            item('view.loupe', 'Loupe View', 'View'),
        ];
        const rows = listCommandShortcuts(items, { 'view.loupe': 'Cmd+L' });

        const grid = rows.find(r => r.id === 'view.grid');
        const loupe = rows.find(r => r.id === 'view.loupe');
        expect(grid?.shortcut).toBe('Cmd+1');
        expect(grid?.isCustom).toBe(false);
        expect(loupe?.shortcut).toBe('Cmd+L');
        expect(loupe?.isCustom).toBe(true);
    });

    it('flags rows that duplicate another binding', () => {
        const items = [
            item('view.grid', 'Grid View', 'View', { defaultShortcut: 'Cmd+1' }),
            item('view.loupe', 'Loupe View', 'View'),
        ];
        const rows = listCommandShortcuts(items, { 'view.loupe': 'Cmd+1' });
        expect(rows.find(r => r.id === 'view.grid')?.conflict).toBe(true);
        expect(rows.find(r => r.id === 'view.loupe')?.conflict).toBe(true);
    });

    it('persists command aliases and makes them searchable', async () => {
        const { setCommandAlias, readCommandAliases, applyCommandAliases } = await import('./command-palette');
        setCommandAlias('view.grid', 'gallery wall');
        expect(readCommandAliases()['view.grid']).toBe('gallery wall');

        const items = applyCommandAliases([item('view.grid', 'Grid View', 'View')], readCommandAliases());
        // The alias term should now produce a positive fuzzy score.
        expect(scoreCommandPaletteItem('gallery', items[0])).toBeGreaterThan(0);
    });

    it('clears an alias when set to null', async () => {
        const { setCommandAlias, readCommandAliases } = await import('./command-palette');
        setCommandAlias('view.grid', 'gallery');
        setCommandAlias('view.grid', null);
        expect(readCommandAliases()['view.grid']).toBeUndefined();
    });

    it('reset clears all custom hotkeys but leaves defaults intact', () => {
        setCommandHotkey('view.loupe', 'Cmd+L');
        expect(readCommandHotkeys()['view.loupe']).toBe('Cmd+L');

        resetCommandHotkeys();
        expect(readCommandHotkeys()).toEqual({});

        const items = [item('view.loupe', 'Loupe View', 'View', { defaultShortcut: 'Cmd+2' })];
        const rows = listCommandShortcuts(items, readCommandHotkeys());
        expect(rows[0].shortcut).toBe('Cmd+2');
        expect(rows[0].isCustom).toBe(false);
    });
});
