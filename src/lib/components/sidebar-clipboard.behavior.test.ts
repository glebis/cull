// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, render, screen, fireEvent, waitFor } from '@testing-library/svelte';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: vi.fn((path: string) => path) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
const callbacks = vi.hoisted(() => new Map<string, (event: any) => void>());
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async (name: string, handler: (event: any) => void) => {
    callbacks.set(name, handler);
    return () => callbacks.delete(name);
}) }));
vi.mock('$lib/image-loading', () => ({ loadImagesForCurrentScope: vi.fn().mockResolvedValue(undefined) }));
vi.mock('$lib/clipboard-monitor', () => ({ applyClipboardMonitorCollection: vi.fn() }));
vi.mock('$lib/view-utils', () => ({ safeAssetPreviewPath: vi.fn(() => null) }));
vi.mock('$lib/api', () => ({
    countByDetectedClass: vi.fn().mockResolvedValue(0),
    createCanvas: vi.fn(),
    createCollection: vi.fn(),
    deleteCollectionApi: vi.fn(),
    deleteFolder: vi.fn(),
    getClipboardMonitorStatus: vi.fn().mockResolvedValue(null),
    getImageCount: vi.fn().mockResolvedValue(12),
    importFolder: vi.fn(),
    listCanvases: vi.fn().mockResolvedValue([]),
    listCollections: vi.fn().mockResolvedValue([]),
    listCollectionImages: vi.fn().mockResolvedValue([]),
    listDetectedClasses: vi.fn().mockResolvedValue([]),
    listFolders: vi.fn().mockResolvedValue([]),
    listReferencedSources: vi.fn().mockResolvedValue([]),
    listSessions: vi.fn().mockResolvedValue([]),
    listSmartCollections: vi.fn().mockResolvedValue([{
        id: 'recent-imports',
        name: 'Recent Imports',
        description: null,
        collection_type: 'smart',
        filter_json: '{"type":"rule","field":"imported_at","op":"last_n_days","value":7}',
        nl_query: null,
        is_preset: true,
        sort_order: 6,
        created_at: '2026-08-31T00:00:00Z',
        image_count: 5,
    }]),
    listSourceFolders: vi.fn().mockResolvedValue([]),
    moveClipboardCaptureFolder: vi.fn(),
    publishClipboardCollection: vi.fn(),
    regenerateThumbnails: vi.fn(),
    renameCollectionApi: vi.fn(),
    rescanSources: vi.fn(),
    setClipboardMonitorCaptureExistingOnStart: vi.fn(),
    startClipboardMonitor: vi.fn(),
    stopClipboardMonitor: vi.fn(),
    validateSessionFolder: vi.fn().mockResolvedValue(true),
}));

import Sidebar from './Sidebar.svelte';
import { getClipboardMonitorStatus, startClipboardMonitor, stopClipboardMonitor } from '$lib/api';
import { get } from 'svelte/store';
import type { ClipboardMonitorStatus } from '$lib/api';
const idle: ClipboardMonitorStatus = {
    running: false, supported: true, access_status: 'supported',
    collection_id: null, collection_name: null, capture_dir: '/Volumes/Long folder/Clipboard captures',
    captured_count: 0, capture_existing_on_start: false, last_error: null,
};
const running: ClipboardMonitorStatus = { ...idle, running: true, collection_id: 'clip', collection_name: 'Clipboard', captured_count: 12 };
import {
    activeCanvas,
    activeCollection,
    activeDetectedClass,
    activeFolder,
    activeReferencedFolder,
    activeSession,
    activeSmartCollection,
    sessionCanvases,
} from '$lib/stores';

afterEach(() => cleanup());
beforeEach(() => {
    vi.clearAllMocks();
    callbacks.clear();
    vi.mocked(getClipboardMonitorStatus).mockResolvedValue(idle);
    activeCanvas.set(null);
    activeCollection.set(null);
    activeDetectedClass.set(null);
    activeFolder.set(null);
    activeReferencedFolder.set(null);
    activeSession.set(null);
    activeSmartCollection.set(null);
    sessionCanvases.set([]);
});

describe('clipboard capture control behavior', () => {
    async function openPanel() {
        render(Sidebar, { props: { onToday: () => {} } });
        const chip = await screen.findByRole('button', { name: 'Clipboard: Off' });
        await fireEvent.click(chip);
        await waitFor(() => expect(screen.getByRole('button', { name: 'Start capture' })).toBeEnabled());
        return chip;
    }

    it('opens without capture, keeps current scope when started, and views only explicitly', async () => {
        activeFolder.set('/old');
        activeReferencedFolder.set({source_id:'ref',source_name:'Referenced',relative_path:'',recursive:true});
        let resolve!: (value: ClipboardMonitorStatus) => void;
        vi.mocked(startClipboardMonitor).mockImplementation(() => new Promise(r => resolve = r));
        const chip = await openPanel();
        const start = screen.getByRole('button', { name: 'Start capture' });
        await waitFor(() => expect(start).toHaveFocus());
        expect(startClipboardMonitor).not.toHaveBeenCalled();
        await fireEvent.click(start);
        await fireEvent.click(start);
        expect(startClipboardMonitor).toHaveBeenCalledTimes(1);
        resolve(running);
        await screen.findByRole('button', { name: 'Stop capture' });
        expect(get(activeFolder)).toBe('/old');
        expect(get(activeCollection)).toBeNull();
        expect(chip).toHaveTextContent('On · 12');
        await fireEvent.click(screen.getByRole('button', { name: 'View captures' }));
        await waitFor(() => expect(get(activeCollection)).toBe('clip'));
        expect(get(activeReferencedFolder)).toBeNull();
        expect(get(activeFolder)).toBeNull();
    });

    it('restores focus on Escape, and external error does not disable stopping', async () => {
        const chip = await openPanel();
        await fireEvent.keyDown(screen.getByRole('button', { name: 'Start capture' }), { key: 'Escape' });
        expect(chip).toHaveFocus();
        expect(screen.queryByRole('dialog', { name: 'Clipboard capture' })).not.toBeInTheDocument();
        vi.mocked(getClipboardMonitorStatus).mockResolvedValue(running);
        callbacks.get('clipboard-monitor:status-changed')?.({});
        await screen.findByRole('button', { name: 'Clipboard: On, 12 captured' });
        await fireEvent.click(chip);
        vi.mocked(getClipboardMonitorStatus).mockResolvedValue({ ...running, last_error: 'Disk unavailable' });
        callbacks.get('clipboard-monitor:error')?.({ payload: { message: 'Disk unavailable' } });
        await screen.findByText('Disk unavailable');
        const stop = screen.getByRole('button', { name: 'Stop capture' });
        expect(stop).toBeEnabled();
        vi.mocked(stopClipboardMonitor).mockResolvedValue(idle);
        await fireEvent.click(stop);
        await screen.findByRole('button', { name: 'Start capture' });
        expect(stopClipboardMonitor).toHaveBeenCalledTimes(1);
    });
});
