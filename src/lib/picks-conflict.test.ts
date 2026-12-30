import {describe, expect, it} from 'vitest';
import {copyName, keepBoth} from './picks-conflict';

const base = {
    name: 'Picks',
    sets: {Picks: ['a','b','c'], Other: ['a']},
    pickPaths: {a:'/a', b:'/b', c:'/c'},
    notes: {}, history: [], marked: ['a'], locale:'en-US'
};
const local = {...base, sets:{...base.sets,Picks:['c','a','b']}};
const remote = {...base, sets:{Picks:['b','a','c'], Other:['b']}};

describe('saving conflicting Picks',()=>{
    it('keeps both orders, opens the local copy and leaves other saved edits intact',()=>{
        const result=keepBoth(base,remote,local);
        expect(result.name).toBe('Picks (2)');
        expect(result.sets).toEqual({...remote.sets,'Picks (2)':['c','a','b']});
        expect(result.pickPaths).toEqual(base.pickPaths);
        expect(result.sets['Picks (2)']).not.toBe(local.sets.Picks);
        expect(Object.keys(remote.sets)).toEqual(['Picks','Other']);
    });
    it('reserves names from both windows and handles custom names',()=>{
        expect(copyName('Trip',{'trip (2)':[]},{'Trip (3)':[]})).toBe('Trip (4)');
        const saved={...remote,sets:{...remote.sets,'Picks (2)':['c']}};
        expect(keepBoth(base,saved,local).sets).toEqual({...saved.sets,'Picks (3)':local.sets.Picks});
    });
    it('trims a custom name and preserves both lists and their order',()=>{
        const result=keepBoth(base,remote,local,'  Для печати  ');
        expect(result.name).toBe('Для печати');
        expect(result.sets).toEqual({...remote.sets,'Для печати':local.sets.Picks});
    });
    it('rejects empty, reserved and equivalent names from either window',()=>{
        const saved={...remote,sets:{...remote.sets,'Café':[]}};
        const draft={...local,sets:{...local.sets,'Черновик':[]}};
        for(const name of ['  ','','__proto__','constructor',' picks ','CAFE\u0301','ЧЕРНОВИК']){
            expect(()=>keepBoth(base,saved,draft,name)).toThrow();
        }
    });
    it('reserves the chosen name before auto-naming another conflicting set',()=>{
        const draft={...local,sets:{Other:['c'],Picks:local.sets.Picks}};
        const result=keepBoth(base,remote,draft,'Other (2)');
        expect(result.sets['Other (2)']).toEqual(local.sets.Picks);
        expect(result.sets['Other (3)']).toEqual(['c']);
    });
    it('keeps empty versions and avoids copying identical lists',()=>{
        expect(keepBoth(null,remote,{...local,sets:{Picks:[]}}).sets['Picks (2)']).toEqual([]);
        expect(keepBoth(base,remote,remote).sets).toEqual(remote.sets);
    });
    it('keeps new paths, notes and history without resurrecting removed marks',()=>{
        const noteA={at:0,text:'A'},noteB={at:1,text:'B'};
        const entry={set:'Picks',at:'12:00',path:'/a'};
        const result=keepBoth(base,{...remote,marked:[],notes:{a:[noteA]},history:[entry]},
            {...local,sets:{Picks:['d']},pickPaths:{d:'/d'},notes:{a:[noteB]},marked:['a','d']});
        expect(result.notes.a).toEqual([noteA,noteB]);
        expect(result.history).toEqual([entry]);
        expect(result.marked).toEqual(['d']);
        expect(result.pickPaths).toEqual({...base.pickPaths,d:'/d'});
    });
});
