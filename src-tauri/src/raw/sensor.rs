//! Full-resolution, display-ready render from the RAF sensor mosaic.
//! The fast embedded preview remains a separate path for browsing/import.
#[path = "sensor_jpeg.rs"]
mod sensor_jpeg;
use std::io::Read;
use std::path::Path;

const MAX_RAF_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PIXELS: u64 = 150_000_000;
pub(crate) const HEADER_BYTES: usize = 8;

#[cfg(test)]
pub(crate) fn render_raf(path: &Path) -> Result<Vec<u8>, String> {
    render_until(path, || false)
}

pub(crate) fn render_until(
    path: &Path,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<Vec<u8>, String> {
    let check = || {
        if cancelled() {
            Err("RAW preview request was superseded")
        } else {
            Ok(())
        }
    };
    let source = std::fs::File::open(path).map_err(|e| format!("Cannot open RAF: {e}"))?;
    let size = source
        .metadata()
        .map_err(|e| format!("Cannot stat RAF: {e}"))?
        .len();
    if size > MAX_RAF_BYTES {
        return Err("RAF exceeds the sensor preview size limit".into());
    }
    let mut data = Vec::with_capacity(size as usize);
    source
        .take(MAX_RAF_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Cannot read RAF: {e}"))?;
    if data.len() as u64 > MAX_RAF_BYTES || !data.starts_with(b"FUJIFILMCCD-RAW ") {
        return Err("Not a supported Fuji RAF".into());
    }

    let mut raw =
        rsraw::RawImage::open(&data).map_err(|e| format!("Cannot open sensor data: {e}"))?;
    let pixels = u64::from(raw.width()) * u64::from(raw.height());
    if !(1..=MAX_PIXELS).contains(&pixels) {
        return Err("RAF sensor dimensions exceed the preview limits".into());
    }
    raw.set_use_camera_wb(true);
    check()?;
    raw.unpack()
        .map_err(|e| format!("Cannot unpack RAF sensor data: {e}"))?;
    check()?;
    let frame = raw
        .process::<{ rsraw::BIT_DEPTH_8 }>()
        .map_err(|e| format!("Cannot render RAF sensor data: {e}"))?;
    // LibRaw applies the camera orientation and gives the active image bounds.
    let (width, height) = (frame.width(), frame.height());
    let pixels = u64::from(width) * u64::from(height);
    if !(1..=MAX_PIXELS).contains(&pixels)
        || frame.bits() != 8
        || frame.colors() != 3
        || frame.data_size() as u64 != pixels * 3
    {
        return Err("Unexpected RAF sensor render format".into());
    }
    drop(raw);
    drop(data);

    // Compact binary IPC: little-endian width/height, then a newly encoded
    // display image. No bytes from the camera's embedded JPEG are used.
    check()?;
    let mut output = sensor_jpeg::encode(&frame, width, height, &cancelled)?;
    let len = output.len();
    output.resize(len + HEADER_BYTES, 0);
    output.copy_within(..len, HEADER_BYTES);
    output[..4].copy_from_slice(&width.to_le_bytes());
    output[4..8].copy_from_slice(&height.to_le_bytes());
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_raf_and_damaged_raf() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("bad.raf");
        for input in [b"Not a RAF".as_slice(), b"FUJIFILMCCD-RAW "] {
            std::fs::write(&path, input).unwrap();
            assert!(render_raf(&path).is_err());
        }
    }

    // Local regression fixture; never check private camera originals into git.
    #[test]
    #[ignore = "requires a real RAF via CULL_TEST_RAF_PATH"]
    fn renders_raf_independently_of_embedded_jpeg_pixels() {
        let path = std::env::var_os("CULL_TEST_RAF_PATH").expect("CULL_TEST_RAF_PATH");
        let raf = Path::new(&path);
        let full = render_raf(raf).unwrap();
        let width = u32::from_le_bytes(full[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(full[4..8].try_into().unwrap());
        assert_eq!(
            image::load_from_memory(&full[HEADER_BYTES..])
                .unwrap()
                .into_rgb8()
                .dimensions(),
            (width, height)
        );
        let mut input = std::fs::read(raf).unwrap();
        let offset = u32::from_be_bytes(input[84..88].try_into().unwrap()) as usize;
        let length = u32::from_be_bytes(input[88..92].try_into().unwrap()) as usize;
        let embedded = image::load_from_memory(&input[offset..offset + length]).unwrap();
        assert!(width as u64 * height as u64 > embedded.width() as u64 * embedded.height() as u64);
        // Preserve the EXIF-bearing JPEG headers: some RAFs depend on them to
        // identify the camera. Corrupt the image scan, not its metadata.
        let jpeg = &mut input[offset..offset + length];
        let mut marker = 2;
        loop {
            assert_eq!(jpeg[marker], 0xff);
            let code = jpeg[marker + 1];
            let size = u16::from_be_bytes([jpeg[marker + 2], jpeg[marker + 3]]) as usize;
            marker += 2 + size;
            if code == 0xda {
                break;
            }
        }
        let end = jpeg.len() - 2;
        assert!(marker < end);
        jpeg[marker..end].fill(0);
        if let Ok(changed) = image::load_from_memory(jpeg) {
            assert_ne!(changed.as_bytes(), embedded.as_bytes());
        }
        let temp = tempfile::tempdir().unwrap();
        let stripped = temp.path().join("damaged-embedded-image.raf");
        std::fs::write(&stripped, input).unwrap();
        assert_eq!(full, render_raf(&stripped).unwrap());
    }
}
