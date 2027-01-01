use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, Rgb, RgbImage};
use pdfium_render::prelude::*;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

const JPEG_QUALITY: u8 = 90;
pub const THUMBNAIL_SIZES: [u32; 4] = [64, 128, 256, 800];
const DOCUMENT_PREVIEW_DIMENSION: u32 = 1200;

pub fn thumbnail_dir(app_data_dir: &Path) -> PathBuf {
    let dir = app_data_dir.join("thumbnails");
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn save_jpeg(img: &image::DynamicImage, path: &Path) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("Failed to create thumbnail file: {}", e))?;
    let writer = BufWriter::new(file);
    let encoder = JpegEncoder::new_with_quality(writer, JPEG_QUALITY);
    img.write_with_encoder(encoder)
        .map_err(|e| format!("Failed to save thumbnail: {}", e))?;
    Ok(())
}

pub fn generate_thumbnail(
    source_path: &Path,
    app_data_dir: &Path,
    image_id: &str,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    if let Some(preview) = scaled_jpeg_file(source_path) {
        return write_thumbnails(preview, app_data_dir, image_id);
    }
    let img = crate::db_core::image_decode::decode_image(source_path, false)?.image;
    write_thumbnails(img, app_data_dir, image_id)
}

/// Thumbnail-only path. Import, backfill, and Develop must keep their native
/// preview dimensions and original pixels for metadata and analysis.
pub(crate) fn generate_raw_thumbnail(
    source_path: &Path,
    app_data_dir: &Path,
    image_id: &str,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    let preview = crate::raw::decode_raw_preview_with(source_path, scaled_jpeg)?;
    #[cfg(not(target_os = "macos"))]
    let preview = crate::raw::decode_raw_preview(source_path)?;
    write_thumbnails(preview.image, app_data_dir, image_id)
}

#[cfg(target_os = "macos")]
const MAX_SCALED_JPEG_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(target_os = "macos")]
fn scaled_jpeg_file(path: &Path) -> Option<DynamicImage> {
    use std::io::Read;
    let ext = path.extension()?;
    if !ext.eq_ignore_ascii_case("jpg") && !ext.eq_ignore_ascii_case("jpeg") {
        return None;
    }
    // Bound the extra compressed buffer. Larger files use the existing decoder.
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SCALED_JPEG_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SCALED_JPEG_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    scaled_jpeg(&bytes)
}

/// Decode only a cache-sized preview. Referenced-file repair passes the exact
/// verified bytes here and must never reopen the original by path.
#[cfg(target_os = "macos")]
pub(crate) fn scaled_jpeg(bytes: &[u8]) -> Option<DynamicImage> {
    extern "C" {
        fn cull_jpeg_thumbnail(
            bytes: *const u8,
            len: usize,
            edge: u32,
            output: *mut u8,
            capacity: usize,
            width: *mut u32,
            height: *mut u32,
        ) -> bool;
    }
    // ImageIO can report a truncated JPEG as complete and fill missing rows.
    // Leave partial files and containers with trailing data to the Rust decoder.
    if bytes.len() as u64 > MAX_SCALED_JPEG_BYTES
        || !bytes.starts_with(&[0xff, 0xd8])
        || !bytes.ends_with(&[0xff, 0xd9])
    {
        return None;
    }
    let edge = *THUMBNAIL_SIZES.last()?;
    let mut rgba = vec![0; edge as usize * edge as usize * 4];
    let (mut width, mut height) = (0, 0);
    // SAFETY: the native call is synchronous, borrows the input only for this
    // call and checks the output capacity before drawing into the RGBA buffer.
    let ok = unsafe {
        cull_jpeg_thumbnail(
            bytes.as_ptr(),
            bytes.len(),
            edge,
            rgba.as_mut_ptr(),
            rgba.len(),
            &mut width,
            &mut height,
        )
    };
    if !ok || width.max(height) != edge || width.min(height) == 0 {
        return None;
    }
    rgba.truncate((width * height * 4) as usize);
    let image = image::RgbaImage::from_raw(width, height, rgba)?;
    Some(DynamicImage::ImageRgb8(
        DynamicImage::ImageRgba8(image).into_rgb8(),
    ))
}

pub fn generate_thumbnail_from_image(
    img: &image::DynamicImage,
    app_data_dir: &Path,
    image_id: &str,
) -> Result<PathBuf, String> {
    write_thumbnails(img.clone(), app_data_dir, image_id)
}

