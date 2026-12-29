// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { expect, it, vi } from 'vitest';

it('keeps grid nodes, updates captions, recovers and rejects late decodes after blank', async () => {
    const source = readFileSync('src-tauri/src/preview/web_stream.rs','utf8');
    document.body.innerHTML = source.split('<body>')[1].split('<script>')[0];
    const script = source.split('<script>')[1].split('</script>')[0];
    let unblock!: () => void;
    let pending = Promise.resolve();
    Object.defineProperty(HTMLImageElement.prototype,'decode',{configurable:true,value:()=>pending});
    const fetch = vi.fn(() => new Promise(()=>{}));
    const {render,tick} = new Function('fetch','setTimeout', script + '\nreturn {render,tick};')(fetch,vi.fn());
    const snapshot = (version: number, blanked = false, filename = 'A') => ({
        preview:{version,blanked,layout:'grid',overlay:{showFilename:true}},
        images:blanked ? [] : [{url:'/a?v='+version,filename},{url:'/b?v='+version,filename:'B'}]
    });
    const grid = document.getElementById('layout')!;
    const settle = () => new Promise(resolve=>setTimeout(resolve,0));
    render(snapshot(1)); await settle();
    const node = grid.querySelector('img');
    expect(node).toBeTruthy();
    render(snapshot(1));render(snapshot(1,false,'C'));
    expect(grid.querySelector('img')).toBe(node);
    expect(grid.textContent).toBe('CB');
    fetch.mockRejectedValueOnce(Error('offline'));
    await tick();
    expect(grid.children.length).toBe(0);
    render(snapshot(1));await settle();
    expect(grid.children.length).toBe(2);
    pending = new Promise(resolve=>{unblock=resolve;});
    render(snapshot(2));render(snapshot(3,true));unblock();await settle();
    render(snapshot(2));
    expect(grid.textContent).toBe('');
    expect(document.getElementById('overlay')?.textContent).toBe('');
});

it('waits for the pending poll before scheduling another and clears metadata on failure', async () => {
    const source = readFileSync('src-tauri/src/preview/web_stream.rs','utf8');
    document.body.innerHTML = source.split('<body>')[1].split('<script>')[0];
    const script = source.split('<script>')[1].split('</script>')[0];
    let reject!: () => void;
    const fetch = vi.fn(() => new Promise((_resolve, fail) => { reject = () => fail(Error('offline')); }));
    const schedule = vi.fn();
    const browserTick = new Function('fetch','setTimeout', script + '\nreturn tick;')(fetch,schedule);
    expect(fetch).toHaveBeenCalledOnce();
    expect(schedule).not.toHaveBeenCalledWith(browserTick, expect.any(Number));
    document.getElementById('rail')!.textContent = 'hidden';
    reject();
    await new Promise(resolve => setTimeout(resolve,0));
    expect(schedule).toHaveBeenCalledWith(browserTick,600);
    expect(document.getElementById('rail')!.textContent).toBe('');
    expect(fetch).toHaveBeenCalledOnce();
});
