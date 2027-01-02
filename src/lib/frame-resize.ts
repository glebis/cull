// Applying layout state during ResizeObserver delivery can invalidate a
// shallower element in the same pass. Publish the latest size next frame.
export function observeFrameSize(target: Element, apply: (rect: DOMRectReadOnly) => void) {
    let frame: number | undefined;
    let latest: DOMRectReadOnly;
    const observer = new ResizeObserver(entries => {
        if (!entries.length) return;
        latest = entries[entries.length - 1].contentRect;
        if (frame !== undefined) return;
        frame = requestAnimationFrame(() => {
            frame = undefined;
            apply(latest);
        });
    });
    observer.observe(target);
    return () => {
        observer.disconnect();
        if (frame !== undefined) cancelAnimationFrame(frame);
    };
}
