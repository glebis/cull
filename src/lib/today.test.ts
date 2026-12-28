import {describe,it,expect} from 'vitest';
import {clipDuration,parseAction,dayKey,reviewDay,changeSet,visible} from './today';
import type {TodayItem} from './api';

describe('Today',()=>{
    it('recognizes complete spoken date commands in both languages',()=>{
        for (const phrase of ['Yesterday.', 'yesterday!', 'Вчера', 'Покажи всё за вчера.', 'show me everything we generated yesterday'])
            expect(parseAction(phrase,[])).toEqual({kind:'yesterday'});
        expect(parseAction('Yesterday and today',[])).toBeNull();
        expect(parseAction('Today.',[])).toEqual({kind:'today'});
    });
    it('uses the previous local calendar date across year and leap-day boundaries',()=>{
        const now = new Date(2026,0,1,0,10);
        expect(reviewDay('yesterday',now)).toBe('2025-12-31');
        expect(reviewDay('today',now)).toBe('2026-01-01');
        expect(reviewDay('yesterday',new Date(2024,2,1))).toBe('2024-02-29');
        expect(reviewDay('yesterday',new Date(2026,2,9,0,10))).toBe('2026-03-08');
    });
    const ids=['a','b','c'];
    it('uses local calendar boundaries and separates folder activity',()=>{
        const d=new Date(2026,11,20,0,0,0);
        const item={path:'a',modified:d.getTime(),generated:false} as TodayItem;
        expect(dayKey(d)).toBe('2026-12-20');
        expect(visible([item,{...item,modified:+d-1}],dayKey(d),'','all')).toEqual([item]);
        expect(visible([item],dayKey(d),'','generated')).toEqual([]);
    });
    it('keeps project images and generated images distinct without including video',()=>{
        const project={path:'/Documents/Codex/20/output.png',modified:+new Date(2026,11,20),codex_project:true,video:false} as TodayItem;
        const generated={...project,path:'/generated_images/older.png',modified:+new Date(2026,11,12),codex_project:false,generated:true};
        const items=[project,generated,{...project,video:true},{...project,codex_project:false}];
        expect(visible(items,'2026-12-20','','codex-images')).toEqual([project]);
        expect(visible(items,'2026-12-20','','generated')).toEqual([]);
        expect(visible(items,'','','generated')).toEqual([generated]);
        expect(visible(items,'','','codex-images')).toEqual([project,generated]);
    });
    it('anchors English and Russian to one numbered view',()=>{
        for(const phrase of ['Keep one, two and three.', 'оставь 1, два и три'])
            expect(parseAction(phrase,ids)).toEqual({kind:'keep',ids});
        expect(parseAction('Mark for deletion one and three',ids)).toEqual({kind:'mark',ids:['a','c']});
        expect(parseAction('сними метку 2 и 3',ids)).toEqual({kind:'unmark',ids:['b','c']});
        expect(parseAction('delete 2',ids)).toBeNull();
        expect(parseAction('mark 1 and 4',ids)).toBeNull();
        expect(parseAction('Put two first',ids)).toEqual({kind:'first',ids:['b']});
        expect(parseAction('Note, keep two',ids)).toEqual({kind:'note',text:'keep two'});
    });
    it('rejects partial, stale and delivery commands',()=>{
        for(const phrase of ["don't keep 1",'keep 0','keep 1, 4','keep 2 please','share','send all','play 1 2'])
            expect(parseAction(phrase,ids)).toBeNull();
    });
    it('leaves undo snapshots intact',()=>{
        expect(changeSet(ids,'first',['c'])).toEqual(['c','a','b']);
        expect(changeSet(ids,'keep',['b'])).toEqual(ids);
        expect(changeSet(ids,'drop',['b'])).toEqual(['a','c']);
        expect(ids).toEqual(['a','b','c']);
    });
});

it('formats video lengths independently of the modification time',()=>{
    expect([null,NaN,Infinity,-1,0,0.2,56,59.9,3605].map(clipDuration))
        .toEqual(['','','','','','0:01','0:56','1:00','1:00:05']);
});

it('reconnects changed Picks by exact path and preserves order and missing slots', async () => {
    const {resolvePicks}=await import('./today');
    const paths={old:'/a/clip.mp4',missing:'/b/clip.mp4'};
    const scan=new Map([['/a/clip.mp4','fresh'],['/c/clip.mp4','different']]);
    expect(resolvePicks(['first','old','missing','fresh'],paths,scan)).toEqual(['first','fresh','missing']);
    expect(resolvePicks(['old','missing'],paths,new Map())).toEqual(['old','missing']);
});
