import { expect, it, vi } from 'vitest';
import { presentationQueue, validateCapture } from './preview-sync';
import type { PreviewState } from './api';
it('coalesces slow page changes and retries only the latest failed state', async () => {
    const queue = presentationQueue(async () => {});
    const sent: number[] = [];
    let release!: () => void;
    const slow = new Promise<void>(resolve => { release = resolve; });
    const send = async (page: number) => {
        sent.push(page);
        if (page === 1) await slow;
        if (sent.length === 2) throw Error('temporary');
        return { version: page } as PreviewState;
    };
    const pending = [1,8,3].map(p => queue.publish(String(p), () => send(p)));
    release();
    await Promise.all(pending);
    await queue.publish('3', () => send(3));
    expect(sent).toEqual([1,3,3]);
});
it('recovers after bounded retries without changing the selection', async () => {
    const queue = presentationQueue(async () => {});
    const send = vi.fn().mockRejectedValue(Error('offline'));
    await expect(queue.publish('7',send)).rejects.toThrow();
    expect(send).toHaveBeenCalledTimes(4);
    send.mockResolvedValue({});
    await queue.publish('7',send);
    expect(send).toHaveBeenCalledTimes(5);
});
it('rejects stale, blank, changed and expired captures', () => {
    const request = { id:'id', destination:'png' as const, version:2, page:6, expires:Date.now()+10000 };
    const state = {image_id:'doc', pdf_page_index:6, version:2} as PreviewState;
    validateCapture(request,state);
    for (const change of [{version:1},{blanked:true},{pdf_page_index:0},{image_id:null}]) {
        expect(() => validateCapture(request,{...state,...change})).toThrow();
    }
    expect(() => validateCapture({...request,expires:0},state)).toThrow();
});
