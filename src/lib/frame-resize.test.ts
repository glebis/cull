// @vitest-environment jsdom
import { readFileSync } from 'node:fs';
import { afterEach, expect, it, vi } from 'vitest';
import { observeFrameSize } from './frame-resize';
afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });
it('coalesces delivery, uses the last size and cancels on unmount', () => {
    let deliver!: (entries: unknown[]) => void;
    let flush!: () => void;
    const cancel = vi.fn();
    vi.stubGlobal('ResizeObserver', class {
        constructor(cb: typeof deliver) { deliver = cb; }
        observe() {} disconnect() {}
    });
    vi.stubGlobal('requestAnimationFrame', vi.fn(cb => { flush = cb; return 7; }));
    vi.stubGlobal('cancelAnimationFrame', cancel);
    const write = vi.fn();
    const stop = observeFrameSize(document.body, write);
    for (const width of [400,500]) deliver([{contentRect:{width}}]);
    expect(write).not.toHaveBeenCalled();
    expect(requestAnimationFrame).toHaveBeenCalledTimes(1);
    flush();
    expect(write).toHaveBeenCalledWith({width:500});
    deliver([{contentRect:{width:300}}]);
    stop();
    expect(cancel).toHaveBeenCalledWith(7);
});
it('keeps resize delivery diagnostics without swallowing actual errors', () => {
    const script = readFileSync('src/app.html','utf8').split('<script>')[1].split('</script>')[0];
    const events = new EventTarget();
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    new Function('window','document',script)(events,document);
    const message='ResizeObserver loop completed with undelivered notifications.';
    events.dispatchEvent(new ErrorEvent('error',{message}));
    expect(warn).toHaveBeenCalledWith(message);
    expect(document.querySelector('#smoke-error-banner')).toBeNull();
    events.dispatchEvent(new ErrorEvent('error',{message:'Actual failure',error:new Error('Actual failure')}));
    expect(document.querySelector('#smoke-error-banner')?.textContent).toContain('Actual failure');
});
