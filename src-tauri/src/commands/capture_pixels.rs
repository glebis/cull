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
    fn detail_area(self, area: [u32; 4]) -> Result<Self> {
        let [x, y, w, h] = area.map(|v| v as usize);
        ensure!(
            w > 0
                && h > 0
                && w <= 2048
                && h <= 2048
                && w * h <= 1_600_000
                && x <= self.width.saturating_sub(w)
                && y <= self.height.saturating_sub(h)
                && w <= self.width
                && h <= self.height,
            "Invalid detail window"
        );
        Ok(Frame {
            left: self.left + x,
            top: self.top + y,
            width: w,
            height: h,
        })
    }
    fn with_context(self, roi: Frame, full: bool) -> Result<Self> {
        ensure!(
            roi.left >= self.left
                && roi.top >= self.top
                && roi.left + roi.width <= self.left + self.width
                && roi.top + roi.height <= self.top + self.height,
            "Detail falls outside the current crop"
        );
        // Skin estimates illumination across the entire edited frame.
        // Teeth only consult unpainted neighbors within three pixels.
        if full {
            return Ok(self);
        }
        let left = roi.left.saturating_sub(3).max(self.left);
        let top = roi.top.saturating_sub(3).max(self.top);
        Ok(Frame {
            left,
            top,
            width: (roi.left + roi.width + 3).min(self.left + self.width) - left,
            height: (roi.top + roi.height + 3).min(self.top + self.height) - top,
        })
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
    protected: bool,
}
impl Sensor {
    #[cfg(test)]
    pub fn read(path: &Path, expected: &str) -> Result<Self> {
        Self::read_for(path, expected, false)
    }
    pub fn read_for(path: &Path, expected: &str, protected: bool) -> Result<Self> {
        let bytes = Self::read_raf(path)?;
        ensure!(
            hex::encode(Sha256::digest(&bytes)) == expected,
            "Original changed. Reimport to verify."
        );
        Self::decode(&bytes, protected, true)
    }
    // Develop resolves its own catalog original. Preserve its untrimmed
    // LibRaw coordinates, even if a Session would use the camera active area.
    pub(super) fn develop(path: &Path) -> Result<Self> {
        Self::decode(&Self::read_raf(path)?, true, false)
    }
    fn read_raf(path: &Path) -> Result<Vec<u8>> {
        let file = std::fs::File::open(path)?;
        const LIMIT: u64 = 256 * 1024 * 1024;
        let n = file.metadata()?.len();
        ensure!((128..=LIMIT).contains(&n), "RAF exceeds size limit");
        let mut bytes = Vec::with_capacity(n as usize);
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 == n && bytes.starts_with(b"FUJIFILMCCD-RAW "),
            "Invalid or changed RAF"
        );
        Ok(bytes)
    }
    fn decode(bytes: &[u8], protected: bool, trim_active: bool) -> Result<Self> {
        let mut raw =
            rsraw::RawImage::open(bytes).map_err(|e| anyhow::anyhow!("Cannot open RAF: {e}"))?;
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
        // The default LibRaw output normalizes the brightest percentile to
        // white, losing texture before an exposure slider can reduce it.
        // Keep v1 byte-for-byte available for previously approved drafts.
        if protected {
            p.no_auto_bright = 1;
        }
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
            frame: Frame::camera(w, h, trim_active && is_gfx),
            protected,
        })
    }
    pub fn preview(&self) -> Result<Vec<u8>> {
        self.preview_at(1600)
    }
    pub(super) fn develop_preview(&self) -> Result<Vec<u8>> {
        self.preview_at(2048)
    }
    fn preview_at(&self, edge: usize) -> Result<Vec<u8>> {
        let f = self.frame;
        let scale = (f.width.max(f.height) as f64 / edge as f64).max(1.);
        let w = (f.width as f64 / scale).round().max(1.) as usize;
        let h = (f.height as f64 / scale).round().max(1.) as usize;
        // The small comparison uses the identical 16-bit base as the master.
        let mut buf = Vec::with_capacity(w * h * if self.protected { 6 } else { 3 });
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
                let n = ((y1 - y0) * (x1 - x0)) as u64;
                for value in s {
                    if self.protected {
                        buf.extend_from_slice(&(((value + n / 2) / n) as u16).to_le_bytes());
                    } else {
                        let denom = n * 257;
                        buf.push(((value + denom / 2) / denom) as u8);
                    }
                }
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(f.width as u32).to_le_bytes());
        out.extend_from_slice(&(f.height as u32).to_le_bytes());
        if self.protected {
            // Same high precision source and normalization for all exposures.
            // Only the display copy is eventually quantized to 8 bits in JS.
            out.extend_from_slice(b"HLD2");
            out.extend_from_slice(&(w as u32).to_le_bytes());
            out.extend_from_slice(&(h as u32).to_le_bytes());
            out.extend_from_slice(&reference_gain(&self.data, stride, f).to_le_bytes());
            out.append(&mut buf);
            return Ok(out);
        }
        image::codecs::png::PngEncoder::new(&mut out).write_image(
            &buf,
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgb8,
        )?;
        Ok(out)
    }
    // Grade the standalone, untrimmed sensor in the same order used by its
    // high-precision preview. Never let a painted stroke affect scene gain.
    #[cfg(target_os = "macos")]
    pub(super) fn develop_master(
        self,
        ev: f64,
        local: Option<&super::retouch::Retouch>,
    ) -> Result<(Vec<u16>, u32, u32)> {
        let f = self.frame;
        ensure!(
            self.protected
                && f.left == 0
                && f.top == 0
                && self.data.len() == f.width * f.height * 3
                && self.data.width() as usize == f.width
                && ev.is_finite()
                && ev.abs() <= 4.,
            "Unexpected LibRaw source or exposure"
        );
        let gain = reference_gain(&self.data, f.width, f) * ev.exp2();
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(self.data.len())?;
        pixels.extend_from_slice(&self.data);
        drop(self);
        if let Some(work) = local {
            work.apply(&mut pixels, f.width, f.height, 3)?;
        }
        let lut: Vec<u16> = (0..=65535)
            .map(|p| (shoulder(srgb(linear(p as f64 / 65535.) * gain)) * 65535.).round() as u16)
            .collect();
        for p in &mut pixels {
            *p = lut[*p as usize];
        }
        Ok((pixels, f.width as u32, f.height as u32))
    }
    // The box is in integer active-area coordinates. Keep it entirely in
    // both the RAF and the edited crop, and cap the response at 10 MiB.
    pub(super) fn detail(
        &self,
        recipe: &Recipe,
        local: Option<&LocalLayer>,
        area: [u32; 4],
    ) -> Result<Vec<u8>> {
        ensure!(
            recipe.protected() == self.protected,
            "Changed RAW rendering"
        );
        let active = self.frame;
        let roi = active.detail_area(area)?;
        let stride = self.data.width() as usize;
        let rendered = render_window(&self.data, stride, active, recipe, local, Some(roi))?;
        let pair = rendered
            .as_rgb16()
            .context("Expected RGB16 master detail")?;
        let gain = self
            .protected
            .then(|| reference_gain(&self.data, stride, active));
        let base: Vec<u8> = (0..=65535)
            .map(|p| {
                let v = p as f64 / 65535.;
                let s = gain.map(|g| shoulder(srgb(linear(v) * g))).unwrap_or(v);
                (s * 255.).round().clamp(0., 255.) as u8
            })
            .collect();
        let size = roi.width * roi.height * 3;
        let mut bytes = Vec::with_capacity(20 + size * 2);
        bytes.extend_from_slice(b"CDT1");
        for n in area {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        for y in roi.top..roi.top + roi.height {
            let at = (y * stride + roi.left) * 3;
            bytes.extend(
                self.data[at..at + roi.width * 3]
                    .iter()
                    .map(|&v| base[v as usize]),
            );
        }
        // Only quantize the sRGB view after the full 16-bit render.
        bytes.extend(
            pair.as_raw()
                .iter()
                .map(|&v| ((v as u32 + 128) / 257) as u8),
        );
        Ok(bytes)
    }
    pub fn finish(&self, recipe: &Recipe, local: Option<&LocalLayer>) -> Result<DynamicImage> {
        ensure!(
            recipe.protected() == self.protected,
            "Reopen the RAF to change highlight processing"
        );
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
    // Cull-only control. Pre-texture recipes render exactly as saved.
    #[serde(default, rename = "enamelDetail")]
    pub enamel_detail: f32,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) cuts: Vec<super::retouch::Stroke>,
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
    #[serde(default)]
    capture_brush_guard: bool,
    pub capture_retouch: Option<LocalRecipe>,
    pub(super) retouch: Option<super::retouch::Retouch>,
}
impl Recipe {
    pub fn protected(&self) -> bool {
        self.capture_base == "srgb16-highlight-v2"
    }
    pub fn read(value: &str) -> Result<Self> {
        ensure!(value.len() <= 196608, "Recipe too large");
        let r: Self = serde_json::from_str(value)
            .context("Unsupported draft. Open and review it before export.")?;
        let a = &r.adjust;
        ensure!(
            (r.capture_base == "srgb16-v1" || r.protected())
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
        ensure!(
            !r.capture_brush_guard
                || r.retouch
                    .as_ref()
                    .is_some_and(|manual| manual.has_strokes()),
            "No exposure strokes to protect"
        );
        if let Some(ref manual) = r.retouch {
            manual.validate()?;
        }
        if let Some(lt) = &r.capture_retouch {
            super::retouch::check_strokes(&lt.cuts)?;
            ensure!(
                lt.source.len() == 64
                    && lt.source.bytes().all(|b| b.is_ascii_hexdigit())
                    && (0.0..=100.0).contains(&lt.enamel_detail)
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
// A single scene gain, independent of crop and retouch. Sample an odd stride
// across the active frame and use the largest R/G/B 99th percentile as the
// reference white. Never amplify more than four stops on a very dark frame.
fn reference_gain(src: &[u16], stride: usize, f: Frame) -> f64 {
    let mut bins = vec![[0u32; 3]; 4096];
    let mut n = 0usize;
    for y in (f.top..f.top + f.height).step_by(9) {
        let row = (y * stride + f.left) * 3;
        for x in (0..f.width).step_by(9) {
            for c in 0..3 {
                bins[src[row + x * 3 + c] as usize >> 4][c] += 1;
            }
            n += 1;
        }
    }
    let mut top = [0; 3];
    for (i, bin) in bins.iter().enumerate().rev() {
        for c in 0..3 {
            top[c] += bin[c] as usize;
        }
        if top.iter().any(|count| *count > n / 100) {
            return 1. / linear(((i + 1) as f64) / 4096.).max(1. / 16.);
        }
    }
    1.
}

fn shoulder(v: f64) -> f64 {
    const KNEE: f64 = 0.82;
    if v <= KNEE {
        v
    } else {
        1. - (1. - KNEE) * ((KNEE - v) / (1. - KNEE)).exp()
    }
}

fn tone(a: &Adjust, normalization: Option<f64>) -> Vec<f32> {
    let [lo, _, hi, black, white] = a.levels[0];
    let gain = a.basic[2].exp2() * normalization.unwrap_or(1.);
    (0..=65535)
        .map(|v| {
            let e = srgb(linear(v as f64 / 65535.) * gain);
            let e = if normalization.is_some() {
                shoulder(e)
            } else {
                e
            };
            let x = black + (white - black) * ((e * 255. - lo) / (hi - lo)).clamp(0., 1.);
            let val = a.points[0].as_ref().map(|p| interpolate(p, x)).unwrap_or(x);
            (val / 255.).clamp(0., 1.) as f32
        })
        .collect()
}

// Only a manual stroke or Heal can change the input to the skin field.
// Accumulate the exact 16-bit change per cell while grading, so skin uses
// the original lighting. No second 102MP master or second full grade.
pub(super) const FIELD_EDGE: usize = 64;
pub(super) struct FieldBias {
    delta: Vec<[i64; 3]>,
    cols: usize,
    rows: usize,
}
impl FieldBias {
    pub(super) fn new(w: usize, h: usize) -> Self {
        let (cols, rows) = (w.div_ceil(FIELD_EDGE), h.div_ceil(FIELD_EDGE));
        Self {
            delta: vec![[0; 3]; cols * rows],
            cols,
            rows,
        }
    }
    pub(super) fn record(&mut self, f: Frame, x: usize, y: usize, old: [u16; 3], new: [u16; 3]) {
        // Inverse of [floor(i*w/n), floor((i+1)*w/n)), incl. partial cells.
        let i = ((x + 1) * self.cols - 1) / f.width;
        let j = ((y + 1) * self.rows - 1) / f.height;
        for (c, total) in self.delta[j * self.cols + i].iter_mut().enumerate() {
            *total += i64::from(old[c]) - i64::from(new[c]);
        }
    }
    pub(super) fn at(&self, index: usize) -> [i64; 3] {
        self.delta[index]
    }
}
// Apply only validated local data. An unavailable mask must fail the export.
pub(super) trait Layer: Sync {
    fn paint(
        &self,
        crop: Frame,
        dst: &mut [u16],
        bias: &[FieldBias],
        light: &dyn Fn(usize, usize) -> f32,
    );
}
type LocalLayer = dyn Layer;

fn render(
    src: &[u16],
    stride: usize,
    active: Frame,
    r: &Recipe,
    local: Option<&LocalLayer>,
) -> Result<DynamicImage> {
    render_window(src, stride, active, r, local, None)
}

fn render_window(
    src: &[u16],
    stride: usize,
    active: Frame,
    r: &Recipe,
    local: Option<&LocalLayer>,
    detail: Option<Frame>,
) -> Result<DynamicImage> {
    let full = active.crop(r.crop)?;
    let skin = r
        .capture_retouch
        .as_ref()
        .is_some_and(|e| !e.disabled && e.amounts[2] > 0. && e.amounts[3] > 0.);
    let f = match detail {
        Some(rect) => full.with_context(rect, skin)?,
        None => full,
    };
    // Vignette and the illumination field belong to the full crop.
    let x0 = f.left - full.left;
    let y0 = f.top - full.top;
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
    let t = tone(
        &r.adjust,
        r.protected().then(|| reference_gain(src, stride, active)),
    );
    // Sample Healing donors before cropping. A donor may be outside the
    // output bounds, and a change of crop must not move any source pin.
    // Reuse the active RGB buffer for the output. Keeping a second full
    // 102MP buffer live here costs an unnecessary 582 MiB for a single dab.
    let mut dst = Vec::<u16>::new();
    let mut brush = None;
    if let Some(work) = &r.retouch {
        work.validate_frame(active.width, active.height)?;
        dst.try_reserve_exact(active.width * active.height * 3)?;
        for y in active.top..active.top + active.height {
            let from = (y * stride + active.left) * 3;
            dst.extend_from_slice(&src[from..from + active.width * 3]);
        }
        if r.capture_brush_guard && r.capture_color.as_ref().is_some_and(|c| c.mix > 0) {
            work.heal(&mut dst, active.width, active.height, 3)?;
            brush = work.brush(active.width, active.height);
        } else {
            work.apply(&mut dst, active.width, active.height, 3)?;
        }
        if active != f {
            let left = f.left - active.left;
            let top = f.top - active.top;
            for y in 0..f.height {
                let from = ((y + top) * active.width + left) * 3;
                dst.copy_within(from..from + f.width * 3, y * f.width * 3);
            }
            dst.truncate(f.width * f.height * 3);
        }
    } else {
        dst.try_reserve_exact(f.width * f.height * 3)?;
        dst.resize(f.width * f.height * 3, 0);
    }
    let from_source = r.retouch.is_none();
    let dx = (full.width - 1).max(1) as f32;
    let dy = (full.height - 1).max(1) as f32;
    let vignette = r.adjust.vignette;
    let gains: Vec<_> = (0..=8192)
        .map(|i| {
            let ev = vignette * (i as f32 / 8192.).powi(2);
            ((ev / 2.4).exp2(), ev.exp2())
        })
        .collect();
    let xs: Vec<_> = (0..f.width)
        .map(|x| 4096. * (2. * (x + x0) as f32 / dx - 1.).powi(2))
        .collect();
    let grade = |p: &[u16], x: usize, yy: f32| -> [u16; 3] {
        let mut rgb = [t[p[0] as usize], t[p[1] as usize], t[p[2] as usize]];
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
        rgb.map(|v| (v.clamp(0., 1.) * 65535. + 0.5) as u16)
    };
    let freeze_skin = !from_source && skin;
    let job = |start: usize, part: &mut [u16]| {
        let mut bias = freeze_skin.then(|| FieldBias::new(f.width, f.height));
        for (row, line) in part.chunks_exact_mut(f.width * 3).enumerate() {
            let y = start + row;
            let source_offset = ((y + f.top) * stride + f.left) * 3;
            let unpainted = &src[source_offset..source_offset + line.len()];
            if from_source {
                line.copy_from_slice(unpainted);
            }
            let yy = 4096. * (2. * (y + y0) as f32 / dy - 1.).powi(2);
            for (x, p) in line.chunks_exact_mut(3).enumerate() {
                let mut rgb = grade(p, x, yy);
                let mut lit = false;
                if let Some(light) = &brush {
                    if let Some((exposed, lift)) =
                        light.sample(x + f.left - active.left, y + f.top - active.top, p)
                    {
                        let after = grade(&exposed, x, yy);
                        for (out, v) in rgb.iter_mut().zip(after) {
                            *out = if lift { (*out).max(v) } else { (*out).min(v) };
                        }
                        lit = true;
                    }
                }
                if let Some(cells) = &mut bias {
                    let before = &unpainted[x * 3..x * 3 + 3];
                    if lit || before != p {
                        cells.record(f, x, y, grade(before, x, yy), rgb);
                    }
                }
                p.copy_from_slice(&rgb);
            }
        }
        bias
    };
    let rows = f.height.div_ceil(3);
    let bias = std::thread::scope(|s| {
        let mut workers = Vec::new();
        for (index, part) in dst.chunks_mut(rows * f.width * 3).enumerate() {
            let job = &job;
            workers.push(s.spawn(move || job(index * rows, part)));
        }
        workers
            .into_iter()
            .filter_map(|worker| worker.join().expect("grade thread"))
            .collect::<Vec<_>>()
    });
    if let Some(layer) = local {
        // Fetch only requested luma samples from the immutable, globally
        // graded source. Avoid keeping a second 102 MP raster in memory.
        let light = |x: usize, y: usize| {
            let at = ((f.top + y) * stride + f.left + x) * 3;
            let yy = 4096. * (2. * (y + y0) as f32 / dy - 1.).powi(2);
            let [r, g, b] = grade(&src[at..at + 3], x, yy);
            (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 65535.
        };
        layer.paint(
            Frame {
                left: f.left - active.left,
                top: f.top - active.top,
                ..f
            },
            &mut dst,
            &bias,
            &light,
        );
    }
    let image = ImageBuffer::from_raw(f.width as u32, f.height as u32, dst)
        .context("Invalid master size")?;
    if let Some(rect) = detail {
        let part = image::imageops::crop_imm(
            &image,
            (rect.left - f.left) as u32,
            (rect.top - f.top) as u32,
            rect.width as u32,
            rect.height as u32,
        )
        .to_image();
        return Ok(DynamicImage::ImageRgb16(part));
    }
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
    fn texture_is_optional_bounded_and_requires_a_teeth_mask() {
        let mut j = draft();
        j["captureRetouch"] = json!({"source":"a".repeat(64),"amounts":[0,0,0,100]});
        let old = Recipe::read(&j.to_string()).unwrap();
        assert_eq!(old.capture_retouch.unwrap().enamel_detail, 0.);
        for bad in [json!(-1), json!(101), json!("90"), json!(null), json!(true)] {
            j["captureRetouch"]["enamelDetail"] = bad;
            assert!(Recipe::read(&j.to_string()).is_err());
        }
        let mut alpha = vec![0; 182 * 137];
        alpha[..4].fill(255);
        let v = super::super::capture_versions::Versions {
            masks: Some(
                serde_json::from_value(json!({"source":"a".repeat(64),
                "skin":{"rect":[0,0,256,64],"alpha":alpha},"teeth":null,
                "amounts":[0,0,0,100]}))
                .unwrap(),
            ),
            ..Default::default()
        };
        for level in [0, 90, 100] {
            j["captureRetouch"]["enamelDetail"] = json!(level);
            let r = Recipe::read(&j.to_string()).unwrap();
            let prep =
                super::super::capture_masks::prepare(&v, &r, Frame::camera(11648, 8736, true));
            assert_eq!(prep.is_ok(), level == 0);
        }
    }

    #[test]
    fn preserves_scene_gain_and_texture_above_white() {
        let f = Frame::camera(101, 100, false);
        let mut src = [41000, 38000, 32500].repeat(f.width * f.height);
        let gain = reference_gain(&src, f.width, f);
        assert!((gain - 1. / linear(41000. / 65535.)).abs() < 0.01);
        let mut j = draft();
        j["captureBase"] = json!("srgb16-highlight-v2");
        j["adjust"]["basic"][2] = json!(-0.39);
        let r = Recipe::read(&j.to_string()).unwrap();
        src[3..12].copy_from_slice(&[
            47000, 47000, 47000, 51000, 51000, 51000, 57000, 57000, 57000,
        ]);
        let out = render(&src, f.width, f, &r, None).unwrap();
        let data = out.as_rgb16().unwrap().as_raw();
        assert!(data[3] < data[6] && data[6] < data[9] && data[9] < 65535);
        assert_eq!(data[6], data[7]);
        assert_eq!(data[6], data[8]);
        assert_eq!(shoulder(0.7), 0.7);
    }

    #[test]
    fn heal_samples_outside_the_crop_and_keeps_source_geometry() {
        let f = Frame {
            left: 7,
            top: 8,
            width: 256,
            height: 256,
        };
        let stride = 270;
        let mut src = [25000u16, 26000, 27000].repeat(stride * 272);
        let at = |x: usize, y: usize| ((y + f.top) * stride + x + f.left) * 3;
        let pin = |x: u32, y: u32| [x * 256 + 128, y * 256 + 128];
        src[at(40, 48)] = 25500;
        src[at(191, 133)] = 1100;
        let mut j = draft();
        j["retouch"] = json!({"v":1,"ev":0.35,"strokes":[],"heals":[
            {"from":pin(40,48),"to":pin(191,133),"radius":408,"mix":100}]});
        let run = |value: &serde_json::Value| {
            render(
                &src,
                stride,
                f,
                &Recipe::read(&value.to_string()).unwrap(),
                None,
            )
            .unwrap()
            .into_rgb16()
        };
        let full = run(&j);
        assert_eq!(full.get_pixel(191, 133).0, [25500, 26000, 27000]);
        assert_eq!(src[at(191, 133)], 1100);
        j["crop"] = json!([50, 25, 0, 25]);
        let cropped = run(&j);
        assert_eq!(
            cropped,
            image::imageops::crop_imm(&full, 128, 64, 128, 128).to_image()
        );
    }

    #[test]
    fn guarded_exposure_respects_heal_crop_mask_and_channel_direction() {
        let f = Frame {
            left: 7,
            top: 8,
            width: 256,
            height: 256,
        };
        let stride = 270;
        // Dark, saturated samples exercise a color fit whose cross terms
        // can turn positive light into an apparent loss of one channel.
        let src: Vec<_> = (0..stride * 268)
            .flat_map(|i| {
                [
                    ((i * 9173) % 17500) as u16,
                    ((i * 179) % 5700) as u16,
                    ((i * 853) % 13200) as u16,
                ]
            })
            .collect();
        let run = |j: &serde_json::Value| {
            render(
                &src,
                stride,
                f,
                &Recipe::read(&j.to_string()).unwrap(),
                None,
            )
            .unwrap()
            .into_rgb16()
        };
        let mut j = draft();
        j["captureReferenceId"] = json!("a".repeat(64));
        j["captureColor"] = json!({"version":1,"mix":100,
           "red":[0.0,0.0,0.1,-0.5,-0.23,0.2],"blue":[0.0,0.0,-0.4,0.3,0.15,-0.3]});
        j["captureBrushGuard"] = json!(true);
        assert!(Recipe::read(&j.to_string()).is_err());
        let pin = |x: usize, y: usize| [(x * 256 + 128), (y * 256 + 128)];
        j["retouch"] = json!({"v":1,"ev":0.0,"strokes":[
           {"add":true,"radius":975,"points":[pin(142,132),pin(206,133)]},
           {"add":false,"radius":390,"points":[pin(188,135)]}],
           "heals":[{"from":pin(40,48),"to":pin(152,134),"radius":408,"mix":100}]});
        let base = run(&j);
        for ev in [0.2, -0.3] {
            j["retouch"]["ev"] = json!(ev);
            j["captureBrushGuard"] = json!(false);
            let old = run(&j);
            j["captureBrushGuard"] = json!(true);
            let guarded = run(&j);
            let mut protected = 0;
            for ((&before, &after), &value) in
                base.as_raw().iter().zip(old.as_raw()).zip(guarded.as_raw())
            {
                assert_eq!(
                    value,
                    if ev > 0. {
                        before.max(after)
                    } else {
                        before.min(after)
                    }
                );
                protected += usize::from(value != after);
            }
            assert!(
                protected > 0,
                "synthetic case must catch actual channel reversals"
            );
            assert_eq!(base.get_pixel(188, 135), guarded.get_pixel(188, 135));
            j["crop"] = json!([50, 25, 0, 25]);
            assert_eq!(
                run(&j),
                image::imageops::crop_imm(&guarded, 128, 64, 128, 128).to_image()
            );
            j["crop"] = json!([0, 0, 0, 0]);
        }
        j["captureColor"]["mix"] = json!(0);
        let no_mix = run(&j);
        j.as_object_mut().unwrap().remove("captureBrushGuard");
        assert_eq!(run(&j), no_mix);
        j["captureBrushGuard"] = json!("true");
        assert!(Recipe::read(&j.to_string()).is_err());
    }
    #[test]
    fn master_detail_matches_full_crop_near_edges_and_healed_brush() {
        let f = Frame {
            left: 7,
            top: 8,
            width: 256,
            height: 256,
        };
        let stride = 273;
        let src: Vec<_> = (0..stride * 272)
            .flat_map(|i| {
                [
                    ((i * 997) % 65535) as u16,
                    ((i * 179) % 65535) as u16,
                    ((i * 17) % 65535) as u16,
                ]
            })
            .collect();
        let mut j = draft();
        j["crop"] = json!([25, 25, 0, 0]);
        j["adjust"]["vignette"] = json!(-1.5);
        j["retouch"] = json!({"v":1,"ev":0.2,"strokes":[
           {"add":true,"radius":720,"points":[[30500,33100],[49430,34425]]}],
           "heals":[{"from":[11000,9500],"to":[40500,33600],"radius":408,"mix":100}]});
        for base in ["srgb16-highlight-v2", "srgb16-v1"] {
            j["captureBase"] = json!(base);
            let r = Recipe::read(&j.to_string()).unwrap();
            let full = render(&src, stride, f, &r, None).unwrap().into_rgb16();
            let crop = f.crop(r.crop).unwrap();
            for area in [
                [64, 64, 10, 1],
                [212, 100, 44, 55],
                [120, 97, 96, 98],
                [231, 210, 25, 46],
            ] {
                let roi = f.detail_area(area).unwrap();
                let part = render_window(&src, stride, f, &r, None, Some(roi))
                    .unwrap()
                    .into_rgb16();
                assert_eq!(
                    part,
                    image::imageops::crop_imm(
                        &full,
                        (roi.left - crop.left) as u32,
                        (roi.top - crop.top) as u32,
                        area[2],
                        area[3]
                    )
                    .to_image()
                );
                assert_eq!(crop.with_context(roi, true).unwrap(), crop);
            }
            assert!(render_window(
                &src,
                stride,
                f,
                &r,
                None,
                Some(f.detail_area([63, 100, 44, 8]).unwrap())
            )
            .is_err());
        }
        let large = Frame::camera(11662, 8752, true);
        for bad in [
            [0, 0, 1, 0],
            [0, 0, 0, 1],
            [0, 0, 2048, 2048],
            [0, 0, 2100, 1],
            [11647, 0, 2, 1],
            [0, 8735, 1, 2],
            [u32::MAX, 0, 1, 1],
        ] {
            assert!(large.detail_area(bad).is_err());
        }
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
