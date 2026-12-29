//! Cull's Capture One comparison renderer. Full-resolution source -> sRGB16
//! -> exposure, input/output levels, master curve, vignette -> fitted chroma
//! -> optional local adjustment. No JPEG pixels are copied into an export.
use anyhow::{bail, ensure, Context, Result};
use image::{DynamicImage, ImageBuffer, ImageEncoder};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{BufWriter, Read, Write};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}
impl Frame {
    pub fn camera(w: usize, h: usize, gfx100: bool) -> Self {
        // Original GFX100 on the tested LibRaw build: RAF CropTopLeft 7,8.
        // This is the camera's active area, not distortion correction.
        let (left, top, width, height) = match (gfx100, w, h) {
            (true, 11662, 8752) => (7, 8, 11648, 8736),
            (true, 8752, 11662) => (8, 7, 8736, 11648),
            _ => (0, 0, w, h),
        };
        Self {
            left,
            top,
            width,
            height,
        }
    }
    pub fn crop(self, trim: [f64; 4]) -> Result<Self> {
        let [l, t, r, b] = trim;
        ensure!(
            trim.iter()
                .all(|v| v.is_finite() && (0.0..=95.0).contains(v))
                && l + r <= 95.0000001
                && t + b <= 95.0000001,
            "Invalid crop"
        );
        let (x, y) = (
            (self.width as f64 * l / 100.).round() as usize,
            (self.height as f64 * t / 100.).round() as usize,
        );
        let width = (self.width as f64 * (1. - (l + r) / 100.)).round() as usize;
        let height = (self.height as f64 * (1. - (t + b) / 100.)).round() as usize;
        ensure!(
            width > 0 && height > 0 && x + width <= self.width && y + height <= self.height,
            "Empty crop"
        );
        Ok(Frame {
            left: self.left + x,
            top: self.top + y,
            width,
            height,
        })
    }
}
pub struct Sensor {
    data: rsraw::ProcessedImage<{ rsraw::BIT_DEPTH_16 }>,
    pub frame: Frame,
}
impl Sensor {
    pub fn read(path: &Path, expected: &str) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        const LIMIT: u64 = 256 * 1024 * 1024;
        let n = file.metadata()?.len();
        ensure!((128..=LIMIT).contains(&n), "RAF exceeds size limit");
        let mut bytes = Vec::with_capacity(n as usize);
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 == n
                && bytes.starts_with(b"FUJIFILMCCD-RAW ")
                && hex::encode(Sha256::digest(&bytes)) == expected,
            "Original changed. Reimport to verify."
        );
        let mut raw =
            rsraw::RawImage::open(&bytes).map_err(|e| anyhow::anyhow!("Cannot open RAF: {e}"))?;
        let is_gfx = raw
            .model()
            .trim()
            .replace(' ', "")
            .eq_ignore_ascii_case("GFX100");
        ensure!(
            (1..=150_000_000).contains(&(u64::from(raw.width()) * u64::from(raw.height()))),
            "Unexpected sensor dimensions"
        );
        raw.set_use_camera_wb(true);
        raw.unpack()
            .map_err(|e| anyhow::anyhow!("Cannot unpack RAF: {e}"))?;
        // LibRaw's default transfer isn't the sRGB transfer. Set both primaries and transfer.
        let p = &mut raw.as_mut().params;
        p.output_color = 1;
        p.gamm[0] = 1. / 2.4;
        p.gamm[1] = 12.92;
        let data = raw
            .process::<{ rsraw::BIT_DEPTH_16 }>()
            .map_err(|e| anyhow::anyhow!("Cannot develop RAF: {e}"))?;
        let (w, h) = (data.width() as usize, data.height() as usize);
        ensure!(
            w > 0
                && h > 0
                && w <= 30000
                && h <= 30000
                && w * h <= 150_000_000
                && data.colors() == 3
                && data.bits() == 16
                && data.data_size() == w * h * 6,
            "Expected RGB16 sensor render"
        );
        Ok(Self {
            data,
            frame: Frame::camera(w, h, is_gfx),
        })
    }
    pub fn preview(&self) -> Result<Vec<u8>> {
        let f = self.frame;
        let scale = (f.width.max(f.height) as f64 / 1600.).max(1.);
        let w = (f.width as f64 / scale).round().max(1.) as usize;
        let h = (f.height as f64 / scale).round().max(1.) as usize;
        // The small comparison uses the identical 16-bit base as the master.
        let mut buf = vec![0u8; w * h * 3];
        let stride = self.data.width() as usize;
        for y in 0..h {
            let y0 = f.top + y * f.height / h;
            let y1 = f.top + (y + 1) * f.height / h;
            for x in 0..w {
                let x0 = f.left + x * f.width / w;
                let x1 = f.left + (x + 1) * f.width / w;
                let mut s = [0u64; 3];
                for yy in y0..y1 {
                    for pix in
                        self.data[(yy * stride + x0) * 3..(yy * stride + x1) * 3].chunks_exact(3)
                    {
                        s[0] += pix[0] as u64;
                        s[1] += pix[1] as u64;
                        s[2] += pix[2] as u64;
                    }
                }
                let denom = ((y1 - y0) * (x1 - x0)) as u64 * 257;
                for c in 0..3 {
                    buf[3 * (y * w + x) + c] = ((s[c] + denom / 2) / denom) as u8;
                }
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(f.width as u32).to_le_bytes());
        out.extend_from_slice(&(f.height as u32).to_le_bytes());
        image::codecs::png::PngEncoder::new(&mut out).write_image(
            &buf,
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgb8,
        )?;
        Ok(out)
    }
    pub fn finish(&self, recipe: &Recipe, local: Option<&LocalLayer>) -> Result<DynamicImage> {
        render(
            &self.data,
            self.data.width() as usize,
            self.frame,
            recipe,
            local,
        )
    }
}

