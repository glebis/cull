import { describe, expect, it } from 'vitest';
import {
    developGeometry as geometry, fitDevelopView as fit, panDevelop as pan,
    stepDevelopZoom as step, toggleDevelopInspection as toggle, zoomDevelop as zoom,
    type DevelopView,
} from './develop-zoom';

const image = { width: 2048, height: 1536 };
const view = { width: 800, height: 600 };

describe('Develop preview magnification', () => {
    it('fits without stretching and reaches exact preview pixels rather than a fit-relative 100%', () => {
        const base = geometry(fit(), view, image)!;
        expect(base.fit).toBe(800 / 2048);
        expect(base.fitSize).toEqual(view);
        expect(base.canPan).toBe(false);
        const actual = geometry(zoom(fit(), view, image, 1), view, image)!;
        expect(actual.scale).toBe(1);
        expect(actual.multiplier * actual.fitSize.width).toBe(2048);
        expect(actual.multiplier * actual.fitSize.height).toBe(1536);
        expect(actual.canPan).toBe(true);
        expect(geometry(fit(), { width: 800, height: 600 }, { width: 320, height: 240 })?.scale).toBe(1);
    });
    it('anchors zoom under the cursor, panning only within the visible raster', () => {
        const point = { x: 100, y: -70 };
        const before = geometry(fit(), view, image)!;
        const chosen = zoom(fit(), view, image, 1, point);
        const after = geometry(chosen, view, image)!;
        expect((point.x - before.pan.x) / before.scale).toBeCloseTo((point.x - after.pan.x) / after.scale);
        expect((point.y - before.pan.y) / before.scale).toBeCloseTo((point.y - after.pan.y) / after.scale);
        const far = geometry(pan(chosen, view, image, { x: -1e6, y: 1e6 }), view, image)!;
        expect(far.pan).toEqual({ x: -(2048 - 800) / 2, y: (1536 - 600) / 2 });
        const portrait = { width: 800, height: 1600 };
        const portraitView = zoom(fit(), view, portrait, .5);
        const portraitPan = geometry(pan(portraitView, view, portrait, { x: 500, y: 500 }), view, portrait)!;
        expect(portraitPan.pan).toEqual({ x: 0, y: 100 });
    });
    it('retains the chosen actual scale and normalized focus through a resize', () => {
        const chosen = pan(zoom(fit(), view, image, 1), view, image, {x: 150, y: -80});
        const small = geometry(chosen, {width: 500, height: 350}, image)!;
        const big = geometry(chosen, {width: 1300, height: 800}, image)!;
        expect(small.scale).toBe(1);
        expect(big.scale).toBe(1);
        expect(small.pan.x).toBeCloseTo(big.pan.x);
        expect(small.pan.y).toBeCloseTo(big.pan.y);
        expect(geometry(chosen, {width: 2500,height: 1900}, image)!.pan).toEqual({x: 0,y: 0});
        expect(geometry(chosen, view, image)!.pan.x).toBeCloseTo(150);
    });
    it('has bounded zoom steps, fit reset, and predictable smart zoom', () => {
        let v: DevelopView = fit();
        v = step(v, view, image, 1);
        expect(geometry(v,view,image)?.scale).toBe(.5);
        v = step(v, view, image, -1);
        expect(v).toEqual(fit());
        v = toggle(v, view, image, {x:-40,y:20});
        expect(geometry(v,view,image)?.scale).toBe(1);
        expect(toggle(v, view, image)).toEqual(fit());
        expect(geometry(zoom(v,view,image,1000),view,image)?.scale).toBe(4);
        expect(zoom(v,view,image,.001)).toEqual(fit());
        expect(zoom(v,view,image,Infinity)).toEqual(v);
        expect(geometry(v,{width:0,height:100},image)).toBeNull();
    });
});
