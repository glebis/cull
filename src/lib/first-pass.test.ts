import {describe,it,expect} from 'vitest';
import {reviewUpdates,nextWarning,reviewScope,zoom,type Frame} from './first-pass';
import type {ImageWithFile} from './api';

describe('First pass',()=>{
 const rows=Array.from({length:101},(_,i)=>({image:{id:String(i),format:'png'}} as ImageWithFile));
 it('scopes to explicit visible selection without silently truncating',()=>{
   expect(reviewScope(rows,new Set(['5','2']))).toEqual([rows[2],rows[5]]);
   expect(()=>reviewScope(rows,new Set())).toThrow();
   expect(()=>reviewScope(rows,new Set(['absent']))).toThrow();
 });
 it('advances across the last flag and stops after the last choice',()=>{
   const q=['a','b','c'].map(id=>({id} as Frame));
   expect(nextWarning(q,'b')).toBe('c');
   expect(nextWarning(q,'c')).toBe('a');
   expect(nextWarning(q.slice(0,1),'a')).toBeNull();
 });
 it('preserves alignment and the detail beneath the pointer',()=>{
   const left=zoom({x:20,y:10,s:1},2,80,40);
   const right=zoom({x:8,y:4,s:1},2,80,40);
   expect(left.x-right.x).toBe(24);
   expect((80-left.x)/left.s).toBe(60);
 });
});

describe('first-pass refresh notifications', () => {
    it('coalesces MCP changes during work and drains again after a racing refresh', () => {
        let busy = true;
        let reads = 0;
        const updates = reviewUpdates(() => busy, () => {
            busy = true;
            reads++;
        });
        updates.request();
        updates.request();
        expect(reads).toBe(0);
        busy = false;
        updates.flush();
        expect(reads).toBe(1);
        updates.request();
        busy = false;
        updates.flush();
        expect(reads).toBe(2);
        busy = false;
        updates.flush();
        expect(reads).toBe(2);
        updates.request();
        expect(reads).toBe(3);
    });
});
