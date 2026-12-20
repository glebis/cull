import { describe, expect, it } from 'vitest';
import { parseRafSensorPreview } from './raf-sensor-preview';

describe('RAF sensor preview transport', () => {
    it('keeps the original dimensions and exposes only the display image', async () => {
        const buffer = new ArrayBuffer(12);
        const view = new DataView(buffer);
        view.setUint32(0, 11648, true);
        view.setUint32(4, 8736, true);
        view.setUint32(8, 0xffd8ffd9);
        const result = parseRafSensorPreview(buffer);
        expect(result).toMatchObject({ width: 11648, height: 8736 });
        expect(result.image.type).toBe('image/jpeg');
        expect(result.image.size).toBe(4);
    });

    it('rejects short responses and payloads that are not JPEG', () => {
        expect(() => parseRafSensorPreview(new ArrayBuffer(8))).toThrow();
        expect(() => parseRafSensorPreview(new ArrayBuffer(12))).toThrow();
    });
});
