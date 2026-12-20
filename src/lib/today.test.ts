import {describe,it,expect} from 'vitest';
import {parseAction,dayKey,changeSet,visible} from './today';
import type {TodayItem} from './api';

describe('Today',()=>{
    const ids=['a','b','c'];
    it('uses local calendar boundaries and separates folder activity',()=>{
        const d=new Date(2026,11,20,0,0,0);
        const item={path:'a',modified:d.getTime(),generated:false} as TodayItem;
        expect(dayKey(d)).toBe('2026-12-20');
        expect(visible([item,{...item,modified:+d-1}],dayKey(d),'',false)).toEqual([item]);
        expect(visible([item],dayKey(d),'',true)).toEqual([]);
    });
    it('anchors English and Russian to one numbered view',()=>{
        for(const phrase of ['Keep one, two and three.', 'оставь 1, два и три'])
            expect(parseAction(phrase,ids)).toEqual({kind:'keep',ids});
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
