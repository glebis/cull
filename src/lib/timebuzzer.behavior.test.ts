// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render } from '@testing-library/svelte';
import { get } from 'svelte/store';
import type { ImageWithFile } from './api';
import { focusedIndex, focusedImageOverride, images, selectedIds, viewMode } from './stores';
import { installTimeBuzzer } from './timebuzzer';
import TrashConfirmDialog from './components/TrashConfirmDialog.svelte';

const shortlist = vi.hoisted(() => ({ active: false, toggle: vi.fn() }));
vi.mock('./selection-mode', () => ({
    isSelectionModeActive: () => shortlist.active,
    toggleShortlistFocused: shortlist.toggle,
}));

const photos = ['one', 'two', 'three'].map(id => ({
    image: { id }, path: '/' + id + '.jpg',
})) as ImageWithFile[];

describe('TimeBuzzer in the main window', () => {
    let now = 0;
    let pending: string | null;
    let dispose: () => void;
    let busy: boolean;
    const review = vi.fn((id: string) => {
        pending = id;
        render(TrashConfirmDialog, { visible: true, fileName: id + '.jpg', timeBuzzer: true,
            onconfirm: vi.fn(), oncancel: vi.fn() });
    });
    const confirm = vi.fn();
    const cancel = vi.fn(() => { pending = null; });
    function key(code: string, type = 'keydown', extras: KeyboardEventInit = {}) {
        const event = new KeyboardEvent(type, { code, ctrlKey: true, shiftKey: true, bubbles: true,
            cancelable: true, ...extras });
        document.activeElement!.dispatchEvent(event);
        return event.defaultPrevented;
    }
    function press(ms: number) {
        key('F19');
        now += ms;
        key('F19', 'keyup');
    }

    beforeEach(() => {
        vi.spyOn(document, 'hasFocus').mockReturnValue(true);
        vi.spyOn(performance, 'now').mockImplementation(() => now);
        vi.stubGlobal('requestAnimationFrame', vi.fn());
        busy = false;
        pending = null;
        shortlist.active = false;
        viewMode.set('grid');
        images.set(photos);
        focusedIndex.set(1);
        selectedIds.set(new Set(['one', 'three']));
        dispose = installTimeBuzzer({ busy: () => busy, reviewing: () => pending, review, confirm, cancel });
    });

    afterEach(() => {
        dispose();
        cleanup();
        document.body.replaceChildren();
        vi.restoreAllMocks();
        vi.clearAllMocks();
        vi.unstubAllGlobals();
    });

    it.each(['grid', 'loupe'] as const)('steps and toggles only the focused photo in %s', mode => {
        viewMode.set(mode);
        key('F18');
        key('F18');
        expect(get(focusedIndex)).toBe(2);
        key('F17');
        press(80);
        expect([...get(selectedIds)]).toEqual(['one', 'three', 'two']);
        press(80);
        expect([...get(selectedIds)]).toEqual(['one', 'three']);
        expect(review).not.toHaveBeenCalled();
    });

    it('uses the shortlist in Selection Mode', () => {
        shortlist.active = true;
        press(90);
        expect(shortlist.toggle).toHaveBeenCalledOnce();
        expect(get(selectedIds).size).toBe(2);
    });

    it('requires a separate tap in the single-photo dialog even with other photos selected', () => {
        press(650);
        expect(review).toHaveBeenCalledWith('two');
        expect(confirm).not.toHaveBeenCalled();
        expect(document.body.textContent).toContain('two.jpg');
        expect(document.body.textContent).toContain('Turn the dial to cancel');
        expect(document.querySelector('input')).toBeNull();
        press(800);
        expect(confirm).not.toHaveBeenCalled();
        press(100);
        expect(confirm).toHaveBeenCalledOnce();
    });

    it.each(['turn', 'blur', 'changed target'])('cancels Trash on %s', action => {
        press(700);
        if (action === 'turn') key('F17');
        if (action === 'blur') window.dispatchEvent(new Event('blur'));
        if (action === 'changed target') { focusedIndex.set(0); press(100); }
        expect(cancel).toHaveBeenCalledOnce();
        expect(confirm).not.toHaveBeenCalled();
        if (action === 'turn') expect(get(focusedIndex)).toBe(1);
    });

    it('drops stray edges, bumps, interrupted holds, repeats, and stale releases', () => {
        key('F19', 'keyup');
        press(10);
        press(6000);
        key('F19');
        now += 900;
        key('F17');
        key('F19', 'keyup');
        key('F19');
        now += 700;
        window.dispatchEvent(new Event('blur'));
        key('F19', 'keyup');
        key('F19', 'keydown', { repeat: true });
        now += 80;
        key('F19', 'keyup');
        expect(get(selectedIds).size).toBe(2);
        expect(review).not.toHaveBeenCalled();
    });

    it('ignores edits, other dialogs, previews outside the list and unsupported views', () => {
        expect(key('F18', 'keydown', { ctrlKey: false })).toBe(false);
        const input = document.createElement('input');
        document.body.append(input);
        input.focus();
        press(700);
        input.remove();
        document.body.innerHTML = '<div role="dialog"></div>';
        press(700);
        document.body.replaceChildren();
        focusedImageOverride.set(photos[0]);
        press(700);
        focusedImageOverride.set(null);
        viewMode.set('compare');
        press(700);
        viewMode.set('grid');
        busy = true;
        press(700);
        busy = false;
        vi.mocked(document.hasFocus).mockReturnValue(false);
        press(700);
        expect(get(focusedIndex)).toBe(1);
        expect(review).not.toHaveBeenCalled();
        expect(confirm).not.toHaveBeenCalled();
    });
});
