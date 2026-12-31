import { get } from 'svelte/store';
import { setDecision } from './api';
import { invalidateImageCache } from './image-loading';
import { currentLibraryScope, libraryScopeKey } from './library-scope';
import { applyDecisionToCurrentView, type VisibleDecisionResult } from './rejected-visibility';
import type { ImageDecision } from './selection-updates';
import { activeSession, focusedImageOverride, focusedIndex, images, viewMode } from './stores';

const accepting = new Map<string, Promise<VisibleDecisionResult>>();

export function savePhotoDecision(id: string, decision: ImageDecision, { advanceLoupe = true } = {}) {
    const session = get(activeSession)?.id ?? null;
    const rows = get(images);
    const index = get(focusedIndex);
    const advance = advanceLoupe && decision === 'accept' && get(viewMode) === 'loupe'
        && !get(focusedImageOverride) && rows[index]?.image.id === id;
    const next = advance ? rows[index + 1]?.image.id : undefined;
    const scope = libraryScopeKey(currentLibraryScope());
    const key = JSON.stringify([session, scope, id]);
    const pending = advance && accepting.get(key);
    if (pending) return pending;

    const save = async () => {
        await setDecision(id, decision, session);
        invalidateImageCache();
        // An IPC reply must never advance a different photo or another scope.
        if (next && get(viewMode) === 'loupe' && !get(focusedImageOverride)
            && libraryScopeKey(currentLibraryScope()) === scope && (get(activeSession)?.id ?? null) === session
            && get(images)[get(focusedIndex)]?.image.id === id) {
            const target = get(images).findIndex(row => row.image.id === next);
            if (target >= 0) focusedIndex.set(target);
        }
        return applyDecisionToCurrentView(id, decision);
    };
    if (!advance) return save();
    const work = save().finally(() => accepting.delete(key));
    accepting.set(key, work);
    return work;
}
