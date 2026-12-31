use super::{RawDecoder, RawMetadata, RawPreview};
use std::path::Path;

pub struct FujiRafDecoder;

const RAF_MAGIC: &[u8; 16] = b"FUJIFILMCCD-RAW ";
const JPEG_OFFSET_POS: usize = 84;
const JPEG_LENGTH_POS: usize = 88;
const MIN_HEADER_SIZE: usize = 100;

#[derive(Debug)]
struct RafHeader {
    jpeg_offset: u32,
    jpeg_length: u32,
    camera_model: String,
}

fn parse_raf_header(data: &[u8]) -> Result<RafHeader, String> {
    if data.len() < MIN_HEADER_SIZE {
        return Err(format!("File too small for RAF: {} bytes", data.len()));
    }

    if &data[0..16] != RAF_MAGIC {
        return Err("Invalid RAF magic bytes".to_string());
    }

    let jpeg_offset = u32::from_be_bytes(
        data[JPEG_OFFSET_POS..JPEG_OFFSET_POS + 4]
            .try_into()
            .map_err(|_| "Failed to read JPEG offset")?,
    );
    let jpeg_length = u32::from_be_bytes(
        data[JPEG_LENGTH_POS..JPEG_LENGTH_POS + 4]
            .try_into()
            .map_err(|_| "Failed to read JPEG length")?,
    );

    let model_bytes = &data[28..60];
    let camera_model = std::str::from_utf8(model_bytes)
        .unwrap_or("")
        .trim_end_matches('\0')
        .trim()
        .to_string();

    if jpeg_offset == 0 {
        return Err("RAF JPEG offset is zero".to_string());
    }
    if jpeg_length == 0 {
        return Err("RAF JPEG length is zero".to_string());
    }

    Ok(RafHeader {
        jpeg_offset,
        jpeg_length,
        camera_model,
    })
}

// Keep Develop's bounded prefix reads separate from decoding. The camera JPEG
// and the sensor data can differ by hundreds of MiB on a GFX body.
const MAX_CAMERA_JPEG: u32 = 32 * 1024 * 1024;
// Full preview extraction previously read the entire RAF. Allow larger embedded
// previews than Develop while bounding allocations from untrusted headers.
const MAX_PREVIEW_JPEG: u32 = 128 * 1024 * 1024;

fn read_camera_jpeg(
    path: &Path,
    limit: usize,
    max_length: u32,
) -> Result<(RafHeader, Vec<u8>), String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = [0; MIN_HEADER_SIZE];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    let header = parse_raf_header(&bytes)?;
    let offset = u64::from(header.jpeg_offset);
    let length = u64::from(header.jpeg_length);
    if header.jpeg_length > max_length {
        return Err(format!("Camera JPEG exceeds {} MiB", max_length >> 20));
    }
    // Both fields are u32, so their sum fits in u64. Validate the entire
    // declared range before allocating, even when only reading a prefix.
    if offset < MIN_HEADER_SIZE as u64
        || offset + length > file.metadata().map_err(|e| e.to_string())?.len()
    {
        return Err("Invalid RAF JPEG range".into());
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut jpeg = vec![0; limit.min(header.jpeg_length as usize)];
    file.read_exact(&mut jpeg).map_err(|e| e.to_string())?;
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err("Missing camera JPEG".into());
    }
    Ok((header, jpeg))
}

pub(crate) fn camera_jpeg_prefix(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    read_camera_jpeg(path, limit, MAX_CAMERA_JPEG).map(|(_, jpeg)| jpeg)
}

pub(crate) fn camera_jpeg(path: &Path) -> Result<Vec<u8>, String> {
    camera_jpeg_prefix(path, usize::MAX)
}

impl RawDecoder for FujiRafDecoder {
    fn extensions(&self) -> &[&str] {
        &["raf"]
    }

    fn extract_preview(&self, path: &Path) -> Result<RawPreview, String> {
        Self::extract_with(path, |_| None)
    }
}

