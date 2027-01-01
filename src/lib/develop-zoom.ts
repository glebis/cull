import { computeLoupeFitSize, nextLoupeNaturalZoomPreset } from './loupe-transform';

export type Size = { width: number; height: number };
export type Point = { x: number; y: number };
export type DevelopView = { mode: 'fit' } | { mode: 'preview'; scale: number; focus: Point };
export const fitDevelopView = (): DevelopView => ({ mode: 'fit' });
const MAX = 4;
const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(n, max));
const validSize = (s: Size) => [s.width, s.height].every(v => Number.isFinite(v) && v > 0);
const center: Point = { x: .5, y: .5 };

function boundedPan(image: Size, viewport: Size, scale: number, pan: Point): Point {
    const limitX = Math.max(0, (image.width * scale - viewport.width) / 2);
    const limitY = Math.max(0, (image.height * scale - viewport.height) / 2);
    return { x: limitX ? clamp(pan.x, -limitX, limitX) : 0, y: limitY ? clamp(pan.y, -limitY, limitY) : 0 };
}

// Magnification is relative to rendered preview pixels, not the (possibly much
// larger) original RAW. Like Loupe, 100% is one raster pixel per CSS pixel.
export function developGeometry(view: DevelopView, viewport: Size, image: Size) {
    if (!validSize(viewport) || !validSize(image)) return null;
    const fitSize = computeLoupeFitSize(viewport, image);
    const fit = fitSize.width / image.width;
    const scale = view.mode === 'fit' ? fit : clamp(view.scale, fit, MAX);
    const focus = view.mode === 'fit' ? center : view.focus;
    const pan = boundedPan(image, viewport, scale, {
        x: (.5 - focus.x) * image.width * scale,
        y: (.5 - focus.y) * image.height * scale,
    });
    return {
        fit, fitSize, scale, pan, multiplier: scale / fit,
        canPan: image.width * scale > viewport.width + .5 || image.height * scale > viewport.height + .5,
    };
}

function withPan(scale: number, pan: Point, viewport: Size, image: Size): DevelopView {
    const bounded = boundedPan(image, viewport, scale, pan);
    return {
        mode: 'preview', scale, focus: {
            x: .5 - bounded.x / (image.width * scale),
            y: .5 - bounded.y / (image.height * scale),
        },
    };
}

// Pointer is relative to the center of the untransformed viewport, in CSS px.
export function zoomDevelop(view: DevelopView, viewport: Size, image: Size,
    nextScale: number, pointer: Point = { x: 0, y: 0 }): DevelopView {
    const previous = developGeometry(view, viewport, image);
    if (!previous || !Number.isFinite(nextScale) || nextScale <= 0 ||
        !Number.isFinite(pointer.x) || !Number.isFinite(pointer.y)) return view;
    const scale = clamp(nextScale, previous.fit, MAX);
    if (scale <= previous.fit + 1e-8) return fitDevelopView();
    // If the pointer rests in letterboxing, anchor to the nearest photo edge.
    const u = clamp(.5 + (pointer.x - previous.pan.x) / (image.width * previous.scale), 0, 1);
    const v = clamp(.5 + (pointer.y - previous.pan.y) / (image.height * previous.scale), 0, 1);
    return withPan(scale, {
        x: pointer.x - (u - .5) * image.width * scale,
        y: pointer.y - (v - .5) * image.height * scale,
    }, viewport, image);
}

export function panDevelop(view: DevelopView, viewport: Size, image: Size, delta: Point): DevelopView {
    const geometry = developGeometry(view, viewport, image);
    if (!geometry?.canPan || !Number.isFinite(delta.x) || !Number.isFinite(delta.y)) return view;
    return withPan(geometry.scale, {
        x: geometry.pan.x + delta.x, y: geometry.pan.y + delta.y,
    }, viewport, image);
}

export function stepDevelopZoom(view: DevelopView, viewport: Size, image: Size, direction: 1 | -1) {
    const geometry = developGeometry(view, viewport, image);
    if (!geometry) return view;
    const next = nextLoupeNaturalZoomPreset(geometry.scale, direction, geometry.fit);
    return zoomDevelop(view, viewport, image, next);
}

export function toggleDevelopInspection(view: DevelopView, viewport: Size, image: Size,
    point?: Point): DevelopView {
    const geometry = developGeometry(view, viewport, image);
    if (!geometry) return view;
    if (view.mode === 'fit' || geometry.scale <= geometry.fit + 1e-8) {
        return zoomDevelop(view, viewport, image, 1, point);
    }
    return fitDevelopView();
}
