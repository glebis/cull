import { get } from 'svelte/store';
import { focusedImageOverride, focusedImage, selectionRun, viewMode } from './stores';
import { stepPhoto, togglePhotoSelection } from './keys';

interface TrashControls {
    busy(): boolean;
    reviewing(): string | null;
    review(id: string): void;
    confirm(): void;
    cancel(): void;
}

// Separate from remappable shortcuts: a dial press must never invoke batch
// Trash, permanent delete, or the default action of an unrelated dialog.
export function installTimeBuzzer(trash: TrashControls) {
    let press: { id: string; mode: string; run: string | undefined; review: boolean; at: number } | null = null;

    function reset() {
        press = null;
        if (trash.reviewing()) trash.cancel();
    }

    function handle(event: KeyboardEvent) {
        const key = event.code || event.key;
        if (!event.ctrlKey || !event.shiftKey || event.altKey || event.metaKey ||
            !['F17', 'F18', 'F19'].includes(key)) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        if (event.repeat || (key !== 'F19' && event.type === 'keyup')) return;

        const mode = get(viewMode);
        const id = get(focusedImage)?.image.id;
        const run = get(selectionRun)?.id;
        const pending = trash.reviewing();
        const dialog = document.querySelectorAll('[role="dialog"], [role="alertdialog"], dialog[open]');
        const reviewing = pending !== null;
        const blocked = !document.hasFocus() || document.hidden || trash.busy() ||
            (mode !== 'grid' && mode !== 'loupe') || !id || get(focusedImageOverride) ||
            document.activeElement?.matches('input, textarea, select, [role="textbox"], [role="combobox"]') ||
            (document.activeElement as HTMLElement | null)?.isContentEditable ||
            document.querySelector('[role="menu"], .crop-overlay') ||
            (reviewing
                ? pending !== id || dialog.length !== 1 || dialog[0].getAttribute('aria-labelledby') !== 'trash-confirm-title'
                : dialog.length > 0);
        if (blocked || !id) {
            reset();
            return;
        }

        if (key !== 'F19') {
            press = null;
            if (reviewing) trash.cancel();
            else stepPhoto(key === 'F17' ? -1 : 1);
            return;
        }

        if (event.type === 'keydown') {
            press = { id, mode, run, review: reviewing, at: performance.now() };
            return;
        }
        const start = press;
        press = null;
        if (!start || start.id !== id || start.mode !== mode || start.run !== run || start.review !== reviewing) return;
        const duration = performance.now() - start.at;
        if (duration < 25 || duration > 5000) return;
        if (duration >= 600) {
            if (!reviewing) trash.review(id);
        } else if (reviewing) {
            trash.confirm();
        } else {
            togglePhotoSelection();
        }
    }

    window.addEventListener('keydown', handle, true);
    window.addEventListener('keyup', handle, true);
    window.addEventListener('blur', reset);
    return () => {
        window.removeEventListener('keydown', handle, true);
        window.removeEventListener('keyup', handle, true);
        window.removeEventListener('blur', reset);
    };
}