#[derive(Clone, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Color {
    version: u8,
    red: [f32; 6],
    blue: [f32; 6],
    mix: u8,
}
impl Color {
    fn apply(&self, [r, g, b]: [f32; 3]) -> [f32; 3] {
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let k = self.mix as f32 * 0.01 * (14. * y).clamp(0., 1.) * (14. * (1. - y)).clamp(0., 1.);
        let d = |c: &[f32; 6]| {
            k * (c[0] * y
                + c[1] * (4. * y * (1. - y))
                + 4. * ((r - g) * (c[2] + c[3] * y) + (b - g) * (c[4] + c[5] * y)))
                .clamp(-0.09, 0.09)
        };
        let (dr, db) = (d(&self.red), d(&self.blue));
        let dg = -0.2126 * dr - 0.0722 * db;
        [r + dg + dr, g + dg, b + dg + db]
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Adjust {
    basic: [f64; 10],
    levels: [[f64; 5]; 4],
    points: [Option<Vec<[u8; 2]>>; 5],
    #[serde(default)]
    vignette: f32,
    #[serde(default)]
    circular: bool,
}
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct LocalRecipe {
    pub source: String,
    pub amounts: [f32; 4],
    #[serde(default, rename = "protectLips")]
    pub protect_lips: bool,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recipe {
    pub crop: [f64; 4],
    adjust: Adjust,
    curves: [[u8; 5]; 4],
    turns: u8,
    angle: f64,
    amount: u8,
    look: String,
    film: String,
    mask: Option<[f32; 3]>,
    lut: String,
    label: String,
    capture_base: String,
    pub capture_reference_id: Option<String>,
    capture_color: Option<Color>,
    pub capture_retouch: Option<LocalRecipe>,
}
impl Recipe {
    pub fn read(value: &str) -> Result<Self> {
        ensure!(value.len() <= 32768, "Recipe too large");
        let r: Self = serde_json::from_str(value)
            .context("Unsupported draft. Open and review it before export.")?;
        let a = &r.adjust;
        ensure!(
            r.capture_base == "srgb16-v1"
                && r.turns == 0
                && r.angle == 0.
                && r.look == "off"
                && r.film == "off"
                && r.mask.is_none()
                && r.lut.is_empty()
                && r.label.is_empty()
                && r.amount == 100
                && r.curves == [[0, 64, 128, 192, 255]; 4]
                && !a.circular
                && a.basic[0] == 5500.
                && a.basic[1] == 0.
                && a.basic[2].is_finite()
                && a.basic[2].abs() <= 4.
                && a.basic[3..] == [0.; 7]
                && a.vignette.is_finite()
                && a.vignette.abs() <= 4.
                && a.levels[1..] == [[0., 0., 255., 0., 255.]; 3]
                && a.points[1..].iter().all(Option::is_none),
            "This draft includes edits unsupported by Session export"
        );
        let [lo, mid, hi, black, white] = a.levels[0];
        ensure!(
            a.levels[0]
                .iter()
                .all(|x| (0.0..=255.).contains(x) && x.fract() == 0.)
                && mid == 0.
                && lo < hi
                && black <= white,
            "Invalid master levels"
        );
        if let Some(p) = &a.points[0] {
            ensure!(
                (2..=32).contains(&p.len())
                    && p[0][0] == 0
                    && p.last().unwrap()[0] == 255
                    && p.windows(2).all(|s| s[0][0] < s[1][0]),
                "Invalid tone curve"
            );
        }
        if let Some(c) = &r.capture_color {
            ensure!(
                c.version == 1
                    && c.mix <= 100
                    && r.capture_reference_id.is_some()
                    && c.red
                        .iter()
                        .chain(&c.blue)
                        .all(|t| t.is_finite() && t.abs() <= 0.6),
                "Invalid color correction"
            );
        }
        if let Some(lt) = &r.capture_retouch {
            ensure!(
                lt.source.len() == 64
                    && lt.source.bytes().all(|b| b.is_ascii_hexdigit())
                    && lt.amounts.iter().all(|v| (0.0..=100.0).contains(v)),
                "Invalid retouch"
            );
        }
        Frame::camera(11648, 8736, false).crop(r.crop)?;
        Ok(r)
    }
}
fn interpolate(points: &[[u8; 2]], x: f64) -> f64 {
    let i = points
        .windows(2)
        .position(|w| w[1][0] as f64 >= x)
        .unwrap_or(points.len() - 2);
    let [a, y] = points[i].map(f64::from);
    let [b, z] = points[i + 1].map(f64::from);
    let t = (x - a) / (b - a);
    let slope = |j: usize| {
        (points[j + 1][1] as f64 - points[j][1] as f64) / (points[j + 1][0] - points[j][0]) as f64
    };
    let tangent = |j: usize| {
        if j == 0 || j == points.len() - 1 {
            return slope(j.saturating_sub(1));
        }
        let (u, v) = (slope(j - 1), slope(j));
        if u * v <= 0. {
            0.
        } else {
            2. * u * v / (u + v)
        }
    };
    y + (z - y) * t * t * (3. - 2. * t)
        + (b - a) * t * (1. - t) * ((1. - t) * tangent(i) - t * tangent(i + 1))
}
fn linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
fn srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}
fn tone(a: &Adjust) -> Vec<f32> {
    let [lo, _, hi, black, white] = a.levels[0];
    let gain = a.basic[2].exp2();
    (0..=65535)
        .map(|v| {
            let e = srgb(linear(v as f64 / 65535.) * gain);
            let x = black + (white - black) * ((e * 255. - lo) / (hi - lo)).clamp(0., 1.);
            let val = a.points[0].as_ref().map(|p| interpolate(p, x)).unwrap_or(x);
            (val / 255.).clamp(0., 1.) as f32
        })
        .collect()
}

// Apply only validated local data. An unavailable mask must fail the export.
pub trait Layer: Sync {
    fn paint(&self, crop: Frame, dst: &mut [u16]);
}
type LocalLayer = dyn Layer;

fn render(
    src: &[u16],
    stride: usize,
    active: Frame,
    r: &Recipe,
    local: Option<&LocalLayer>,
) -> Result<DynamicImage> {
    let f = active.crop(r.crop)?;
    ensure!(
        stride >= active.left + active.width
            && src.len() >= 3 * stride * (active.top + active.height)
            && f.width * f.height <= 150_000_000,
        "Unexpected raw raster"
    );
    ensure!(
        r.capture_retouch.is_some() == local.is_some(),
        "Retouch unavailable. Reopen this frame."
    );
    let t = tone(&r.adjust);
    let mut dst = Vec::<u16>::new();
    dst.try_reserve_exact(f.width * f.height * 3)?;
    dst.resize(f.width * f.height * 3, 0);
    let dx = (f.width - 1).max(1) as f32;
    let dy = (f.height - 1).max(1) as f32;
    let vignette = r.adjust.vignette;
    let gains: Vec<_> = (0..=8192)
        .map(|i| {
            let ev = vignette * (i as f32 / 8192.).powi(2);
            ((ev / 2.4).exp2(), ev.exp2())
        })
        .collect();
    let xs: Vec<_> = (0..f.width)
        .map(|x| 4096. * (2. * x as f32 / dx - 1.).powi(2))
        .collect();
    let job = |start: usize, part: &mut [u16]| {
        for (row, line) in part.chunks_exact_mut(f.width * 3).enumerate() {
            let y = start + row;
            let source_offset = ((y + f.top) * stride + f.left) * 3;
            let src = &src[source_offset..source_offset + line.len()];
            let yy = 4096. * (2. * y as f32 / dy - 1.).powi(2);
            for (x, (s, p)) in src
                .chunks_exact(3)
                .zip(line.chunks_exact_mut(3))
                .enumerate()
            {
                let mut rgb = [t[s[0] as usize], t[s[1] as usize], t[s[2] as usize]];
                if vignette != 0. {
                    let pos = (xs[x] + yy).clamp(0., 8192.);
                    let j = (pos as usize).min(8191);
                    let k = pos - j as f32;
                    let a = gains[j];
                    let b = gains[j + 1];
                    let hi = a.0 + k * (b.0 - a.0);
                    let lo = a.1 + k * (b.1 - a.1);
                    for v in &mut rgb {
                        let h = (*v + 0.055) * hi - 0.055;
                        *v = if *v > 0.04045 && h > 0.04045 {
                            h
                        } else if *v <= 0.04045 && *v * lo <= 0.04045 {
                            *v * lo
                        } else {
                            srgb(linear(*v as f64) * lo as f64) as f32
                        };
                        *v = v.clamp(0., 1.);
                    }
                }
                if let Some(c) = &r.capture_color {
                    rgb = c.apply(rgb).map(|v| v.clamp(0., 1.));
                }
                for c in 0..3 {
                    p[c] = (rgb[c].clamp(0., 1.) * 65535. + 0.5) as u16
                }
            }
        }
    };
    let rows = f.height.div_ceil(3);
    std::thread::scope(|s| {
        for (index, part) in dst.chunks_mut(rows * f.width * 3).enumerate() {
            let job = &job;
            s.spawn(move || job(index * rows, part));
        }
    });
    if let Some(layer) = local {
        layer.paint(
            Frame {
                left: f.left - active.left,
                top: f.top - active.top,
                ..f
            },
            &mut dst,
        );
    }
    let image = ImageBuffer::from_raw(f.width as u32, f.height as u32, dst)
        .context("Invalid master size")?;
    Ok(DynamicImage::ImageRgb16(image))
}

pub fn encode(
    file: &mut std::fs::File,
    image: &DynamicImage,
    format: &str,
    quality: u8,
    icc: &[u8],
) -> Result<()> {
    ensure!(image.as_rgb16().is_some(), "Need RGB16 original");
    ensure!(
        icc.len() >= 128 && icc.get(36..40) == Some(b"acsp") && icc.get(16..20) == Some(b"RGB "),
        "Missing sRGB profile"
    );
    let mut writer = BufWriter::with_capacity(256 * 1024, file);
    let (w, h) = (image.width(), image.height());
    match format {
        "tif" => {
            let mut tiff = image::codecs::tiff::TiffEncoder::new(&mut writer);
            tiff.set_icc_profile(icc.to_owned())?;
            tiff.write_image(image.as_bytes(), w, h, image::ExtendedColorType::Rgb16)?;
        }
        "jpg" if (70..=100).contains(&quality) => {
            let mut jpeg = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut writer, quality);
            jpeg.set_icc_profile(icc.to_owned())?;
            jpeg.write_image(
                image.to_rgb8().as_raw(),
                w,
                h,
                image::ExtendedColorType::Rgb8,
            )?;
        }
        _ => bail!("Unsupported format or quality"),
    }
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn draft() -> serde_json::Value {
        let levels = vec![[0, 0, 255, 0, 255]; 4];
        let curves = vec![[0, 64, 128, 192, 255]; 4];
        json!({"captureBase":"srgb16-v1","crop":[0,0,0,0],"curves":curves,"adjust":{"levels":levels,"points":[null,null,null,null,null],
            "basic":[5500,0,0,0,0,0,0,0,0,0]},"look":"off","film":"off","mask":null,"turns":0,"angle":0,"amount":100,"label":"","lut":""})
    }
    #[test]
    fn exact_ramp_and_crop() {
        let v = (0..=65535u16).flat_map(|x| [x, x, x]).collect::<Vec<_>>();
        let mut j = draft();
        let f = Frame::camera(1024, 64, false);
        let r = Recipe::read(&j.to_string()).unwrap();
        let out = render(&v, 1024, f, &r, None).unwrap();
        assert_eq!(&v, out.as_rgb16().unwrap().as_raw());
        j["crop"] = json!([25, 25, 25, 25]);
        let out = render(&v, 1024, f, &Recipe::read(&j.to_string()).unwrap(), None).unwrap();
        assert_eq!((out.width(), out.height()), (512, 32));
        assert_eq!(out.as_rgb16().unwrap().get_pixel(0, 0).0, [16640; 3]);
        assert_eq!(
            Frame::camera(11662, 8752, true),
            Frame {
                left: 7,
                top: 8,
                width: 11648,
                height: 8736
            }
        );
        assert_eq!(Frame::camera(11662, 8752, false).width, 11662);
    }
    #[test]
    fn rejects_dropped_edits_and_missing_mask() {
        for (key, bad) in [
            ("turns", json!(1)),
            ("film", json!("mono")),
            ("extra", json!(true)),
            ("crop", json!([-1, 1, 1, 1])),
            (
                "captureColor",
                json!({"version":1,"red":[1,0,0,0,0,0],"blue":[0,0,0,0,0,0],"mix":100}),
            ),
            ("captureBase", json!("old")),
        ] {
            let mut j = draft();
            j[key] = bad;
            assert!(Recipe::read(&j.to_string()).is_err(), "{key}");
        }
        let mut j = draft();
        j["captureRetouch"] = json!({"source":"a".repeat(64),"amounts":[10,0,0,0]});
        let r = Recipe::read(&j.to_string()).unwrap();
        assert!(render(&[0; 12], 2, Frame::camera(2, 2, false), &r, None).is_err());
    }
    #[test]
    fn chroma_preserves_luma() {
        let c = Color {
            version: 1,
            mix: 100,
            red: [0., 0.04, 0., 0., 0., 0.],
            blue: [0., -0.02, 0., 0., 0., 0.],
        };
        let [r, g, b] = c.apply([0.5; 3]);
        assert!((r - g - 0.04).abs() < 1e-5 && (b - g + 0.02).abs() < 1e-5);
        assert!((r * 0.2126 + g * 0.7152 + b * 0.0722 - 0.5).abs() < 1e-6);
        for z in [0., 1.] {
            assert_eq!(c.apply([z; 3]), [z; 3]);
        }
    }
    // The compressed deliverable must come from the same full-resolution
    // pixels as its lossless companion, even on high-ISO material. Validate
    // the whole byte stream, independently of lossy decoded error thresholds.
    #[test]
    #[ignore = "local TIFF and JPEG copies exported through the Session dialog"]
    fn capture_export_pair() {
        let path = std::env::var("CULL_TEST_TIFF").expect("path to the exported TIFF");
        let jpg = std::env::var("CULL_TEST_JPEG").expect("path to the companion JPEG");
        let quality = std::env::var("CULL_TEST_QUALITY")
            .unwrap()
            .parse::<u8>()
            .unwrap();
        let profile = std::fs::read("/System/Library/ColorSync/Profiles/sRGB Profile.icc").unwrap();
        let mut reader = image::ImageReader::open(path)
            .unwrap()
            .with_guessed_format()
            .unwrap();
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(2 * 1024 * 1024 * 1024);
        reader.limits(limits);
        let source = reader.decode().unwrap();
        assert!(source.as_rgb16().is_some());
        let mut check = tempfile::tempfile().unwrap();
        encode(&mut check, &source, "jpg", quality, &profile).unwrap();
        use std::io::Seek;
        check.rewind().unwrap();
        fn digest(mut f: std::fs::File) -> Vec<u8> {
            let mut sha = Sha256::new();
            let mut chunk = [0; 65536];
            loop {
                let read = f.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                sha.update(&chunk[..read]);
            }
            sha.finalize().to_vec()
        }
        assert_eq!(digest(check), digest(std::fs::File::open(jpg).unwrap()));
    }
    #[test]
    fn encoded_depth_and_profile() {
        use image::ImageDecoder;
        let mut profile = vec![0u8; 132];
        profile[36..40].copy_from_slice(b"acsp");
        profile[16..20].copy_from_slice(b"RGB ");
        let v = (0..=65535u16).flat_map(|x| [x, x, x]).collect::<Vec<_>>();
        let im = DynamicImage::ImageRgb16(ImageBuffer::from_raw(1024, 64, v).unwrap());
        for (fmt, typ) in [
            ("tif", image::ColorType::Rgb16),
            ("jpg", image::ColorType::Rgb8),
        ] {
            let mut file = tempfile::NamedTempFile::new().unwrap();
            encode(file.as_file_mut(), &im, fmt, 95, &profile).unwrap();
            let mut dec = image::ImageReader::open(file.path())
                .unwrap()
                .with_guessed_format()
                .unwrap()
                .into_decoder()
                .unwrap();
            assert_eq!(dec.dimensions(), (1024, 64));
            assert_eq!(dec.color_type(), typ);
            assert_eq!(dec.icc_profile().unwrap().as_ref(), Some(&profile));
            if fmt == "tif" {
                assert_eq!(
                    image::ImageReader::open(file.path())
                        .unwrap()
                        .with_guessed_format()
                        .unwrap()
                        .decode()
                        .unwrap()
                        .as_bytes(),
                    im.as_bytes()
                );
            }
        }
        assert!(encode(
            tempfile::NamedTempFile::new().unwrap().as_file_mut(),
            &DynamicImage::new_rgb8(2, 2),
            "tif",
            95,
            &profile
        )
        .is_err());
    }
}
