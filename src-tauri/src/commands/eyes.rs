use crate::AppState;
use base64::Engine;
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::io::Cursor;

#[derive(serde::Serialize)]
pub struct Inspection {
    preview: String,
    eyes: Option<[Eye; 2]>,
    note: Option<String>,
}
#[derive(serde::Serialize)]
struct Eye {
    x: f64,
    y: f64,
    openness: Option<f64>,
    sharpness: f64,
    crop: String,
    crop_width: u32,
}

// Only this projection can leave the inspection command through MCP.
#[derive(serde::Serialize)]
pub(crate) struct Measurement {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) openness: Option<f64>,
    pub(crate) sharpness: f64,
}

pub(crate) fn measure_original(
    path: &std::path::Path,
    points: Option<[Point; 2]>,
) -> Result<[Measurement; 2], String> {
    let inspection = inspect(path, points)?;
    let pair = inspection
        .eyes
        .ok_or_else(|| inspection.note.unwrap_or_else(|| "Eyes unavailable".into()))?;
    Ok(pair.map(|eye| Measurement {
        x: eye.x,
        y: eye.y,
        openness: eye.openness,
        sharpness: eye.sharpness,
    }))
}

type Point = [f64; 2];
type Landmarks = [(Point, Option<f64>); 2];

#[tauri::command]
pub async fn inspect_eyes(
    state: tauri::State<'_, AppState>,
    image_id: String,
    points: Option<[Point; 2]>,
) -> Result<Inspection, String> {
    let path = super::files::resolve_image_original_path_for_db(&state.db, &image_id)
        .map_err(|_| "Original unavailable. Reconnect its source.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || inspect(std::path::Path::new(&path), points))
        .await
        .map_err(|_| "Eye inspection interrupted".to_string())?
}

fn encode(image: &DynamicImage, format: image::ImageFormat) -> Result<Vec<u8>, String> {
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, format)
        .map_err(|_| "Could not render detail")?;
    Ok(buffer.into_inner())
}

fn inspect(path: &std::path::Path, points: Option<[Point; 2]>) -> Result<Inspection, String> {
    let mut decoder = ImageReader::open(path)
        .map_err(|_| "Original unavailable")?
        .with_guessed_format()
        .map_err(|_| "Unknown format")?
        .into_decoder()
        .map_err(|_| "Unsupported original. Try a JPEG export.")?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > 100_000_000 || w < 16 || h < 16 {
        return Err("Use a preview between 16 px and 100 MP".into());
    }
    let orientation = decoder
        .orientation()
        .map_err(|_| "Cannot read orientation")?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| "Cannot decode original")?;
    image.apply_orientation(orientation);
    let (w, h) = (image.width(), image.height());
    let small = image.thumbnail(900, 900);
    let preview_bytes = encode(
        &DynamicImage::ImageRgb8(small.to_rgb8()),
        image::ImageFormat::Jpeg,
    )?;
    let preview = base64::engine::general_purpose::STANDARD.encode(&preview_bytes);
    let mut landmarks = match points {
        Some(p) => p.map(|xy| (xy, None)),
        None => match detect(&preview_bytes, w as f64 / h as f64) {
            Ok(pair) => pair,
            Err(note) => {
                return Ok(Inspection {
                    preview,
                    eyes: None,
                    note: Some(note.into()),
                })
            }
        },
    };
    landmarks.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let [(a, _), (b, _)] = landmarks;
    let span = ((a[0] - b[0]) * w as f64).hypot((a[1] - b[1]) * h as f64);
    if !a.into_iter().chain(b).all(|n| (0.0..=1.0).contains(&n)) || span < 16. {
        return Ok(Inspection {
            preview,
            eyes: None,
            note: Some("Eyes too close or outside frame".into()),
        });
    }
    let measure = |([x, y], openness): (Point, Option<f64>)| -> Result<Eye, String> {
        let cx = (x * w as f64) as u32;
        let cy = (y * h as f64) as u32;
        let patch = |width: u32, height: u32| {
            let width = width.min(w);
            let height = height.min(h);
            image.crop_imm(
                cx.saturating_sub(width / 2).min(w - width),
                cy.saturating_sub(height / 2).min(h - height),
                width,
                height,
            )
        };
        // Normalize the eye area before comparing contrast. Display crops stay native.
        let size = (span * 0.42).max(12.) as u32;
        let normalized = patch(size, size * 2 / 3)
            .resize_exact(96, 64, image::imageops::FilterType::Triangle)
            .to_luma8();
        let sharpness = detail(&image::imageops::blur(&normalized, 0.65));
        let crop = base64::engine::general_purpose::STANDARD
            .encode(encode(&patch(320, 180), image::ImageFormat::Png)?);
        Ok(Eye {
            x,
            y,
            openness: openness.filter(|_| span * small.width() as f64 / w as f64 >= 36.),
            sharpness,
            crop,
            crop_width: w.min(320),
        })
    };
    Ok(Inspection {
        preview,
        eyes: Some([measure(landmarks[0])?, measure(landmarks[1])?]),
        note: None,
    })
}

