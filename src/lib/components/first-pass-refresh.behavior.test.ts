// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { images, selectedIds } from '../stores';
import type { ImageWithFile } from '../api';
import type { Choice, Frame, Review } from '../first-pass';
import FirstPass from './FirstPass.svelte';

const ipc = vi.hoisted(() => ({
    event: () => {},
    listen: vi.fn(),
    stop: vi.fn(),
    read: vi.fn(),
    write: vi.fn(),
    collections: vi.fn(),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: ipc.listen }));
vi.mock('@tauri-apps/api/core', () => ({ convertFileSrc: (path: string) => path, invoke: vi.fn() }));
vi.mock('$lib/api', () => ({
    readPass: ipc.read,
    writePass: ipc.write,
    listCollections: ipc.collections,
    previewPicks: vi.fn(),
    savePicks: vi.fn(),
    analyzeImageQuality: vi.fn(),
    createCollection: vi.fn(),
}));

function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>(r => resolve = r);
    return { promise, resolve };
}

const frame = (choice: Choice): Frame => ({
    id: 'i', group: 'g', focus: 12, brightness: .5, clipping: 0,
    protected: null, warning: 'Focus soft', sharpest: 'i', choice,
});
const review = (choice: Choice, token: string): Review => ({
    frames: [frame(choice)], preview_token: token,
});
const image: ImageWithFile = {
    image: {
        id: 'i', format: 'png', width: 800, height: 600, sha256_hash: 'fixture-hash',
        file_size: 100, created_at: '2026-01-01', imported_at: '2026-01-01',
        ai_prompt: null, raw_metadata: null,
    },
    path: '/fixture/i.png', thumbnail_path: '/fixture/i.png',
    selection: null, source_label: null, missing_at: null,
};
const originalModal = Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype, 'showModal');
const originalClose = Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype, 'close');

beforeEach(() => {
    vi.clearAllMocks();
    ipc.read.mockReset();
    ipc.write.mockReset();
    ipc.collections.mockReset();
    ipc.event = () => {};
    localStorage.clear();
    images.set([image]);
    selectedIds.reset(new Set(['i']));
    Object.assign(HTMLDialogElement.prototype, {
        showModal(this: HTMLDialogElement) { this.open = true; },
        close(this: HTMLDialogElement) { this.open = false; },
    });
    ipc.listen.mockImplementation(async (_name: string, handler: () => void) => {
        ipc.event = handler;
        return ipc.stop;
    });
    ipc.collections.mockResolvedValue([]);
});

afterEach(async () => {
    cleanup();
    await Promise.resolve();
    images.set([]);
    selectedIds.reset();
    localStorage.clear();
    if (originalModal) Object.defineProperty(HTMLDialogElement.prototype, 'showModal', originalModal);
    else Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
    if (originalClose) Object.defineProperty(HTMLDialogElement.prototype, 'close', originalClose);
    else Reflect.deleteProperty(HTMLDialogElement.prototype, 'close');
});

it('subscribes before the first read; coalesces MCP changes during companion collection loading; exits empty Deferred', async () => {
    const subscribe = deferred<() => void>();
    const companions = deferred<[string, string, number][]>();
    ipc.listen.mockImplementation((_name: string, handler: () => void) => {
        ipc.event = handler;
        return subscribe.promise;
    });
    ipc.read.mockResolvedValueOnce(review('deferred', 'one')).mockResolvedValueOnce(review('pending', 'two'));
    ipc.collections.mockReturnValueOnce(companions.promise).mockResolvedValue([]);
    const panel = render(FirstPass, { close: vi.fn() });
    expect(ipc.listen).toHaveBeenCalledWith('first-pass-changed', expect.any(Function));
    expect(ipc.read).not.toHaveBeenCalled();
    subscribe.resolve(ipc.stop);

    await screen.findByText('1 photos · 0 flagged · 1 deferred');
    await fireEvent.click(screen.getByRole('button', { name: 'Deferred 1' }));
    expect(screen.getByRole('button', { name: 'Deferred 1' })).toHaveAttribute('aria-pressed', 'true');
    ipc.event();
    ipc.event();
    ipc.event();
    expect(ipc.read).toHaveBeenCalledTimes(1);

    companions.resolve([]);
    await screen.findByText('1 photos · 1 flagged · 0 deferred');
    expect(ipc.read).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('button', { name: 'Review 1' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Deferred 0' })).toBeDisabled();
    panel.unmount();
    await waitFor(() => expect(ipc.stop).toHaveBeenCalledTimes(1));
});

it('drains updates during write and renders the newer server decision instead of the stale write response', async () => {
    const writing = deferred<Review>();
    ipc.read.mockResolvedValueOnce(review('pending', 'one')).mockResolvedValueOnce(review('deferred', 'three'));
    ipc.write.mockReturnValue(writing.promise);
    render(FirstPass, { close: vi.fn() });
    await screen.findByText('1 photos · 1 flagged · 0 deferred');
    await waitFor(() => expect(screen.getByRole('status')).not.toHaveTextContent('Working…'));

    await fireEvent.click(screen.getByRole('button', { name: 'Mark keeper' }));
    await waitFor(() => expect(ipc.write).toHaveBeenCalledTimes(1));
    ipc.event();
    ipc.event();
    expect(ipc.read).toHaveBeenCalledTimes(1);

    writing.resolve(review('keeper', 'two'));
    await screen.findByText('1 photos · 0 flagged · 1 deferred');
    expect(ipc.read).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('button', { name: 'Undo ⌘Z' })).not.toBeInTheDocument();
});

it('unsubscribes a listener that finishes registration after the panel has unmounted', async () => {
    const subscribe = deferred<() => void>();
    ipc.listen.mockReturnValue(subscribe.promise);
    const panel = render(FirstPass, { close: vi.fn() });
    panel.unmount();
    subscribe.resolve(ipc.stop);
    await waitFor(() => expect(ipc.stop).toHaveBeenCalledTimes(1));
    expect(ipc.read).not.toHaveBeenCalled();
});
