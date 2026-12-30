export function parseRafSensorPreview(buffer: ArrayBuffer) {
    if (buffer.byteLength < 10) throw new Error('Empty RAF sensor preview');
    const view = new DataView(buffer);
    const width = view.getUint32(0, true);
    const height = view.getUint32(4, true);
    if (!width || !height || view.getUint16(8) !== 0xffd8) {
        throw new Error('Invalid RAF sensor preview');
    }
    return { width, height, image: new Blob([new Uint8Array(buffer, 8)], { type: 'image/jpeg' }) };
}
