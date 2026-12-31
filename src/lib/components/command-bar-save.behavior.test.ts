// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('$lib/image-loading', () => ({ loadImagesForCurrentScope: vi.fn() }));
vi.mock('$lib/api', async (original) => ({
    ...await original<typeof import('$lib/api')>(),
    listSmartCollections: vi.fn(async () => []),
    countSmartCollection: vi.fn(async () => 10),
    parseNlQuery: vi.fn(async (query: string) => JSON.stringify({
        type: 'rule', field: 'filename', op: 'contains', value: query,
    })),
    createSmartCollection: vi.fn(async () => 'saved'),
}));

import { get } from 'svelte/store';
import CommandBar from './CommandBar.svelte';
import { searchOpen, activeSmartCollection } from '$lib/stores';
import { listen } from '@tauri-apps/api/event';
import { countSmartCollection, createSmartCollection } from '$lib/api';

afterEach(() => {
    cleanup();
    searchOpen.set(false);
    activeSmartCollection.set(null);
    vi.clearAllMocks();
});

async function search() {
    searchOpen.set(true);
    render(CommandBar);
    const input = screen.getByRole('searchbox');
    await fireEvent.input(input, { target: { value: 'frame-01' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    const save = await screen.findByRole('button', { name: 'Save Collection' });
    return { input, save };
}

it('keeps a literal filename query when focus moves to the suggested collection name', async () => {
    const { input, save } = await search();
    // jsdom cannot perform WebKit text substitutions on blur.
    expect(input).toHaveAttribute('autocapitalize', 'off');
    expect(input).toHaveAttribute('autocorrect', 'off');
    expect(input).toHaveAttribute('spellcheck', 'false');
    save.focus();
    await fireEvent.click(save);
    const name = await screen.findByDisplayValue('Frame-01');
    await waitFor(() => expect(name).toHaveFocus());
    expect(input).toHaveValue('frame-01');
    await fireEvent.input(name, { target: { value: 'First set' } });
    await fireEvent.keyDown(name, { key: 'Enter' });
    expect(createSmartCollection).toHaveBeenCalledExactlyOnceWith(
        'First set', expect.stringContaining('frame-01'), 'frame-01',
    );
});

it('still invalidates the parsed rules on an intentional case change', async () => {
    const { input, save } = await search();
    await fireEvent.input(input, { target: { value: 'Frame-01' } });
    expect(save).not.toBeInTheDocument();
    expect(createSmartCollection).not.toHaveBeenCalled();
});

it('recounts the applied filter after an MCP import without replacing the query', async () => {
    const { input } = await search();
    const handler = vi.mocked(listen).mock.calls.find(([event]) => event === 'images:changed')![1];
    vi.mocked(countSmartCollection).mockResolvedValue(17);
    handler({ event: 'images:changed', id: 1, payload: 'mcp-import' });
    expect(await screen.findByText('17 images')).toBeInTheDocument();
    expect(get(activeSmartCollection)?.image_count).toBe(17);
    expect(input).toHaveValue('frame-01');
});
