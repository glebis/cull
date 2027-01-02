import { expect, it } from 'vitest';
import { copyAdjustments, pasteAdjustments } from './develop-clipboard';
import { fresh } from './develop';

it('copies tone independently and preserves target geometry and local work', () => {
    const source = fresh(), target = fresh();
    expect(() => pasteAdjustments(target)).toThrow();
    source.adjust.basic[2] = 1;
    source.curves[0][1] = 70;
    target.crop = [5, 6, 7, 8];
    target.turns = 1;
    copyAdjustments(source);
    source.adjust.basic[2] = 0;
    const result = pasteAdjustments(target);
    expect(result.adjust.basic[2]).toBe(1);
    expect(result.curves[0][1]).toBe(70);
    expect(result.crop).toEqual(target.crop);
    expect(result.turns).toBe(1);
    expect(target.adjust.basic[2]).toBe(0);
});
