import { listen } from '@tauri-apps/api/event';
import { loadImagesForCurrentScope } from './image-loading';

export function listenForRecovery() {
    let disposed = false;
    const subscription = listen<void>('recovery:committed', () => {
        if (disposed) return;
        // The catalog transaction has already committed. Refresh independently.
        window.dispatchEvent(new CustomEvent('session-events-refresh'));
        void loadImagesForCurrentScope({ resetFocus: false, force: true, invalidateCache: true })
            .catch(error => console.error('Recovery committed but the grid refresh failed', error));
    }).catch(error => {
        console.warn('Recovery refresh listener unavailable', error);
    });
    return () => {
        disposed = true;
        void subscription.then(dispose => dispose?.());
    };
}