fn write_thumbnails(
    mut current: DynamicImage,
    app_data_dir: &Path,
    image_id: &str,
) -> Result<PathBuf, String> {
    let thumb_dir = thumbnail_dir(app_data_dir);
    let src_max = current.width().max(current.height());
    let last_path = thumb_dir.join(format!("{}.jpg", image_id));

    for &size in THUMBNAIL_SIZES.iter().rev() {
        if size >= src_max {
            if size == 800 {
                save_jpeg(&current, &last_path)?;
            } else {
                let sized_path = thumb_dir.join(format!("{}_{}.jpg", image_id, size));
                save_jpeg(&current, &sized_path)?;
            }
            continue;
        }
        let resized = current.resize(size, size, FilterType::Lanczos3);
        if size == 800 {
            save_jpeg(&resized, &last_path)?;
        } else {
            let sized_path = thumb_dir.join(format!("{}_{}.jpg", image_id, size));
            save_jpeg(&resized, &sized_path)?;
        }
        current = resized;
    }
    Ok(last_path)
}

pub fn generate_document_thumbnail(
    source_path: &Path,
    app_data_dir: &Path,
    image_id: &str,
) -> Result<PathBuf, String> {
    let thumb_path = thumbnail_path(app_data_dir, image_id);
    if thumb_path.exists() && !is_legacy_document_placeholder(&thumb_path) {
        return Ok(thumb_path);
    }

    let preview = render_pdf_first_page_thumbnail(source_path)
        .unwrap_or_else(|_| placeholder_document_thumbnail());
    generate_thumbnail_from_image(&preview, app_data_dir, image_id)
}

/// The first PDF implementation wrote the same dark diagonal placeholder for
/// every document when the unbundled PDFium library was unavailable. Detect
/// that generated image by its pixels so existing libraries can repair it once
/// without regenerating legitimate PDF previews on every launch.
pub fn is_legacy_document_placeholder(path: &Path) -> bool {
    let Ok(existing) = image::open(path) else {
        return false;
    };
    if existing.width() != existing.height() {
        return false;
    }

    let expected = placeholder_document_thumbnail();
    let sample_size = 64;
    let existing = existing
        .resize_exact(sample_size, sample_size, FilterType::Triangle)
        .to_rgb8();
    let expected = expected
        .resize_exact(sample_size, sample_size, FilterType::Triangle)
        .to_rgb8();
    let total_difference: u64 = existing
        .pixels()
        .zip(expected.pixels())
        .flat_map(|(actual, expected)| {
            actual
                .0
                .into_iter()
                .zip(expected.0)
                .map(|(actual, expected)| actual.abs_diff(expected) as u64)
        })
        .sum();
    let channel_count = (sample_size * sample_size * 3) as u64;

    total_difference / channel_count <= 3
}

pub fn read_pdf_page_count(source_path: &Path) -> Result<u32, String> {
    #[cfg(target_os = "macos")]
    return super::pdf::metrics(source_path).map(|pages| pages.len() as u32);
    #[cfg(not(target_os = "macos"))]
    with_open_pdf(source_path, |document| Ok(document.pages().len() as u32))
}

pub fn read_pdf_title(source_path: &Path) -> Result<Option<String>, String> {
    with_open_pdf(source_path, |document| {
        Ok(document
            .metadata()
            .get(PdfDocumentMetadataTagType::Title)
            .and_then(|tag| {
                let value = tag.value().trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            }))
    })
}

pub fn read_pdf_page_texts(source_path: &Path) -> Result<Vec<(u32, Option<String>)>, String> {
    with_open_pdf(source_path, |document| {
        let mut result = Vec::with_capacity(document.pages().len() as usize);
        for (index, page) in document.pages().iter().enumerate() {
            let extracted = page
                .text()
                .map(|text| {
                    let text = text.all();
                    let text = text.trim();
                    if text.is_empty() {
                        None
                    } else {
                        Some(text.to_string())
                    }
                })
                .ok()
                .flatten();
            result.push((index as u32, extracted));
        }

        Ok(result)
    })
}

pub fn read_pdf_page_metrics(
    source_path: &Path,
) -> Result<Vec<(u32, Option<f64>, Option<f64>)>, String> {
    #[cfg(target_os = "macos")]
    return super::pdf::metrics(source_path);
    #[cfg(not(target_os = "macos"))]
    with_open_pdf(source_path, |document| {
        let mut metrics = Vec::with_capacity(document.pages().len() as usize);
        for (index, page) in document.pages().iter().enumerate() {
            // Read intrinsic page dimensions in PDF points (1/72 inch) directly;
            // rendering a raster just to learn the size both wastes work and
            // records the wrong unit.
            metrics.push((
                index as u32,
                Some(page.width().value as f64),
                Some(page.height().value as f64),
            ));
        }

        Ok(metrics)
    })
}

