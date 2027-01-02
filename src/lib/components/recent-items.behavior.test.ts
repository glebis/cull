// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import { todayPreview, type TodayItem } from '$lib/api';
import RecentItems from './RecentItems.svelte';

vi.mock('$lib/api', () => ({todayPreview: vi.fn()}));
vi.mock('@tauri-apps/api/core', () => ({convertFileSrc: (path:string) => 'asset:' + path}));

const poster = vi.mocked(todayPreview);
const item = (id:string,cloud=false):TodayItem => ({
    id, path:'/test/'+id+'.png', cloud, modified:100, video:false,
    generated:false,codex_project:true,thread:null,title:null
});
const toggle = () => fireEvent.click(screen.getByRole('button',{name:'Recent items'}));
const refresh = () => fireEvent.click(screen.getByRole('button',{name:/Refresh recent|Retry previews/}));

beforeEach(()=>{
    localStorage.clear();
    poster.mockReset();
    vi.stubGlobal('IntersectionObserver',class {
        constructor(private callback:(entries:{isIntersecting:boolean}[])=>void){}
        observe(){this.callback([{isIntersecting:true}])}
        disconnect(){}
    });
});
afterEach(()=>{cleanup();vi.unstubAllGlobals()});

it('only requests posters, shows cached cloud photos, retries misses and opens the exact item',async()=>{
    const items=[item('local'),item('cached',true),item('offline',true)];
    const loadRecent=vi.fn().mockResolvedValue(items);
    const openToday=vi.fn();
    poster.mockImplementation(async id=>{
        if(id==='offline')throw Error('File is in the cloud.');
        return id+'.jpg';
    });
    const {container}=render(RecentItems,{loadRecent,openToday});
    expect(loadRecent).not.toHaveBeenCalled();
    await toggle();
    await screen.findByText('No local preview');
    expect(poster.mock.calls).toEqual([['local',true],['cached',true],['offline',true]]);
    expect([...container.querySelectorAll('img')].map(i=>i.getAttribute('src'))).toEqual(['asset:local.jpg','asset:cached.jpg']);
    await fireEvent.click(screen.getByRole('button',{name:/cached.png.*In iCloud/}));
    expect(openToday).toHaveBeenCalledWith(items[1]);
    poster.mockResolvedValue('now-local.jpg');
    await refresh();
    await waitFor(()=>expect(container.querySelectorAll('img')).toHaveLength(3));
    expect(poster).toHaveBeenCalledTimes(4);
    await fireEvent.error(container.querySelector('img')!);
    await screen.findByText('Preview unavailable');
    await refresh();
    await waitFor(()=>expect(container.querySelectorAll('img')).toHaveLength(3));
});

it('bounds concurrent work and drops queued or superseded tiles on collapse and refresh',async()=>{
    const resolvers:((p:string)=>void)[]=[];
    poster.mockImplementation(()=>new Promise(resolve=>resolvers.push(resolve)));
    const loadRecent=vi.fn().mockResolvedValueOnce(['a','b','c','d'].map(id=>item(id))).mockResolvedValue([item('new')]);
    const {container}=render(RecentItems,{loadRecent,openToday:vi.fn()});
    await toggle();
    await waitFor(()=>expect(poster).toHaveBeenCalledTimes(2));
    await refresh();
    await screen.findByText('new.png');
    resolvers[0]('old.jpg');
    await waitFor(()=>expect(poster).toHaveBeenLastCalledWith('new',true));
    await toggle();
    resolvers[1]('old.jpg');
    resolvers[2]('late.jpg');
    await tick();
    expect(container.querySelector('img')).toBeNull();
    expect(poster).toHaveBeenCalledTimes(3);
});

it('ignores an obsolete scan after collapsing and reopening', async()=>{
    let finish!:(items:TodayItem[])=>void;
    const loadRecent=vi.fn().mockReturnValueOnce(new Promise(resolve=>{finish=resolve})).mockResolvedValue([item('new')]);
    poster.mockResolvedValue('new.jpg');
    render(RecentItems,{loadRecent,openToday:vi.fn()});
    await toggle();await toggle();await toggle();
    await screen.findByText('new.png');
    finish([item('old')]);
    await tick();
    expect(screen.queryByText('old.png')).toBeNull();
    expect(poster.mock.calls).toEqual([['new',true]]);
});