// RMS high-frequency energy relative to local contrast. The floor keeps
// nearly uniform shadows from scoring well solely due to sensor noise.
fn detail(g: &image::GrayImage) -> f64 {
    let (w, h) = g.dimensions();
    let at = |x, y| f64::from(g.get_pixel(x, y)[0]);
    let (mut sum, mut sq, mut edges) = (0., 0., 0.);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let v = at(x, y);
            sum += v;
            sq += v * v;
            edges += (at(x + 1, y) - at(x - 1, y)).powi(2) + (at(x, y + 1) - at(x, y - 1)).powi(2);
        }
    }
    let n = f64::from((w - 2) * (h - 2));
    100. * (edges / n / (1600. + sq / n - (sum / n).powi(2))).sqrt()
}

#[cfg(not(target_os = "macos"))]
fn detect(_: &[u8], _: f64) -> Result<Landmarks, &'static str> {
    Err("Mark eyes manually on this platform")
}

#[cfg(target_os = "macos")]
fn detect(bytes: &[u8], aspect: f64) -> Result<Landmarks, &'static str> {
    use objc2::{rc::autoreleasepool, runtime::AnyObject, AnyThread};
    use objc2_foundation::{NSArray, NSData, NSDictionary};
    use objc2_vision::{
        VNDetectFaceLandmarksRequest, VNFaceLandmarkRegion2D, VNImageOption, VNImageRequestHandler,
        VNRequest,
    };
    autoreleasepool(|_| {
        let data = NSData::with_bytes(bytes);
        let options = NSDictionary::<VNImageOption, AnyObject>::new();
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &options,
        );
        // SAFETY: Vision owns each landmark buffer. Read only the reported count
        // while the retained observation and region are alive in this pool.
        unsafe {
            let request = VNDetectFaceLandmarksRequest::new();
            let base: &VNRequest = &request;
            handler
                .performRequests_error(&NSArray::from_slice(&[base]))
                .map_err(|_| "Vision unavailable")?;
            let faces = request.results().ok_or("No face found")?;
            if faces.len() != 1 {
                return Err(if faces.is_empty() {
                    "No face found"
                } else {
                    "Multiple faces"
                });
            }
            let face = faces.objectAtIndex(0);
            let bounds = face.boundingBox();
            let landmarks = face.landmarks().ok_or("No landmarks")?;
            let eye = |region: &VNFaceLandmarkRegion2D| {
                let ptr = region.normalizedPoints();
                let count = region.pointCount();
                if ptr.is_null() || count < 4 {
                    return Err("Eye outline unavailable");
                }
                let pts = std::slice::from_raw_parts(ptr, count)
                    .iter()
                    .map(|p| {
                        [
                            bounds.origin.x + p.x * bounds.size.width,
                            1. - bounds.origin.y - p.y * bounds.size.height,
                        ]
                    })
                    .collect::<Vec<_>>();
                outline(&pts, aspect)
            };
            Ok([
                eye(&*landmarks.leftEye().ok_or("Missing eye")?)?,
                eye(&*landmarks.rightEye().ok_or("Missing eye")?)?,
            ])
        }
    })
}

// Measure lid height perpendicular to the widest chord, independent of head roll.
#[cfg(any(target_os = "macos", test))]
fn outline(pts: &[Point], aspect: f64) -> Result<(Point, Option<f64>), &'static str> {
    let mut axis = [0., 0.];
    let mut width = 0.;
    let mut center = [0., 0.];
    for a in pts {
        center[0] += a[0] / pts.len() as f64;
        center[1] += a[1] / pts.len() as f64;
        for b in pts {
            let dx = (a[0] - b[0]) * aspect;
            let dy = a[1] - b[1];
            if dx.hypot(dy) > width {
                width = dx.hypot(dy);
                axis = [dx, dy];
            }
        }
    }
    if width < 0.003 {
        return Err("Eyes too small");
    }
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in pts {
        let perpendicular = (p[1] * axis[0] - p[0] * aspect * axis[1]) / (width * width);
        low = low.min(perpendicular);
        high = high.max(perpendicular);
    }
    Ok((center, Some(high - low)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_outscore_blur_and_flat_tones() {
        let sharp = image::GrayImage::from_fn(60, 40, |x, _| {
            image::Luma([if x % 10 < 5 { 180 } else { 60 }])
        });
        assert!(detail(&sharp) > detail(&image::imageops::blur(&sharp, 1.8)));
        assert_eq!(detail(&image::GrayImage::new(30, 30)), 0.);
    }
    #[test]
    fn eyelid_ratio_is_roll_invariant() {
        for angle in [0_f64, 0.44, -0.5] {
            let (s, c) = angle.sin_cos();
            let pts = [[-0.2, 0.], [0.2, 0.], [0., -0.04], [0., 0.04]]
                .map(|[x, y]| [0.5 + (c * x - s * y) / 2., 0.5 + s * x + c * y]);
            let (_, ratio) = outline(&pts, 2.).unwrap();
            assert!((ratio.unwrap() - 0.2).abs() < 0.0001);
        }
    }
    #[test]
    fn manual_markers_produce_native_crops_and_unknown_blink_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manual.png");
        image::GrayImage::new(600, 400).save(&path).unwrap();
        let result = inspect(&path, Some([[0.7, 0.5], [0.3, 0.5]])).unwrap();
        let [a, b] = result.eyes.unwrap();
        assert!(a.x < b.x && a.openness.is_none());
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(a.crop)
            .unwrap();
        assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 320);
        assert!(inspect(&path, Some([[0., 0.], [0., 0.]]))
            .unwrap()
            .eyes
            .is_none());
    }
}
