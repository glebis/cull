import type { CaptureDraft } from './capture-match';

// A single scratch image for the open Session photo. The caller may mutate
// returned pixels until the next call. Restore the exact pre-mask grade on
// every hit, so even a subtracted stroke or a failed paint cannot accumulate.
export class CapturePreviewBase {
    private entry?: {
        source: object;
        key: string;
        pixels: ImageData;
        clean: Uint8ClampedArray;
    };

    clear() { this.entry=undefined; }

    paint(source: object, draft: CaptureDraft, render: () => ImageData) {
        // Only the imported mask is applied *after* the base. Heal, local
        // exposure, color, curve, crop and every other input stay in the key.
        const key=JSON.stringify({...draft, captureRetouch:undefined});
        const prior=this.entry;
        if (prior && prior.source===source && prior.key===key) {
            prior.pixels.data.set(prior.clean);
            return prior.pixels;
        }
        this.clear();
        const pixels=render();
        if (pixels.data.byteLength<=8*1024*1024)
            this.entry={source,key,pixels,clean:pixels.data.slice()};
        return pixels;
    }
}
