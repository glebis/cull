import { beforeEach, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { evaluateSmartCollection, setDecision, type ImageWithFile } from './api';
import { activeCollection, activeSmartCollection, focusedIndex, images, loupeScale, viewMode } from './stores';
import { savePhotoDecision } from './photo-decision';

vi.mock('./api', async original => ({
    ...await original<typeof import('./api')>(),
    setDecision: vi.fn(async () => {}),
    evaluateSmartCollection: vi.fn(),
    getImageCount: vi.fn(async () => 3),
}));
function row(id: string) { return { image: { id }, selection: null } as ImageWithFile; }
const focus = () => get(images)[get(focusedIndex)]?.image.id;
beforeEach(() => {
    vi.clearAllMocks();
    viewMode.set('loupe');
    activeCollection.set('review');
    activeSmartCollection.set(null);
    images.set(['z', 'b', 'a'].map(row));
    focusedIndex.set(0);
    loupeScale.set(2);
});
it('accepts once per displayed photo in visible order and stops at the end', async () => {
    await Promise.all([savePhotoDecision('z', 'accept'), savePhotoDecision('z', 'accept')]);
    expect(focus()).toBe('b');
    await savePhotoDecision('b', 'accept');
    await savePhotoDecision('a', 'accept');
    expect(focus()).toBe('a');
    expect(vi.mocked(setDecision).mock.calls.map(([id]) => id)).toEqual(['z','b','a']);
    expect([get(viewMode), get(activeCollection), get(loupeScale)]).toEqual(['loupe','review',2]);
});
it('anchors the successor when the filter removes the accepted photo', async () => {
    activeCollection.set(null);
    activeSmartCollection.set({ id: 'pending', filter_json: '{}', image_count: 3 } as never);
    vi.mocked(evaluateSmartCollection).mockResolvedValue([row('b'), row('a')]);
    await savePhotoDecision('z', 'accept');
    await vi.waitFor(() => expect(get(images)).toHaveLength(2));
    expect(get(activeSmartCollection)?.image_count).toBe(2);
    expect(focus()).toBe('b');
});
it('does not advance on failure, after navigation or outside Loupe', async () => {
    vi.mocked(setDecision).mockRejectedValueOnce(new Error('offline'));
    await expect(savePhotoDecision('z','accept')).rejects.toThrow('offline');
    expect(focus()).toBe('z');
    const write = savePhotoDecision('z','accept');
    focusedIndex.set(2);
    await write;
    expect(focus()).toBe('a');
    viewMode.set('grid');
    focusedIndex.set(0);
    await savePhotoDecision('z','accept');
    expect(focus()).toBe('z');
});
