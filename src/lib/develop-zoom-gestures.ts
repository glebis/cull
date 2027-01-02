import { normalizeWheelDelta } from './gesture-interactions';
import type { Point } from './develop-zoom';

type View = {
    enabled: () => boolean;
    magnify: (factor: number, point: Point) => void;
    pan: (delta: Point) => void;
};

// Native WebKit magnification is cumulative. Touch and ctrl-wheel can also
// be emitted during a pinch: the first actual two-touch / gesture stream owns
// it, and its cumulative scale is converted to incremental factors.
export function installDevelopZoomGestures(stage: HTMLElement, bounds: HTMLElement, view: View) {
    let active: { type: 'touch' | 'gesture'; scale: number; point: Point } | undefined;
    const reset = () => { active = undefined; };
    const controller = new AbortController();
    const options = { signal: controller.signal, passive: false };
    const excluded = (event: Event) => event.target instanceof Element &&
        !!event.target.closest('button,input,select,textarea,[contenteditable=true],[popover]');
    function centerPoint(x: number, y: number): Point {
        const rect = bounds.getBoundingClientRect();
        return {
            x: Number.isFinite(x) ? x - rect.left - rect.width / 2 : 0,
            y: Number.isFinite(y) ? y - rect.top - rect.height / 2 : 0,
        };
    }
    function gesture(event: Event) {
        if (excluded(event)) { reset(); return; }
        const type = event.type.startsWith('touch') ? 'touch' : 'gesture';
        if (!view.enabled()) {
            // Fit-only tools still must not page-zoom the native webview.
            // Keep single-touch editing events independent of magnification.
            if (type === 'gesture' || (event as TouchEvent).touches?.length > 1 || active)
                event.preventDefault();
            reset();
            return;
        }
        if (active && active.type !== type) { event.preventDefault(); return; }
        if (/end|cancel/.test(event.type)) {
            if (active) event.preventDefault();
            reset();
            return;
        }
        let { clientX: x, clientY: y, scale } = event as Event & {
            clientX: number; clientY: number; scale: number;
        };
        if (type === 'touch') {
            const touches = (event as TouchEvent).touches;
            if (touches.length !== 2) { reset(); return; }
            x = (touches[0].clientX + touches[1].clientX) / 2;
            y = (touches[0].clientY + touches[1].clientY) / 2;
            scale = Math.hypot(touches[0].clientX - touches[1].clientX,
                touches[0].clientY - touches[1].clientY);
        }
        if (!(scale > 0 && Number.isFinite(scale))) return;
        const point = centerPoint(x, y);
        if (event.type.endsWith('start')) {
            active = { type, scale, point };
        } else if (active) {
            view.magnify(scale / active.scale, active.point);
            if (type === 'touch') view.pan({ x: point.x - active.point.x, y: point.y - active.point.y });
            active = { type, scale, point };
        } else return;
        event.preventDefault();
    }
    function wheel(event: WheelEvent) {
        if (excluded(event)) return;
        if (!view.enabled()) {
            if (event.ctrlKey || event.metaKey || event.altKey) {
                event.preventDefault(); event.stopPropagation();
            }
            return;
        }
        // Plain two-finger motion is pan, including at Fit; never a photo swipe.
        event.preventDefault();
        event.stopPropagation();
        if (active) return;
        const delta = normalizeWheelDelta(event, bounds.getBoundingClientRect().height);
        // A traditional line-mode wheel magnifies. A pixel-mode trackpad or
        // Magic Mouse pans unless its zoom modifier is held.
        if (event.ctrlKey || event.metaKey || event.altKey || (event.deltaMode === 1 && !event.deltaX)) {
            if (delta.deltaY) view.magnify(Math.exp(Math.max(-.5, Math.min(.5, -delta.deltaY / 110))),
                centerPoint(event.clientX, event.clientY));
        } else {
            view.pan({ x: -delta.deltaX, y: -delta.deltaY });
        }
    }
    for (const name of ['gesturestart', 'gesturechange', 'gestureend', 'touchstart', 'touchmove', 'touchend', 'touchcancel'])
        stage.addEventListener(name, gesture, options);
    stage.addEventListener('wheel', wheel, options);
    window.addEventListener('blur', reset, options);
    return { reset, dispose: () => controller.abort() };
}
