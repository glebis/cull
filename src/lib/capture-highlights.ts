import type { Recipe } from './develop';
import { hasWork, paintWork } from './retouch';

export type PreviewSource = {
    image: HTMLCanvasElement;
    activeWidth: number;
    activeHeight: number;
    gain?: number;
    pixels?: Uint16Array;
};

// Match capture_pixels.rs. The gain is measured once from the entire original.
// Exposure is computed before compressing bright values into the display range.
export function exposed(code: number, gain: number) {
    const linear = code <= 0.04045 ? code / 12.92 : ((code + 0.055) / 1.055) ** 2.4;
    const value = linear * gain;
    const v = value <= 0.0031308 ? 12.92 * value : 1.055 * value ** (1 / 2.4) - 0.055;
    const knee = 0.82;
    return v <= knee ? v : 1 - (1 - knee) * Math.exp((knee - v) / (1 - knee));
}

export function header(raw: ArrayBuffer, protectedMode: boolean) {
    if (raw.byteLength < 16) throw Error('Incomplete RAF preview.');
    const h = new DataView(raw);
    const activeWidth = h.getUint32(0, true), activeHeight = h.getUint32(4, true);
    if (!activeWidth || !activeHeight || activeWidth > 30000 || activeHeight > 30000 ||
        activeWidth * activeHeight > 150000000) throw Error('Unexpected image dimensions.');
    if (!protectedMode) {
        if (h.getUint32(8) !== 0x89504e47) throw Error('Expected legacy PNG preview.');
        return { activeWidth, activeHeight };
    }
    if (raw.byteLength < 28 || h.getUint32(8) !== 0x484c4432) throw Error('Expected high precision preview.');
    const width = h.getUint32(12, true), height = h.getUint32(16, true), gain = h.getFloat64(20, true);
    if (!width || !height || Math.max(width, height) > 2048 || raw.byteLength !== 28 + width * height * 6 ||
        !(gain >= 1 && gain <= 16.000001)) throw Error('Corrupt high precision preview.');
    return { activeWidth, activeHeight, width, height, gain, pixels: new Uint16Array(raw, 28) };
}

export function afterExposure<T extends Recipe>(r: T): T {
    return { ...r, adjust: { ...r.adjust, basic: r.adjust.basic.map((v, i) => i === 2 ? 0 : v) } };
}

export function exposeSamples(p: Uint8ClampedArray, gain: number) {
    const lut = Uint8ClampedArray.from({ length: 256 }, (_, i) => exposed(i / 255, gain) * 255);
    for (let i = 0; i < p.length; i += 4) {
        p[i] = lut[p[i]];
        p[i + 1] = lut[p[i + 1]];
        p[i + 2] = lut[p[i + 2]];
    }
}

export function exposedCanvas(source: PreviewSource, ev: number | null, pixels = source.pixels) {
    if (!pixels || !source.gain) return source.image;
    const c = document.createElement('canvas');
    c.width = source.image.width;
    c.height = source.image.height;
    const ctx = c.getContext('2d')!;
    const out = ctx.createImageData(c.width, c.height), p = out.data;
    const lut = new Uint8ClampedArray(65536);
    const gain = source.gain * 2 ** (ev ?? 0);
    for (let i = 0; i < 65536; i++) lut[i] = ev === null ? i / 257 : 255 * exposed(i / 65535, gain);
    for (let i = 0, k = 0; i < pixels.length; i += 3, k += 4) {
        p[k] = lut[pixels[i]];
        p[k + 1] = lut[pixels[i + 1]];
        p[k + 2] = lut[pixels[i + 2]];
        p[k + 3] = 255;
    }
    ctx.putImageData(out, 0, 0);
    return c;
}

// Both editors work from the same unpainted buffer. In particular a preview
// update must never burn a repair into the donor for the next update.
export function paintedHighlights(source: PreviewSource, ev: number, work?: Recipe['retouch']) {
    if (!source.pixels) throw Error('Missing high precision input.');
    if (!hasWork(work)) return ev === 0 ? source.image : exposedCanvas(source, ev);
    const copy = source.pixels.slice();
    paintWork(copy, source.image.width, source.image.height, 3, work);
    return exposedCanvas(source, ev, copy);
}

export async function decodePreview(raw: ArrayBuffer, protectedMode: boolean): Promise<PreviewSource> {
    const info = header(raw, protectedMode);
    const image = document.createElement('canvas');
    if (info.pixels) {
        image.width = info.width;
        image.height = info.height;
        const source = { ...info, image };
        source.image = exposedCanvas(source, 0);
        return source;
    }
    const img = new Image();
    img.src = URL.createObjectURL(new Blob([new Uint8Array(raw, 8)], { type: 'image/png' }));
    try {
        await img.decode();
        image.width = img.naturalWidth;
        image.height = img.naturalHeight;
        image.getContext('2d')!.drawImage(img, 0, 0);
        return { ...info, image };
    } finally {
        URL.revokeObjectURL(img.src);
    }
}
