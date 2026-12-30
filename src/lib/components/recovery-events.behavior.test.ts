// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { get } from 'svelte/store';
import { listenForRecovery } from '../recovery-events';
import { activeReferencedFolder, images, undoHistoryOpen } from '../stores';
import { loadImagesForCurrentScope } from '../image-loading';
import UndoHistoryPanel from './UndoHistoryPanel.svelte';

const ipc = vi.hoisted(() => ({
    event: () => {},
    dispose: vi.fn(),
    moved: false,
    listen: vi.fn(),
    history: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({
    listen: async (name: string, handler: () => void) => {
        ipc.listen(name);
        ipc.event = handler;
        return ipc.dispose;
    },
}));
vi.mock('$lib/api', () => ({
    listImagesInReferencedFolder: async (source: string) => ipc.moved && source === 'new'
        ? [{image:{id:'img'},path:'found/0412.NEF'}] : [],
    listUndoHistory: () => ipc.history() ?? (ipc.moved
        ? [{record:{id:'change',action_type:'locate_folder',created_at:'now',label:'Recovered 0412'},can_undo:true,previews:[],target:{display_name:'Recovered family'},affected_count:1}]
        : []),
    getActivityContext: async () => ({recent_events:[]}),
    getImageCount: async () => 1,
}));

it('refreshes the same referenced grid and mounted History panel on apply and undo', async () => {
    activeReferencedFolder.set({source_id:'new',source_name:'New',relative_path:'found',recursive:true});
    undoHistoryOpen.set(true);
    const panel = render(UndoHistoryPanel);
    const stop = listenForRecovery();
    try {
        expect(ipc.listen).toHaveBeenCalledExactlyOnceWith('recovery:committed');
        await loadImagesForCurrentScope({force:true});
        expect(get(images)).toEqual([]);
        await screen.findByText('No undoable actions yet');
        ipc.moved = true;
        ipc.event();
        await screen.findByText('Recovered family');
        await waitFor(() => expect(get(images)[0]?.path).toBe('found/0412.NEF'));
        ipc.moved = false;
        ipc.event();
        await screen.findByText('No undoable actions yet');
        await waitFor(() => expect(get(images)).toEqual([]));
        expect(get(undoHistoryOpen)).toBe(true);
        expect(get(activeReferencedFolder)?.source_id).toBe('new');
    } finally {
        stop();
        panel.unmount();
        undoHistoryOpen.set(false);
        activeReferencedFolder.set(null);
    }
    await waitFor(() => expect(ipc.dispose).toHaveBeenCalledOnce());
});

it('drops stale undo selections and ignores a late refresh after the journal head changes', async () => {
    const row = (id: string) => ({
        record: { id, action_type: 'locate_folder', created_at: 'now', label: 'Locate folder' },
        can_undo: true, previews: [], target: { display_name: id }, affected_count: 1,
    });
    let finish!: (value: unknown) => void;
    const pending = new Promise(resolve => { finish = resolve; });
    ipc.history.mockResolvedValueOnce([row('Earlier')])
        .mockReturnValueOnce(pending).mockResolvedValueOnce([row('Current')]);
    undoHistoryOpen.set(true);
    const panel = render(UndoHistoryPanel);
    try {
        await fireEvent.click(await screen.findByText('Earlier'));
        await screen.findByText('Undo 1 actions');
        window.dispatchEvent(new CustomEvent('session-events-refresh'));
        await waitFor(() => expect((screen.getByText('Undo 1 actions') as HTMLButtonElement).disabled).toBe(true));
        window.dispatchEvent(new CustomEvent('session-events-refresh'));
        await screen.findByText('Current');
        finish([row('Obsolete')]);
        await new Promise(resolve => setTimeout(resolve, 0));
        expect(screen.queryByText('Obsolete')).toBeNull();
        expect((screen.getByText('Undo latest') as HTMLButtonElement).disabled).toBe(false);
    } finally {
        panel.unmount();
        undoHistoryOpen.set(false);
    }
});