fn render_pdf_first_page_thumbnail(source_path: &Path) -> Result<DynamicImage, String> {
    #[cfg(target_os = "macos")]
    {
        // Cull is a macOS app. ImageIO (via sips) is available in packaged
        // builds, unlike the optional PDFium dylib, and the decoder enforces a
        // hard child-process deadline so a bad document cannot hang the app.
        return crate::db_core::image_decode::decode_pdf_preview_with_platform(
            source_path,
            DOCUMENT_PREVIEW_DIMENSION,
        );
    }

    #[cfg(not(target_os = "macos"))]
    with_open_pdf(source_path, |document| {
        let page = document
            .pages()
            .first()
            .map_err(|e| format!("No pages in PDF: {}", e))?;

        let render_config = PdfRenderConfig::new()
            .set_maximum_width(DOCUMENT_PREVIEW_DIMENSION as i32)
            .set_maximum_height(DOCUMENT_PREVIEW_DIMENSION as i32);

        let rendered = page
            .render_with_config(&render_config)
            .map_err(|e| format!("PDF render failed: {}", e))?;
        let image = rendered.as_image();
        Ok(image)
    })
}

/// Bind the PDFium native library. Resolution order:
/// 1. `CULL_PDFIUM_PATH` — an explicit `libpdfium` file, or a directory containing it.
/// 2. The current working / executable directory (`./`).
/// 3. The system library search path.
///
/// PDFium is a runtime dependency that is not bundled with the crate; this lets
/// deployments and CI point at a provisioned binary without code changes.
fn bind_pdfium() -> Result<Pdfium, String> {
    if let Some(path) = std::env::var_os("CULL_PDFIUM_PATH") {
        let path = PathBuf::from(path);
        let lib = if path.is_dir() {
            Pdfium::pdfium_platform_library_name_at_path(&path)
        } else {
            path
        };
        return Pdfium::bind_to_library(lib)
            .map(Pdfium::new)
            .map_err(|e| format!("Failed to bind PDFium from CULL_PDFIUM_PATH: {}", e));
    }

    Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path("./"))
        .or_else(|_| Pdfium::bind_to_system_library())
        .map(Pdfium::new)
        .map_err(|e| format!("Failed to bind PDFium: {}", e))
}

fn with_open_pdf<T, F>(source_path: &Path, operation: F) -> Result<T, String>
where
    F: for<'a> FnOnce(PdfDocument<'a>) -> Result<T, String>,
{
    let pdfium = bind_pdfium()?;
    let document = pdfium
        .load_pdf_from_file(source_path, None)
        .map_err(|e| format!("Failed to open PDF: {}", e))?;

    operation(document)
}

fn placeholder_document_thumbnail() -> DynamicImage {
    let placeholder = RgbImage::from_fn(
        DOCUMENT_PREVIEW_DIMENSION,
        DOCUMENT_PREVIEW_DIMENSION,
        |_x, _y| {
            if (_x + _y) % 80 < 2 {
                Rgb([22, 30, 44])
            } else {
                Rgb([16, 20, 30])
            }
        },
    );
    DynamicImage::ImageRgb8(placeholder)
}

pub fn thumbnail_path(app_data_dir: &Path, image_id: &str) -> PathBuf {
    thumbnail_dir(app_data_dir).join(format!("{}.jpg", image_id))
}

pub fn sized_thumbnail_path(app_data_dir: &Path, image_id: &str, size: u32) -> PathBuf {
    if size == 800 {
        thumbnail_path(app_data_dir, image_id)
    } else {
        thumbnail_dir(app_data_dir).join(format!("{}_{}.jpg", image_id, size))
    }
}

