// Loaded only by the packaged smoke build, after normal app initialization.
import { emit, listen } from '@tauri-apps/api/event';
import { get } from 'svelte/store';
import { loadImagesForCurrentScope } from './image-loading';
import {
    activeCollection, activeDetectedClass, activeFolder, activeReferencedFolder,
    activeSmartCollection, undoHistoryOpen, viewMode,
} from './stores';

export async function observeRecovery() {
    let events = 0;
    await listen('recovery:committed', () => { events++; });
    viewMode.set('grid');
    activeCollection.set(null);
    activeSmartCollection.set(null);
    activeFolder.set(null);
    activeDetectedClass.set(null);
    activeReferencedFolder.set({
        source_id: 'new', source_name: 'Archive', relative_path: 'found', recursive: true,
    });
    await loadImagesForCurrentScope({ force: true, invalidateCache: true });
    undoHistoryOpen.set(true);

    // From here on only observe. In particular do not reload on the event.
    let grid: Element | null = null;
    let history: Element | null = null;
    let last = '';
    setInterval(() => {
        grid ??= document.querySelector('.grid-container');
        history ??= document.querySelector('.history-panel');
        if (!grid || !history) return;
        const state = {
            events,
            mounted: grid.isConnected && history.isConnected,
            scope: get(activeReferencedFolder)?.source_id,
            cells: Array.from(grid.querySelectorAll('.thumb'), cell => {
                const image = cell.querySelector('img');
                return image?.naturalWidth ? image.alt : null;
            }),
            rows: Array.from(history.querySelectorAll('button.history-item'), row => row.textContent),
            empty: !!history.querySelector('.history-empty'),
            disabled: history.querySelector<HTMLButtonElement>('button.undo')?.disabled,
        };
        const key = JSON.stringify(state);
        if (key !== last) {
            last = key;
            void emit('recovery-smoke-ui', state);
        }
    }, 75);
}
