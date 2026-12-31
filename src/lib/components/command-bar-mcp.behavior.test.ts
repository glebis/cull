// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('$lib/image-loading', () => ({ loadImagesForCurrentScope: vi.fn() }));
vi.mock('$lib/api', async (original) => ({
    ...await original<typeof import('$lib/api')>(),
    listSmartCollections: vi.fn(async () => []),
    countSmartCollection: vi.fn(async () => 10),
    parseNlQuery: vi.fn(async (query: string) => JSON.stringify({
        type: 'rule', field: 'filename', op: 'contains', value: query,
    })),
}));

import { get } from 'svelte/store';
import CommandBar from './CommandBar.svelte';
import { searchOpen, activeSmartCollection } from '$lib/stores';
import { listen } from '@tauri-apps/api/event';
import { countSmartCollection } from '$lib/api';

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

it('recounts the applied filter after an MCP import without replacing the query', async () => {
    const { input } = await search();
    const handler = vi.mocked(listen).mock.calls.find(([event]) => event === 'images:changed')![1];
    vi.mocked(countSmartCollection).mockResolvedValue(17);
    handler({ event: 'images:changed', id: 1, payload: 'mcp-import' });
    expect(await screen.findByText('17 images')).toBeInTheDocument();
    expect(get(activeSmartCollection)?.image_count).toBe(17);
    expect(input).toHaveValue('frame-01');
});