/// Remove every thumbnail file (base + sized variants) for a single image.
/// Best-effort: individual failures are logged and otherwise ignored, since
/// thumbnail cleanup must never fail the caller's delete operation.
pub fn remove_thumbnails_for_image(app_data_dir: &Path, image_id: &str) {
    let base = thumbnail_path(app_data_dir, image_id);
    if base.exists() {
        if let Err(e) = std::fs::remove_file(&base) {
            crate::safe_eprintln!("Failed to remove thumbnail {}: {}", base.display(), e);
        }
    }
    for &size in THUMBNAIL_SIZES.iter() {
        let sized = sized_thumbnail_path(app_data_dir, image_id, size);
        if sized.exists() {
            if let Err(e) = std::fs::remove_file(&sized) {
                crate::safe_eprintln!("Failed to remove thumbnail {}: {}", sized.display(), e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    /// A deterministic two-page US-Letter PDF (Helvetica text + `/Title`),
    /// generated by `tests/fixtures/pdf/sample_two_page.pdf`.
    fn fixture_pdf() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdf/sample_two_page.pdf")
    }

    /// PDFium is an unbundled runtime dependency. When it cannot be bound (no
    /// provisioned binary locally or in CI), skip the extraction tests rather
    /// than report a false failure. Set `CULL_PDFIUM_PATH` to exercise them.
    fn require_pdfium() -> bool {
        if bind_pdfium().is_ok() {
            return true;
        }
        eprintln!(
            "skipping PDFium fixture test: no PDFium library bound \
             (set CULL_PDFIUM_PATH to a libpdfium file or directory)"
        );
        false
    }

    #[test]
    fn read_pdf_page_count_rejects_invalid_pdf_file() {
        let file = NamedTempFile::new().unwrap();
        let path = file.path();
        std::fs::write(path, b"not a pdf").unwrap();
        assert!(read_pdf_page_count(path).is_err());
    }

    #[test]
    fn fixture_page_count_is_two() {
        if !cfg!(target_os = "macos") && !require_pdfium() {
            return;
        }
        assert_eq!(read_pdf_page_count(&fixture_pdf()).unwrap(), 2);
    }

    #[test]
    fn fixture_page_metrics_are_us_letter_points() {
        if !cfg!(target_os = "macos") && !require_pdfium() {
            return;
        }
        let metrics = read_pdf_page_metrics(&fixture_pdf()).unwrap();
        assert_eq!(metrics.len(), 2);
        for (index, (page_index, width, height)) in metrics.iter().enumerate() {
            assert_eq!(*page_index, index as u32);
            // US Letter = 612 x 792 points. Stored in points, not rendered pixels.
            assert!((width.unwrap() - 612.0).abs() < 1.0, "width {:?}", width);
            assert!((height.unwrap() - 792.0).abs() < 1.0, "height {:?}", height);
        }
    }

    #[test]
    fn fixture_title_is_extracted() {
        if !require_pdfium() {
            return;
        }
        assert_eq!(
            read_pdf_title(&fixture_pdf()).unwrap().as_deref(),
            Some("Cull Test Fixture")
        );
    }

    #[test]
    fn fixture_text_is_extracted_per_page() {
        if !require_pdfium() {
            return;
        }
        let texts = read_pdf_page_texts(&fixture_pdf()).unwrap();
        assert_eq!(texts.len(), 2);
        let page_one = texts[0].1.as_deref().unwrap_or("");
        let page_two = texts[1].1.as_deref().unwrap_or("");
        assert!(page_one.contains("page one"), "page 0 text: {:?}", page_one);
        assert!(page_two.contains("page two"), "page 1 text: {:?}", page_two);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn legacy_document_placeholder_is_detected_and_replaced_by_a_real_preview() {
        let dir = tempfile::tempdir().unwrap();
        let image_id = "legacy-pdf";
        let placeholder = placeholder_document_thumbnail();
        generate_thumbnail_from_image(&placeholder, dir.path(), image_id).unwrap();
        let path = thumbnail_path(dir.path(), image_id);

        assert!(is_legacy_document_placeholder(&path));

        generate_document_thumbnail(&fixture_pdf(), dir.path(), image_id).unwrap();
        let preview = image::open(&path).unwrap();
        assert!(preview.height() > preview.width());
        assert!(!is_legacy_document_placeholder(&path));

        let rgb = preview.to_rgb8();
        let pixel_count = u64::from(rgb.width()) * u64::from(rgb.height());
        let luminance_sum: u64 = rgb
            .pixels()
            .map(|pixel| pixel.0.into_iter().map(u64::from).sum::<u64>() / 3)
            .sum();
        assert!(luminance_sum / pixel_count > 200);
        assert!(rgb
            .pixels()
            .any(|pixel| pixel.0.iter().all(|value| *value < 64)));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod jpeg_tests {
    use super::*;
    use image::ImageEncoder;

    #[test]
    fn scaled_jpeg_and_raf_apply_all_exif_turns_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portrait.JpEg");
        let raw = dir.path().join("portrait.raf");
        let rgb = RgbImage::from_fn(843, 1237, |x, y| {
            Rgb([
                if x < 420 { 230 } else { 20 },
                if y < 610 { 180 } else { 20 },
                40,
            ])
        });
        for tag in 1..=8u8 {
            let mut bytes = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
            // Little-endian TIFF with one IFD0 Orientation tag.
            encoder
                .set_exif_metadata(vec![
                    73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, tag, 0, 0, 0, 0, 0,
                    0, 0,
                ])
                .unwrap();
            encoder.encode_image(&rgb).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let mut raf = vec![0; 256];
            raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
            raf[84..88].copy_from_slice(&256u32.to_be_bytes());
            raf[88..92].copy_from_slice(&(bytes.len() as u32).to_be_bytes());
            raf.extend(&bytes);
            std::fs::write(&raw, &raf).unwrap();

            let preview = scaled_jpeg_file(&path).expect("used ImageIO");
            assert_eq!(
                (preview.width(), preview.height()),
                if tag >= 5 { (800, 545) } else { (545, 800) },
                "tag {tag}"
            );
            assert!(scaled_jpeg(&bytes[..bytes.len() / 2]).is_none());
            assert_eq!(
                generate_thumbnail(&path, dir.path(), "fast").unwrap(),
                thumbnail_path(dir.path(), "fast")
            );
            assert_eq!(
                generate_raw_thumbnail(&raw, dir.path(), "raw").unwrap(),
                thumbnail_path(dir.path(), "raw")
            );
            write_thumbnails(
                crate::db_core::image_decode::open_oriented(&path).unwrap(),
                dir.path(),
                "reference",
            )
            .unwrap();
            for size in THUMBNAIL_SIZES {
                let read = |id| {
                    image::open(sized_thumbnail_path(dir.path(), id, size))
                        .unwrap()
                        .to_rgb8()
                };
                let reference = read("reference");
                for id in ["fast", "raw"] {
                    let candidate = read(id);
                    assert_eq!(
                        candidate.dimensions(),
                        reference.dimensions(),
                        "tag {tag}, {id}, {size}"
                    );
                    let error: u64 = candidate
                        .iter()
                        .zip(reference.iter())
                        .map(|(a, b)| u64::from(a.abs_diff(*b)))
                        .sum();
                    assert!(
                        error < 4 * candidate.len() as u64,
                        "color/orientation mismatch at {size} tag {tag} {id}"
                    );
                }
            }
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert_eq!(std::fs::read(&raw).unwrap(), raf);
        }
    }

    #[test]
    fn scaled_jpeg_defers_small_grayscale_non_jpeg_and_invalid_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.jpg");
        RgbImage::new(43, 21).save(&path).unwrap();
        assert!(scaled_jpeg_file(&path).is_none());
        generate_thumbnail(&path, dir.path(), "small").unwrap();
        for size in THUMBNAIL_SIZES {
            assert_eq!(
                image::image_dimensions(sized_thumbnail_path(dir.path(), "small", size)).unwrap(),
                (43, 21)
            );
        }

        let gray = dir.path().join("gray.JPG");
        image::GrayImage::new(1000, 100).save(&gray).unwrap();
        assert!(scaled_jpeg_file(&gray).is_none());
        let thumb = generate_thumbnail(&gray, dir.path(), "gray").unwrap();
        assert_eq!(image::image_dimensions(thumb).unwrap(), (800, 80));

        let png = dir.path().join("untouched.png");
        RgbImage::new(900, 200).save(&png).unwrap();
        assert!(scaled_jpeg_file(&png).is_none());
        assert!(scaled_jpeg(&std::fs::read(png).unwrap()).is_none());
        std::fs::write(&path, [0xff, 0xd8, 0, 0]).unwrap();
        assert!(generate_thumbnail(&path, dir.path(), "broken").is_err());
        assert!(!thumbnail_path(dir.path(), "broken").exists());
    }

    #[test]
    fn scaled_jpeg_checks_exif_color_space_without_icc() {
        for color_space in [1u16, 2, 0xffff] {
            let mut bytes = Vec::new();
            let mut encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
            // IFD0 points to an Exif IFD with a single ColorSpace tag (0xa001).
            let mut exif = vec![
                73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 0x69, 0x87, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0,
                0, 0, 1, 0, 1, 0xa0, 3, 0, 1, 0, 0, 0,
            ];
            exif.extend_from_slice(&color_space.to_le_bytes());
            exif.extend_from_slice(&[0; 6]);
            encoder.set_exif_metadata(exif).unwrap();
            encoder.encode_image(&RgbImage::new(1000, 100)).unwrap();
            assert_eq!(
                scaled_jpeg(&bytes).is_some(),
                color_space == 1,
                "EXIF {color_space}"
            );
        }
    }

    #[test]
    fn scaled_jpeg_leaves_wide_gamut_profiles_to_existing_decoder() {
        let Ok(profile) = std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc") else {
            eprintln!("Display P3 reference profile not installed, skipping");
            return;
        };
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY);
        encoder.set_icc_profile(profile).unwrap();
        encoder.encode_image(&RgbImage::new(1000, 100)).unwrap();
        assert!(scaled_jpeg(&bytes).is_none());
    }
}