impl FujiRafDecoder {
    pub(super) fn extract_with(
        path: &Path,
        try_scaled: impl FnOnce(&[u8]) -> Option<image::DynamicImage>,
    ) -> Result<RawPreview, String> {
        let (header, jpeg) = read_camera_jpeg(path, usize::MAX, MAX_PREVIEW_JPEG)?;
        // Some cameras include alignment padding in the declared JPEG length.
        // Never feed padding or a missing end marker to the scaled decoder.
        let end = jpeg
            .iter()
            .rposition(|&b| b != 0 && b != 0xff)
            .map_or(0, |i| i + 1);
        let jpeg = &jpeg[..end];
        if !jpeg.ends_with(&[0xff, 0xd9]) {
            return Err("Embedded JPEG missing EOI marker".into());
        }
        let image = match try_scaled(jpeg) {
            Some(image) => image,
            None => image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
                .map_err(|e| format!("Failed to decode embedded JPEG: {}", e))?,
        };

        let metadata = RawMetadata {
            camera_model: if header.camera_model.is_empty() {
                None
            } else {
                Some(header.camera_model)
            },
            lens: None,
            shutter_speed: None,
            aperture: None,
            iso: None,
            focal_length: None,
            date_taken: None,
            film_simulation: None,
            gps: None,
            sensor_width: 0,
            sensor_height: 0,
        };

        Ok(RawPreview { image, metadata })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_raf_magic_validation() {
        let bad_data = b"NOT A RAF FILE AT ALL!!";
        assert!(parse_raf_header(bad_data).is_err());
    }

    #[test]
    fn test_raf_magic_too_short() {
        let short = b"FUJI";
        assert!(parse_raf_header(short).is_err());
    }

    #[test]
    fn test_raf_magic_accepted() {
        let mut data = b"FUJIFILMCCD-RAW 0201".to_vec();
        data.resize(120, 0);
        let result = parse_raf_header(&data);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(!err.contains("magic"), "Should pass magic check: {}", err);
    }

    #[test]
    fn camera_reads_only_declared_jpeg_or_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("camera.raf");
        let jpeg = build_minimal_jpeg();
        let mut raf = build_test_raf(&jpeg);
        raf.splice(100..100, [9; 48]);
        raf[84..88].copy_from_slice(&148u32.to_be_bytes());
        raf.extend_from_slice(&[42; 256]);
        std::fs::write(&path, raf).unwrap();
        assert_eq!(camera_jpeg(&path).unwrap(), jpeg);
        assert_eq!(camera_jpeg_prefix(&path, 4).unwrap(), &jpeg[..4]);
    }

