import { expect, it } from 'vitest';
import { CaptureHistory } from './capture-history';

it('keeps texture, exposure, retouch, reset and the loaded draft independently reversible', async () => {
    const h = new CaptureHistory('loaded'), texture = new EventTarget(), exposure = new EventTarget();
    h.record('texture 50',texture);
    h.record('texture 90',texture);
    h.endGesture();
    h.record('exposure 0',exposure);
    h.record('exposure 0.22',exposure);
    h.record('mask + heal');
    h.record('import');
    const seen:string[] = [];
    const apply = async (v:string) => { seen.push(v); return true; };
    while (h.canUndo) await h.step(false,apply);
    expect(seen).toEqual(['mask + heal','exposure 0.22','texture 90','loaded']);
    await h.step(true,apply);
    expect(seen.at(-1)).toBe('texture 90');
    h.record('texture 80',texture);
    expect(h.canRedo).toBe(false);
    h.endGesture();
    h.record('texture 85',texture);
    await h.step(false,apply);
    expect(seen.at(-1)).toBe('texture 80');
});

it('does not advance history if the other RAF renderer failed or is still loading', async () => {
    const h = new CaptureHistory('protected');
    h.record('old');
    const seen:string[] = [];
    await h.step(false,async v=>{
        seen.push(v);
        await h.step(true, async ()=>{ throw Error('double apply'); });
        return false;
    });
    expect(h.canUndo).toBe(true);
    expect(h.canRedo).toBe(false);
    await expect(h.step(false,async ()=>{ throw Error('offline'); })).rejects.toThrow('offline');
    await h.step(false,async v=>{ seen.push(v); return true; });
    expect(seen).toEqual(['protected','protected']);
    expect(h.canUndo).toBe(false);
    expect(h.canRedo).toBe(true);
});

it('ignores a drag back to the same value, keeps a maximum of 50 edits and drops stale redo', async () => {
    const h = new CaptureHistory('0'), slider=new EventTarget();
    h.record('1',slider);
    h.record('0',slider);
    expect(h.canUndo).toBe(false);
    h.endGesture();
    for (let i=1;i<=60;i++) h.record(String(i));
    let last = '', count = 0;
    while (h.canUndo) await h.step(false,async v=>{ count++;last=v;return true; });
    expect([count,last]).toEqual([50,'10']);
    h.record('new');
    expect(h.canRedo).toBe(false);
});
