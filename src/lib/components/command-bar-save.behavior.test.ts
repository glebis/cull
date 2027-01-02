// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('$lib/image-loading', () => ({ loadImagesForCurrentScope: vi.fn(async () => {}) }));
vi.mock('$lib/selection-mode', () => ({ setSelectionSourceSearch: vi.fn(async () => {}) }));
vi.mock('$lib/api', async (original) => ({
    ...await original<typeof import('$lib/api')>(),
    listSmartCollections: vi.fn(async () => []),
    countSmartCollection: vi.fn(async () => 10),
    parseNlQuery: vi.fn(async (query: string) => JSON.stringify({
        type: 'rule', field: 'filename', op: 'contains', value: query,
    })),
    createSmartCollection: vi.fn(async () => 'saved'),
    startDictation: vi.fn(async () => {}),
    stopDictation: vi.fn(async () => {}),
}));

import { get } from 'svelte/store';
import CommandBar from './CommandBar.svelte';
import { searchOpen, activeSmartCollection, activeFolder, activeCollection, activeDetectedClass, activeReferencedFolder, importBatchFilter, showRejected, selectionRun, selectionScopeTotal, voiceDictationEnabled } from '$lib/stores';
import { listen } from '@tauri-apps/api/event';
import { countSmartCollection, createSmartCollection, parseNlQuery, startDictation, stopDictation } from '$lib/api';

afterEach(() => {
    cleanup();
    searchOpen.set(false);
    activeSmartCollection.set(null);
    activeFolder.set(null);
    activeCollection.set(null);
    activeDetectedClass.set(null);
    activeReferencedFolder.set(null);
    importBatchFilter.set(null);
    showRejected.set(false);
    selectionRun.set(null);
    selectionScopeTotal.set(null);
    voiceDictationEnabled.set(false);
    vi.mocked(countSmartCollection).mockResolvedValue(10);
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

it('Return keeps search open; draft count remains labeled and Clear restores the original folder', async () => {
    activeFolder.set('/photos');
    const { input } = await search();
    expect(get(activeFolder)).toBeNull();
    await fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() => expect(screen.getByText('10 images')).toBeInTheDocument());
    expect(get(searchOpen)).toBe(true);
    await fireEvent.input(input, { target: { value: 'portrait' } });
    expect(screen.getByText(/Previous results/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Clear query' }));
    expect(get(activeFolder)).toBe('/photos');
    expect(get(activeSmartCollection)).toBeNull();
    expect(get(searchOpen)).toBe(true);
    await waitFor(() => expect(input).toHaveFocus());
});

it('Escape closes and restores a previous collection; focus returns to launcher', async () => {
    activeCollection.set('original');
    const { input } = await search();
    await fireEvent.keyDown(input, { key: 'Escape' });
    expect(get(activeCollection)).toBe('original');
    expect(get(activeSmartCollection)).toBeNull();
    const button = await screen.findByRole('button', { name: /Search images/ });
    await waitFor(() => expect(button).toHaveFocus());
});

it('a failing parser is visible and does not replace prior results', async () => {
    const { input } = await search();
    const before = get(activeSmartCollection);
    vi.mocked(parseNlQuery).mockRejectedValueOnce(new Error('No index available'));
    await fireEvent.input(input, { target: { value: 'something' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    expect(await screen.findByRole('alert')).toHaveTextContent('No index available');
    expect(get(activeSmartCollection)).toEqual(before);
    expect(screen.getByText(/Previous results/)).toBeInTheDocument();
});

it('recounts with rejected visibility without replacing the filter', async () => {
    const { input } = await search();
    vi.mocked(countSmartCollection).mockResolvedValue(13);
    showRejected.set(true);
    await screen.findByText('13 images');
    expect(countSmartCollection).toHaveBeenCalledWith(expect.stringContaining('frame-01'), true);
    expect(input).toHaveValue('frame-01');
});

it('Selection Mode applies only its stable source text and clear does not touch the collection', async () => {
    const { setSelectionSourceSearch } = await import('$lib/selection-mode');
    activeCollection.set('original');
    selectionRun.set({ id: 'selection', name: 'Run', status: 'active', source_count: 12, shortlist_count: 2, target_count: null, source_scope: { type: 'all', include_rejected: false }, created_at: '', updated_at: '', finished_at: null, rejected_shortlist_count: 0 });
    selectionScopeTotal.set(3);
    searchOpen.set(true);
    render(CommandBar);
    const input = screen.getByRole('searchbox');
    await fireEvent.input(input, { target: { value: 'dog' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    await screen.findByText('3 images');
    expect(setSelectionSourceSearch).toHaveBeenCalledWith('dog');
    expect(parseNlQuery).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Save Collection' })).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Clear query' }));
    expect(setSelectionSourceSearch).toHaveBeenLastCalledWith(null);
    expect(get(activeCollection)).toBe('original');
    expect(get(selectionRun)?.id).toBe('selection');
});

it('voice uses chosen locale, reports listening, and keeps partial text for review', async () => {
    voiceDictationEnabled.set(true);
    searchOpen.set(true);
    render(CommandBar);
    const locale = screen.getByRole('combobox', { name: 'Dictation language' });
    await fireEvent.change(locale, { target: { value: 'ru-RU' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Start voice input' }));
    expect(startDictation).toHaveBeenCalledWith('ru-RU', false, expect.any(Number));
    const session = vi.mocked(startDictation).mock.calls.at(-1)![2];
    const stop = await screen.findByRole('button', { name: 'Stop voice input' });
    expect(screen.getByText(/Listening · Russian/)).toBeInTheDocument();
    const handler = vi.mocked(listen).mock.calls.find(([event]) => event === 'dictation-result')![1];
    handler({ event: 'dictation-result', id: 1, payload: { text: 'собака', is_final: false, session } });
    await fireEvent.click(stop);
    expect(stopDictation).toHaveBeenCalledWith(session, true);
    expect(screen.getByRole('searchbox')).toHaveValue('собака');
    expect(parseNlQuery).not.toHaveBeenCalled();
});

it('restores applied search controls on grid remount and Clear restores the original scope', async () => {
    activeFolder.set('/photos');
    await search();
    cleanup();
    render(CommandBar);
    const input = screen.getByRole('searchbox');
    await waitFor(() => expect(input).toHaveValue('frame-01'));
    expect(await screen.findByText('10 images')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Clear query' }));
    expect(get(activeFolder)).toBe('/photos');
    expect(get(activeSmartCollection)).toBeNull();
});