    #[test]
    fn rejects_bad_ranges_and_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.raf");
        let mut raf = build_test_raf(&build_minimal_jpeg());
        for (start, size) in [(96u32, 4u32), (100, 11), (u32::MAX, 10), (100, u32::MAX)] {
            raf[84..88].copy_from_slice(&start.to_be_bytes());
            raf[88..92].copy_from_slice(&size.to_be_bytes());
            std::fs::write(&path, &raf).unwrap();
            assert!(camera_jpeg_prefix(&path, 2).is_err());
        }
        let mut raf = build_test_raf(&build_minimal_jpeg());
        *raf.last_mut().unwrap() = 0;
        std::fs::write(&path, &raf).unwrap();
        assert!(matches!(FujiRafDecoder.extract_preview(&path), Err(e) if e.contains("EOI")));
        raf[100] = 0;
        std::fs::write(&path, raf).unwrap();
        assert!(camera_jpeg(&path).is_err());
    }

    #[test]
    fn padded_previews_fall_back_to_rust_and_keep_separate_size_limits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("padded.raf");
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(32, 24))
            .unwrap();
        let mut raf = build_test_raf(&jpeg);
        raf.extend_from_slice(&[0, 0xff, 0]);
        raf[88..92].copy_from_slice(&(jpeg.len() as u32 + 3).to_be_bytes());
        std::fs::write(&path, &raf).unwrap();
        let preview = FujiRafDecoder::extract_with(&path, |bytes| {
            assert_eq!(bytes, jpeg);
            None
        })
        .unwrap();
        assert_eq!(preview.image, image::load_from_memory(&jpeg).unwrap());

        for length in [MAX_CAMERA_JPEG + 1, MAX_PREVIEW_JPEG + 1] {
            raf[88..92].copy_from_slice(&length.to_be_bytes());
            std::fs::write(&path, &raf).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(100 + u64::from(length))
                .unwrap();
            assert!(camera_jpeg_prefix(&path, 4).is_err());
            assert!(camera_jpeg(&path).is_err());
            assert_eq!(
                FujiRafDecoder.extract_preview(&path).is_ok(),
                length <= MAX_PREVIEW_JPEG
            );
        }
    }

    #[test]
    fn full_preview_keeps_native_pixels_and_camera_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.RAF");
        let mut jpeg = Vec::new();
        let rgb = image::RgbImage::from_pixel(1200, 900, image::Rgb([140, 50, 30]));
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&rgb)
            .unwrap();
        std::fs::write(&path, build_test_raf(&jpeg)).unwrap();
        let preview = FujiRafDecoder.extract_preview(&path).unwrap();
        assert_eq!(preview.metadata.camera_model.as_deref(), Some("GFX 100S"));
        assert_eq!(preview.image, image::load_from_memory(&jpeg).unwrap());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn thumbnail_path_scales_embedded_jpeg_without_touching_sensor_payload() {
        use crate::db_core::thumbnails;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.RaF");
        let mut jpeg = Vec::new();
        let rgb = image::RgbImage::from_fn(1600, 1200, |x, y| {
            image::Rgb([if x < 800 { 220 } else { 35 }, (y / 6) as u8, 70])
        });
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&rgb)
            .unwrap();
        let mut raf = build_test_raf(&jpeg);
        raf.extend_from_slice(&[42; 256]);
        std::fs::write(&path, &raf).unwrap();
        let scaled = FujiRafDecoder::extract_with(&path, thumbnails::scaled_jpeg).unwrap();
        assert_eq!((scaled.image.width(), scaled.image.height()), (800, 600));
        let full = super::super::decode_raw_preview(&path).unwrap();
        assert_eq!((full.image.width(), full.image.height()), (1600, 1200));
        assert_eq!(scaled.metadata.camera_model, full.metadata.camera_model);
        thumbnails::generate_raw_thumbnail(&path, dir.path(), "fast").unwrap();
        thumbnails::generate_thumbnail_from_image(&full.image, dir.path(), "ref").unwrap();
        for edge in thumbnails::THUMBNAIL_SIZES {
            let read = |id| {
                image::open(thumbnails::sized_thumbnail_path(dir.path(), id, edge))
                    .unwrap()
                    .into_rgb8()
            };
            let fast = read("fast");
            let reference = read("ref");
            assert_eq!(fast.dimensions(), (edge, edge * 3 / 4));
            assert_eq!(fast.dimensions(), reference.dimensions());
            let err: u64 = fast
                .iter()
                .zip(reference.iter())
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum();
            assert!(err < 4 * fast.len() as u64);
        }
        assert_eq!(std::fs::read(path).unwrap(), raf);
    }

    fn build_minimal_jpeg() -> Vec<u8> {
        let mut jpeg = vec![0xFF, 0xD8];
        jpeg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x02, 0x00, 0x00]);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        jpeg
    }

    fn build_test_raf(jpeg_blob: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"FUJIFILMCCD-RAW ");
        buf.extend_from_slice(b"0201");
        buf.extend_from_slice(b"GFX100S\0");
        let mut model = b"GFX 100S".to_vec();
        model.resize(32, 0);
        buf.extend_from_slice(&model);
        buf.extend_from_slice(b"0100");
        buf.resize(84, 0);
        let jpeg_offset: u32 = 100;
        buf.extend_from_slice(&jpeg_offset.to_be_bytes());
        let jpeg_len = jpeg_blob.len() as u32;
        buf.extend_from_slice(&jpeg_len.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.resize(jpeg_offset as usize, 0);
        buf.extend_from_slice(jpeg_blob);
        buf
    }

    #[test]
    #[ignore] // requires real RAF file on disk
    fn test_real_gfx_raf() {
        let path = std::env::var_os("CULL_TEST_RAF_PATH")
            .map(std::path::PathBuf::from)
            .expect("set CULL_TEST_RAF_PATH to a real RAF file");
        let preview = FujiRafDecoder.extract_preview(&path).unwrap();
        assert!(preview.image.width() > 0, "Preview width should be > 0");
        assert!(preview.image.height() > 0, "Preview height should be > 0");
        assert!(
            preview.image.width() >= 1000,
            "Preview should be at least 1000px wide, got {}",
            preview.image.width()
        );
        crate::safe_eprintln!(
            "Preview: {}x{}",
            preview.image.width(),
            preview.image.height()
        );
        crate::safe_eprintln!("Camera: {:?}", preview.metadata.camera_model);
        assert!(preview
            .metadata
            .camera_model
            .as_deref()
            .is_some_and(|model| !model.is_empty()));
    }

    #[test]
    #[ignore]
    fn test_real_gfx_raf_via_libraw() {
        let path = std::env::var_os("CULL_TEST_RAF_PATH")
            .map(std::path::PathBuf::from)
            .expect("set CULL_TEST_RAF_PATH to a real RAF file");
        let preview = super::super::decode_raw_preview(&path).unwrap();
        assert!(preview.image.width() > 0);
        crate::safe_eprintln!(
            "decode_raw_preview: {}x{}",
            preview.image.width(),
            preview.image.height()
        );
    }
}
