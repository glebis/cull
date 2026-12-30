// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';

vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: vi.fn((path: string) => path) }));
vi.mock('$lib/view-utils', () => ({ safeAssetPreviewPath: vi.fn(() => null) }));
vi.mock('$lib/api', () => ({
    listLineageGroups: vi.fn().mockResolvedValue([{
        id: 'group-1', name: 'Variants', image_count: 2, detection_method: 'manual',
        created_at: '2026-01-01', updated_at: '2026-01-01',
    }]),
    getLineageGroupImages: vi.fn().mockResolvedValue([
        { image: { id: 'image-1' }, path: '/mock/one.png', selection: null },
        { image: { id: 'image-2' }, path: '/mock/two.png', selection: null },
    ]),
    setDecision: vi.fn().mockResolvedValue(undefined),
    renameLineageGroup: vi.fn(),
    dissolveLineageGroup: vi.fn(),
}));

import { getLineageGroupImages, setDecision, type ImageWithFile } from '$lib/api';
import LineageView from './LineageView.svelte';
import { get } from 'svelte/store';
import { activeCollection, activeFolder, images, lineageLayout, focusedImage, focusedIndex, navigateBack, selectedIds, viewHistory, viewMode } from '$lib/stores';

afterEach(() => cleanup());
beforeEach(() => {
    activeCollection.set(null);
    activeFolder.set(null);
    lineageLayout.set('timeline');
    images.set([
        { image: { id: 'image-1' }, path: '/mock/one.png', selection: null },
        { image: { id: 'image-2' }, path: '/mock/two.png', selection: null },
    ] as never[]);
});

describe('LineageView context action behavior', () => {
    it('restores focus to the group button after a pointer-opened menu closes', async () => {
        const user = userEvent.setup();
        render(LineageView);

        const groupButton = await screen.findByRole('button', { name: 'Variants' });
        await fireEvent.contextMenu(groupButton, { clientX: 80, clientY: 100 });
        await waitFor(() => expect(screen.getByRole('menuitem', { name: 'Rename…' })).toHaveFocus());
        await user.keyboard('{Escape}');

        await waitFor(() => expect(groupButton).toHaveFocus());
    });
});

it('keeps the right-clicked image as the decision target when the menu closes', async () => {
    const { container } = render(LineageView);
    await screen.findByRole('button', { name: 'Variants' });
    const sibling = container.querySelectorAll('.strip-thumb')[1];
    await fireEvent.contextMenu(sibling);
    await fireEvent.click(await screen.findByRole('menuitem', { name: /^Accept/ }));
    await waitFor(() => expect(setDecision).toHaveBeenCalledWith('image-2', 'accept', null));
    expect(setDecision).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('menu')).toBeNull();
});

function family() {
    return ['/camera/a.raw', '/negative/a.dng', '/print/a.tiff'].map((path, i) => ({
        image: { id: String(i) }, path,
        missing_at: i === 1 ? 'offline' : null,
        selection: i === 1 ? { decision: 'accept', star_rating: 5 } : null,
    })) as ImageWithFile[];
}

describe('partial lineage families', () => {
    it.each(['timeline', 'comparison'] as const)('opens an outside sibling and restores the original scope in %s', async layout => {
        const members = family();
        const scope = [members[0]];
        vi.mocked(getLineageGroupImages).mockResolvedValueOnce(members).mockResolvedValueOnce(members);
        activeFolder.set('/camera');
        lineageLayout.set(layout);
        images.set(scope);
        selectedIds.set(new Set(['0']));
        focusedIndex.set(0);
        viewHistory.set([]);
        viewMode.set('lineage');
        render(LineageView);
        expect(await screen.findAllByText('Outside scope')).toHaveLength(2);
        const missing = screen.getByRole('button', { name: /Missing.*Accept.*a.dng/ });
        expect(missing).toBeDisabled();
        expect(missing).toHaveTextContent('★★★★★');
        await fireEvent.click(missing);
        await fireEvent.contextMenu(missing);
        expect(get(viewMode)).toBe('lineage');
        expect(get(focusedImage)).toBe(members[0]);
        await fireEvent.click(screen.getByRole('button', { name: /a.tiff/ }));
        await waitFor(() => expect(get(viewMode)).toBe('loupe'));
        expect(get(focusedImage)).toEqual(members[2]);
        expect(navigateBack()).toBe(true);
        expect(get(focusedImage)).toBe(members[0]);
        expect(get(images)).toBe(scope);
        expect(get(activeFolder)).toBe('/camera');
        expect([...get(selectedIds)]).toEqual(['0']);
    });

    it('shows a single available member, disables unresolved files and drops unrelated families', async () => {
        const members = family();
        members[0].path = '';
        vi.mocked(getLineageGroupImages).mockResolvedValueOnce(members).mockResolvedValueOnce(members);
        images.set([members[2]]);
        activeCollection.set('prints');
        render(LineageView);
        expect(await screen.findByText('3 variants')).toBeVisible();
        expect(screen.getByRole('button', { name: /File unresolved/ })).toBeDisabled();
        expect(screen.getByRole('button', { name: /Missing/ })).toBeDisabled();
        expect(screen.getByRole('button', { name: /a.tiff/ })).toBeEnabled();
        images.set([{ ...members[2], image: { ...members[2].image, id: 'unrelated' } }]);
        expect(await screen.findByText(/No lineage groups/)).toBeVisible();
    });
});

it('rechecks source availability before opening a previously live version', async () => {
    const members = family();
    const offline = family();
    offline[2].missing_at = 'offline';
    vi.mocked(getLineageGroupImages).mockResolvedValueOnce(members)
        .mockResolvedValueOnce(offline).mockResolvedValueOnce(offline);
    images.set([members[0]]);
    viewMode.set('lineage');
    render(LineageView);
    await fireEvent.click(await screen.findByRole('button', { name: /a.tiff/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /a.tiff/ })).toBeDisabled());
    expect(get(viewMode)).toBe('lineage');
});

it('restores the scoped image by ID after a reorder during outside viewing', async () => {
    const members = family();
    vi.mocked(getLineageGroupImages).mockResolvedValueOnce(members).mockResolvedValueOnce(members);
    images.set([members[0]]);
    focusedIndex.set(0);
    viewMode.set('lineage');
    const { unmount } = render(LineageView);
    await fireEvent.click(await screen.findByRole('button', { name: /a.tiff/ }));
    await waitFor(() => expect(get(viewMode)).toBe('loupe'));
    unmount();
    images.set([members[1], members[0]]);
    expect(navigateBack()).toBe(true);
    expect(get(focusedIndex)).toBe(1);
    expect(get(focusedImage)).toBe(members[0]);
});
