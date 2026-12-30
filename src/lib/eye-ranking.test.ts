import { describe, expect, it } from 'vitest';
import { evidence, rankBurst, type Frame } from './eye-ranking';

function frame(index: number, left: number, right: number, openness: number | null = 0.3): Frame {
    const eye = (sharpness: number) => ({ sharpness, openness, x: 0, y: 0, crop: '', crop_width: 320 });
    return { index, id: String(index), name: 'portrait', result: { preview: '', note: null, eyes: [eye(left), eye(right)] } };
}

describe('burst review', () => {
    it('uses the softer eye and separates a sharp possible blink', () => {
        const frames = [frame(0, 40, 4), frame(1, 16, 18), frame(2, 55, 55, .08)];
        const result = rankBurst(frames);
        expect(result.ranked.map(r => r.frame.index)).toEqual([1, 0, 2]);
        expect(result.suggestion?.score).toBe(16);
        expect(result.ranked[2].status).toBe('Possible blink');
        expect(frames.map(f => f.index)).toEqual([0, 1, 2]);
    });
    it('withholds close calls, incomplete scans, flat patches and single usable frames', () => {
        const a = frame(0, 20, 20);
        for (const other of [frame(1, 21, 21), frame(1, 20.001, 22), frame(1, 0, 0), frame(1, 5, 6, null)]) {
            expect(rankBurst([a, other]).suggestion).toBeNull();
        }
        expect(rankBurst([a, frame(1, 10, 10), { ...a, result: undefined }]).suggestion).toBeNull();
        expect(rankBurst([]).suggestion).toBeNull();
    });
    it('allows a manual state override without overwriting detector evidence', () => {
        const a = frame(0, 20, 20, null);
        const b = frame(1, 10, 11);
        expect(evidence(a).status).toBe('Blink unknown');
        a.blink = 'open';
        expect(rankBurst([a, b]).suggestion?.frame).toBe(a);
        a.blink = 'closed';
        expect(rankBurst([a, b]).suggestion).toBeNull();
        expect(a.result?.eyes?.[0].openness).toBeNull();
    });
});
