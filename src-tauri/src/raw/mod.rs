pub mod fuji;
pub mod libraw;
#[cfg(target_os = "macos")]
pub(crate) mod preview_cache;

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawMetadata {
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<String>,
    pub iso: Option<u32>,
    pub focal_length: Option<f32>,
    pub date_taken: Option<String>,
    pub film_simulation: Option<String>,
    pub gps: Option<(f64, f64)>,
    pub sensor_width: u32,
    pub sensor_height: u32,
}

pub struct RawPreview {
    pub image: image::DynamicImage,
    pub metadata: RawMetadata,
}

pub trait RawDecoder: Send + Sync {
    fn extensions(&self) -> &[&str];
    fn extract_preview(&self, path: &Path) -> Result<RawPreview, String>;
}

pub fn decode_raw_preview(path: &Path) -> Result<RawPreview, String> {
    decode_raw_preview_with(path, |_| None)
}

/// Only thumbnail writers supply a scaled decoder. If it declines, reuse the
/// same JPEG bytes before falling back to LibRaw.
pub(crate) fn decode_raw_preview_with(
    path: &Path,
    try_scaled: impl FnOnce(&[u8]) -> Option<image::DynamicImage>,
) -> Result<RawPreview, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

    if ext.eq_ignore_ascii_case("raf") {
        match fuji::FujiRafDecoder::extract_with(path, try_scaled) {
            Ok(preview) => return Ok(preview),
            Err(e) => {
                crate::safe_eprintln!("[raw] Fuji RAF parser failed, trying LibRaw: {}", e);
            }
        }
    }

    libraw::LibRawDecoder.extract_preview(path)
}
pub(crate) mod sensor;
