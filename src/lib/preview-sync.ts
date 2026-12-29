import type { PreviewState } from './api';

type Update = { key: string; send: () => Promise<PreviewState> };

export function presentationQueue(pause = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms))) {
    let desired: Update | undefined;
    let active: Promise<void> | undefined;
    let acknowledged: string | undefined;
    async function drain() {
        while (desired) {
            const update: Update = desired;
            desired = undefined;
            if (acknowledged === update.key) continue;
            for (let attempt = 0; ; attempt++) {
                try {
                    await update.send();
                    acknowledged = update.key;
                    break;
                } catch (error) {
                    acknowledged = undefined;
                    if (desired) break;
                    if (attempt === 3) throw error;
                    await pause(80 * 2 ** attempt);
                    if (desired) break;
                }
            }
        }
    }
    function run(): Promise<void> {
        if (!active && desired) active = drain().finally(() => { active = undefined; });
        return active ?? Promise.resolve();
    }
    async function flush() {
        while (active || desired) await run();
    }
    return {
        publish(key: string, send: Update['send']) {
            desired = { key, send };
            return flush();
        },
        flush,
    };
}
export const previewUpdates = presentationQueue();

export type CaptureRequest = {
    id: string;
    destination: 'clipboard' | 'png';
    version: number;
    page: number | null;
    expires: number;
};

export function validateCapture(request: CaptureRequest, state: PreviewState | null) {
    if (!state?.image_id || state.blanked || state.version !== request.version ||
        (state.pdf_page_index ?? null) !== request.page || Date.now() >= request.expires) {
        throw new Error('Presentation unavailable or changed');
    }
}
