import { expect, it } from 'vitest';
import { latestRender, previewPage } from './pdf-render';

it('skips intermediate renders during rapid page turns', async () => {
    const calls: number[] = [];
    let release!: () => void;
    const pending = new Promise<void>(resolve => { release = resolve; });
    const run = latestRender(async (page: number) => {
        calls.push(page);
        await pending;
        return page;
    });
    const results = Promise.allSettled([1, 2, 3, 4].map(page => run(page)));
    expect(calls).toEqual([1]);
    release();
    expect((await results)[3]).toMatchObject({ value: 4 });
    expect(calls).toEqual([1, 4]);
});

it('falls back to the cover only for page one and preserves other comparison tiles', async () => {
    const fail = async () => { throw Error('offline'); };
    expect(await previewPage(0, fail)).toEqual({ frame: null, unavailable: false });
    expect(await Promise.all([previewPage(2, fail), previewPage(0, async () => 'ok')]))
        .toEqual([{ frame: null, unavailable: true }, { frame: 'ok', unavailable: false }]);
});
