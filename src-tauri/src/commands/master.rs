use crate::AppState;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

#[derive(Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    route: String,
    retouch: Option<super::retouch::Retouch>,
    // Absent on legacy LibRaw jobs and other renderers. Protected exposure
    // is applied in the sensor pass, not a second time by the grade LUT.
    #[serde(default, rename = "highlightEv")]
    highlight_ev: Option<f64>,
    lens: bool,
    film: String,
    mask: Option<[f32; 3]>,
    crop: [f64; 4],
    crop_aspect: Option<f64>,
    angle: f64,
    turns: u8,
    #[serde(default)]
    transfer: Vec<f32>,
    #[serde(default)]
    vignette: f32,
    #[serde(default)]
    circular: bool,
    #[serde(default)]
    look: [f32; 3],
    curves: [[u8; 5]; 4],
    size: u32,
    values: Vec<f32>,
    amount: u8,
    format: String,
    quality: u8,
    target: Option<[u32; 2]>,
    fill: bool,
    position: [u8; 2],
    upscale: bool,
    print: bool,
}
type Res<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn develop_master(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    image_id: String,
    name: String,
    destination: String,
    folder: Option<String>,
    job: Job,
) -> Res<String> {
    let dir = match destination.as_str() {
        "Downloads" => app.path().download_dir(),
        "Pictures" => app.path().picture_dir(),
        "Desktop" => app.path().desktop_dir(),
        _ => return Err("Invalid destination".into()),
    }
    .map_err(err)?;
    let path = PathBuf::from(super::files::resolve_image_original_path_for_db(
        &state.db, &image_id,
    )?);
    if job.route != "jpeg" && !crate::db_core::import::is_module_raw_enabled(&state.db) {
        return Err("RAW disabled".into());
    }
    let _slot = super::raw::SENSOR_RENDER_SLOT.lock().await;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        return super::develop_folder::export_in(
            &dir,
            folder.as_deref(),
            &name,
            &job.format,
            |out| mac::save(&path, out, &name, &job),
        );
        #[cfg(not(target_os = "macos"))]
        Err("Full export requires macOS".into())
    })
    .await
    .map_err(err)?
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use image::ImageEncoder;
    use std::{
        ffi::{c_char, CString},
        io::Write,
    };
    extern "C" {
        fn cull_master_source(
            path: *const c_char,
            raw: bool,
            lens: bool,
            film: i32,
            mask: *const f32,
            w: *mut u32,
            h: *mut u32,
        ) -> *mut u16;
        fn cull_master_grade(
            src: *const u16,
            channels: i32,
            width: i32,
            height: i32,
            out: *mut u16,
            w: i32,
            h: i32,
            ox: f64,
            oy: f64,
            angle: f64,
            curves: *const u8,
            vignette: f32,
            circular: bool,
            transfer: *const f32,
            look: *const f32,
            lut: *const f32,
            size: i32,
            amount: f32,
        );
        fn cull_place(
            src: *const u16,
            w: i32,
            h: i32,
            out: *mut u16,
            width: i32,
            height: i32,
            fill: bool,
            x: f64,
            y: f64,
        );
    }
    struct Raster {
        pixels: Vec<u16>,
        w: u32,
        h: u32,
    }
    impl Raster {
        fn new(w: u32, h: u32) -> Res<Self> {
            if w == 0 || h == 0 || w > 30000 || h > 30000 || w * h > 150000000 {
                return Err("Invalid dimensions".into());
            }
            let mut pixels = Vec::new();
            pixels
                .try_reserve_exact((w * h * 3) as usize)
                .map_err(err)?;
            pixels.resize((w * h * 3) as usize, 0);
            Ok(Self { pixels, w, h })
        }
    }
    impl Job {
        fn validate(&self) -> Res<()> {
            if let Some(local) = &self.retouch {
                local.validate().map_err(err)?;
            }
            let n = self.size;
            let [l, t, r, b] = self.crop;
            if self.highlight_ev.is_some_and(|ev| {
                self.route != "compat" || self.film != "off" || !ev.is_finite() || ev.abs() > 4.
            }) || !matches!(self.format.as_str(), "tif" | "jpg")
                || !(1..=100).contains(&self.quality)
                || !self.vignette.is_finite()
                || self.vignette.abs() > 4.
                || (!self.transfer.is_empty()
                    && (self.transfer.len() != 8 * 4081 + 7
                        || self.transfer.iter().enumerate().any(|(i, v)| {
                            !v.is_finite() || v.abs() > 1. || (i < 8 * 4081 && *v < 0.)
                        })))
                || self.look.iter().any(|v| !v.is_finite() || v.abs() > 1.)
                || (self.look != [0.; 3]
                    && (self.film != "off" || !matches!(self.route.as_str(), "apple" | "compat")))
                || self.crop_aspect.is_some_and(|a| !a.is_finite() || a <= 0.)
                || self.turns > 3
                || !self.angle.is_finite()
                || self.angle.abs() > 45.
                || self
                    .crop
                    .iter()
                    .any(|v| !v.is_finite() || !(0.0..=95.0).contains(v))
                || l + r > 95.0000001
                || t + b > 95.0000001
                || self.amount > 100
                || self.position.iter().any(|&v| v > 100)
                || !matches!(n, 0 | 2..=33)
                || self.values.len() != (3 * n * n * n) as usize
                || self
                    .values
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > 65504.)
                || !matches!(self.film.as_str(), "off" | "mono" | "colour")
                || (self.film != "off" && self.route != "apple")
                || (self.film == "colour"
                    && !self.mask.is_some_and(|a| {
                        a.iter().all(|v| v.is_finite() && *v > 0.001 && *v < 0.995)
                    }))
                || self.target.is_some_and(|[w, h]| {
                    w == 0 || h == 0 || w > 30000 || h > 30000 || w * h > 150000000
                })
            {
                return Err("Invalid export settings or missing film base".into());
            }
            Ok(())
        }
        // Core Image supplies a private owned raster. Apply local source-space
        // changes before geometry in-place. No extra full-frame RGBA clone.
        fn grade_mut(
            &self,
            src: &mut [u16],
            width: u32,
            height: u32,
            channels: u32,
        ) -> Res<Raster> {
            if let Some(local) = &self.retouch {
                local
                    .apply(src, width as usize, height as usize, channels as usize)
                    .map_err(err)?;
                let mut prepared = self.clone();
                prepared.retouch = None;
                return prepared.grade(src, width, height, channels);
            }
            self.grade(src, width, height, channels)
        }
        fn grade(&self, src: &[u16], width: u32, height: u32, channels: u32) -> Res<Raster> {
            self.validate()?;
            if width == 0
                || height == 0
                || width > 30000
                || height > 30000
                || width * height > 150000000
                || !matches!(channels, 3 | 4)
                || src.len() != (width * height * channels) as usize
            {
                return Err("Unexpected raster".into());
            }
            if self.retouch.is_some() || self.highlight_ev.is_some() {
                return Err("Missing RAW or retouch pass".into());
            }
            let (w, h) = if self.turns % 2 == 0 {
                (width as f64, height as f64)
            } else {
                (height as f64, width as f64)
            };
            let a = self.angle.to_radians();
            let (s, c) = a.abs().sin_cos();
            let k = (w / (w * c + h * s)).min(h / (h * c + w * s));
            let (w, h) = ((w * k).floor().max(1.), (h * k).floor().max(1.));
            let [l, t, r, b] = self.crop;
            let (x, y) = ((w * l / 100.).round(), (h * t / 100.).round());
            let mut cw = (w - x - (w * r / 100.).round()).max(1.);
            let mut ch = (h - y - (h * b / 100.).round()).max(1.);
            let (mut x, mut y) = (x, y);
            // Preview and decoder bounds can differ. Keep the chosen center
            // and fit the explicit aspect inside the crop on the final raster.
            if let Some(aspect) = self.crop_aspect {
                let fit_w = cw.min((ch * aspect).round().max(1.));
                let fit_h = ch.min((cw / aspect).round().max(1.));
                x += ((cw - fit_w) / 2.).round();
                y += ((ch - fit_h) / 2.).round();
                (cw, ch) = (fit_w, fit_h);
            }
            let mut img = Raster::new(cw as u32, ch as u32)?;
            // Checked buffer lengths and LUT dimensions above. C borrows all slices synchronously.
            unsafe {
                cull_master_grade(
                    src.as_ptr(),
                    channels as _,
                    width as _,
                    height as _,
                    img.pixels.as_mut_ptr(),
                    img.w as _,
                    img.h as _,
                    x - (w - 1.) / 2.,
                    y - (h - 1.) / 2.,
                    a + self.turns as f64 * std::f64::consts::FRAC_PI_2,
                    self.curves.as_ptr().cast(),
                    self.vignette,
                    self.circular,
                    if self.transfer.is_empty() {
                        std::ptr::null()
                    } else {
                        self.transfer.as_ptr()
                    },
                    self.look.as_ptr(),
                    self.values.as_ptr(),
                    self.size as _,
                    self.amount as f32 / 100.,
                )
            };
            Ok(img)
        }
        fn render(&self, path: &Path) -> Res<Raster> {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let meta = path.metadata().map_err(err)?;
            if !meta.is_file() || meta.len() > 256 * 1024 * 1024 {
                return Err("Source unavailable or too large".into());
            }
            if self.route == "compat" && ext == "raf" {
                if let Some(ev) = self.highlight_ev {
                    let (pixels, w, h) = super::super::capture_pixels::Sensor::develop(path)
                        .and_then(|s| s.develop_master(ev, self.retouch.as_ref()))
                        .map_err(err)?;
                    let mut prepared = self.clone();
                    prepared.retouch = None;
                    prepared.highlight_ev = None;
                    return prepared.grade(&pixels, w, h, 3);
                }
                let bytes = std::fs::read(path).map_err(err)?;
                let mut raw = rsraw::RawImage::open(&bytes).map_err(err)?;
                if u64::from(raw.width()) * u64::from(raw.height()) > 150000000 {
                    return Err("RAF too large".into());
                }
                raw.set_use_camera_wb(true);
                raw.unpack().map_err(err)?;
                // sRGB primaries AND transfer, independently of the preview JPEG's default gamma.
                let params = &mut raw.as_mut().params;
                params.output_color = 1;
                params.gamm[0] = 1. / 2.4;
                params.gamm[1] = 12.92;
                let f = raw.process::<{ rsraw::BIT_DEPTH_16 }>().map_err(err)?;
                if f.bits() != 16 || f.colors() != 3 {
                    return Err("Requires RGB16".into());
                }
                drop(raw);
                drop(bytes);
                let (w, h) = (f.width() as u32, f.height() as u32);
                if self.retouch.is_none() {
                    return self.grade(&f, w, h, 3);
                }
                // The processed LibRaw image is immutable. Release it before
                // allocating the graded output.
                let mut pixels = Vec::new();
                pixels.try_reserve_exact(f.len()).map_err(err)?;
                pixels.extend_from_slice(&f);
                drop(f);
                return self.grade_mut(&mut pixels, w, h, 3);
            }
            let raw = match (ext.as_str(), self.route.as_str(), self.format.as_str()) {
                ("raf", "apple", _) => true,
                ("jpeg" | "jpg", "jpeg", "jpg") => false,
                _ => {
                    return Err(
                        "Choose an original JPEG for JPEG export or a RAW renderer for TIFF".into(),
                    )
                }
            };
            let film = match self.film.as_str() {
                "mono" => 1,
                "colour" => 2,
                _ => 0,
            };
            let (w, h) = (&mut 0, &mut 0);
            let path = CString::new(path.to_str().ok_or("Invalid path")?).map_err(err)?;
            // Owned malloc allocation from master.m, exactly w*h RGBA16 samples.
            let ptr = unsafe {
                cull_master_source(
                    path.as_ptr(),
                    raw,
                    self.lens,
                    film,
                    self.mask.unwrap_or([1.; 3]).as_ptr(),
                    w,
                    h,
                )
            };
            if ptr.is_null() {
                return Err("Full resolution Core Image render failed".into());
            }
            // SAFETY: private malloc allocation returned exclusively to Rust
            // by cull_master_source. No aliases outlive this call.
            let result = self.grade_mut(
                unsafe { std::slice::from_raw_parts_mut(ptr, (*w * *h * 4) as usize) },
                *w,
                *h,
                4,
            );
            unsafe { libc::free(ptr.cast()) };
            result
        }
        fn place(&self, img: Raster) -> Res<Raster> {
            let Some([w, h]) = self.target else {
                return Ok(img);
            };
            let larger = if self.fill {
                w > img.w || h > img.h
            } else {
                w > img.w && h > img.h
            };
            if larger && !self.upscale {
                return Err(format!(
                    "Crop is {} × {}. Allow enlargement or choose a smaller target.",
                    img.w, img.h
                ));
            }
            let mut out = Raster::new(w, h)?;
            unsafe {
                cull_place(
                    img.pixels.as_ptr(),
                    img.w as _,
                    img.h as _,
                    out.pixels.as_mut_ptr(),
                    w as _,
                    h as _,
                    self.fill,
                    self.position[0] as f64 / 100.,
                    self.position[1] as f64 / 100.,
                )
            };
            Ok(out)
        }
    }
    // A single, short-lived, in-memory RGB16 result for a second delivery.
    // Never use an 8-bit source for a TIFF or bypass recipe/source validation.
    use std::{
        path::PathBuf,
        sync::Mutex,
        time::{Duration, Instant},
    };
    #[derive(PartialEq)]
    struct RenderKey(PathBuf, [u8; 32], Job);
    struct Recent {
        key: RenderKey,
        image: Raster,
        since: Instant,
    }
    static RECENT: Mutex<Option<Recent>> = Mutex::new(None);
    const TTL: Duration = Duration::from_secs(60);
    fn key(path: &Path, job: &Job) -> Res<Option<RenderKey>> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        if !matches!(job.route.as_str(), "apple" | "compat")
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("raf"))
        {
            return Ok(None);
        }
        let mut file = std::fs::File::open(path).map_err(err)?;
        let meta = file.metadata().map_err(err)?;
        if !meta.is_file() || meta.len() > 256 * 1024 * 1024 {
            return Err("Invalid RAW size".into());
        }
        let mut hash = Sha256::new();
        let mut buf = vec![0; 128 * 1024];
        loop {
            let n = file.read(&mut buf).map_err(err)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let mut recipe = job.clone();
        recipe.format.clear();
        recipe.quality = 0;
        recipe.print = false;
        Ok(Some(RenderKey(
            path.to_owned(),
            hash.finalize().into(),
            recipe,
        )))
    }
    fn reuse(key: &Option<RenderKey>) -> Option<Raster> {
        let old = RECENT.lock().ok()?.take()?;
        if old.since.elapsed() < TTL && Some(&old.key) == key.as_ref() {
            Some(old.image)
        } else {
            None
        }
    }
    fn retain_once(key: RenderKey, image: Raster) {
        if image.pixels.len() * 2 > 640 * 1024 * 1024 {
            return;
        }
        let since = Instant::now();
        if let Ok(mut slot) = RECENT.lock() {
            *slot = Some(Recent { key, image, since });
            if std::thread::Builder::new()
                .name("develop-expiry".into())
                .spawn(move || {
                    std::thread::sleep(TTL);
                    if let Ok(mut slot) = RECENT.lock() {
                        if slot.as_ref().is_some_and(|old| old.since == since) {
                            *slot = None
                        }
                    }
                })
                .is_err()
            {
                *slot = None
            }
        }
    }
    fn encode(file: &mut std::fs::File, img: &Raster, job: &Job) -> Res<()> {
        let icc =
            std::fs::read("/System/Library/ColorSync/Profiles/sRGB Profile.icc").map_err(err)?;
        if icc.get(36..40) != Some(b"acsp") || icc.get(16..20) != Some(b"RGB ") {
            return Err("Missing system sRGB profile".into());
        }
        let mut writer = std::io::BufWriter::new(file);
        if job.format == "tif" {
            use tiff::{
                encoder::{colortype::RGB16, Rational, TiffEncoder},
                tags::{ResolutionUnit, Tag},
            };
            let mut enc = TiffEncoder::new(&mut writer).map_err(err)?;
            let mut frame = enc.new_image::<RGB16>(img.w, img.h).map_err(err)?;
            frame
                .encoder()
                .write_tag(Tag::IccProfile, icc.as_slice())
                .map_err(err)?;
            if job.print {
                frame.resolution(ResolutionUnit::Inch, Rational { n: 300, d: 1 })
            }
            frame.write_data(&img.pixels).map_err(err)?;
        } else {
            use image::codecs::jpeg::{JpegEncoder, PixelDensity};
            let mut enc = JpegEncoder::new_with_quality(&mut writer, job.quality);
            enc.set_icc_profile(icc).map_err(err)?;
            if job.print {
                enc.set_pixel_density(PixelDensity::dpi(300))
            }
            let data: Vec<u8> = img
                .pixels
                .iter()
                .map(|&v| ((v as u32 + 128) / 257) as u8)
                .collect();
            enc.encode(&data, img.w, img.h, image::ExtendedColorType::Rgb8)
                .map_err(err)?;
        }
        writer.flush().map_err(err)
    }
    pub(super) fn save(path: &Path, dir: &Path, name: &str, job: &Job) -> Res<String> {
        job.validate()?;
        if name.trim().is_empty()
            || name.starts_with('.')
            || name.len() > 160
            || name.contains(['/', '\\', ':'])
            || name.chars().any(char::is_control)
        {
            return Err("Invalid copy name".into());
        }
        let dest = dir.join(format!("{name}.{}", job.format));
        if dest.try_exists().map_err(err)? {
            return Err("Name taken. Choose another copy name.".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
        let stamp = key(path, job)?;
        let (img, hit) = match reuse(&stamp) {
            Some(img) => (img, true),
            None => (job.place(job.render(path)?)?, false),
        };
        let size = format!("{} × {}", img.w, img.h);
        encode(tmp.as_file_mut(), &img, job)?;
        tmp.as_file().sync_all().map_err(err)?;
        if stamp.is_some() && key(path, job)? != stamp {
            return Err("Source changed during export".into());
        }
        tmp.persist_noclobber(&dest).map_err(err)?;
        if !hit {
            if let Some(stamp) = stamp {
                retain_once(stamp, img)
            }
        }
        Ok(format!("{} · {size}", dest.display()))
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn exif_and_portrait_turn_compose_once() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("chart.jpg");
            let mut job = defaults();
            job.route = "jpeg".into();
            job.format = "jpg".into();
            for tag in 1..=8 {
                let jpeg = crate::db_core::image_decode::orientation_chart(tag);
                std::fs::write(&file, &jpeg).unwrap();
                let mut expected = crate::db_core::image_decode::open_oriented(&file).unwrap();
                for turn in 0..4 {
                    job.turns = turn;
                    let raster = job.render(&file).unwrap();
                    let mut buf = tempfile::tempfile().unwrap();
                    encode(&mut buf, &raster, &job).unwrap();
                    use std::io::{Read, Seek};
                    buf.rewind().unwrap();
                    let mut out = Vec::new();
                    buf.read_to_end(&mut out).unwrap();
                    let exported = image::load_from_memory(&out).unwrap().to_rgb8();
                    let preview = expected.to_rgb8();
                    assert_eq!(exported.dimensions(), preview.dimensions());
                    for x in [8, exported.width() - 8] {
                        for y in [8, exported.height() - 8] {
                            assert!(
                                exported
                                    .get_pixel(x, y)
                                    .0
                                    .iter()
                                    .zip(preview.get_pixel(x, y).0)
                                    .all(|(a, b)| a.abs_diff(b) < 16),
                                "tag {tag}, turn {turn}"
                            );
                        }
                    }
                    expected = expected.rotate90();
                }
                assert_eq!(jpeg, std::fs::read(&file).unwrap());
            }
        }
        fn defaults() -> Job {
            Job {
                route: "apple".into(),
                retouch: None,
                highlight_ev: None,
                lens: true,
                film: "off".into(),
                mask: None,
                crop: [0.; 4],
                crop_aspect: None,
                angle: 0.,
                turns: 0,
                transfer: vec![],
                vignette: 0.,
                circular: false,
                look: [0.; 3],
                curves: [[0, 64, 128, 192, 255]; 4],
                size: 0,
                values: vec![],
                amount: 100,
                format: "tif".into(),
                quality: 92,
                target: None,
                fill: false,
                position: [50, 50],
                upscale: false,
                print: false,
            }
        }
        #[test]
        fn look_and_cache_key() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("test.RAF");
            std::fs::write(&path, b"first").unwrap();
            let mut j = defaults();
            let k = key(&path, &j).unwrap();
            assert!(k.is_some());
            j.format = "jpg".into();
            j.quality = 80;
            assert!(k == key(&path, &j).unwrap());
            j.lens = false;
            assert!(k != key(&path, &j).unwrap());
            j.lens = true;
            j.look = [0.06, 0.04, 0.];
            assert!(k != key(&path, &j).unwrap());
            let px = j.grade(&[49152, 16384, 16384], 1, 1, 3).unwrap();
            assert!(px.pixels[0] > 49152 && px.pixels[1] < 16384 && px.pixels[1] == px.pixels[2]);
            j.film = "mono".into();
            assert!(j.validate().is_err());
            std::fs::write(&path, b"other").unwrap();
            assert!(k != key(&path, &defaults()).unwrap());
            assert!(key(&path.with_extension("jpg"), &defaults())
                .unwrap()
                .is_none());
        }
        #[test]
        fn master_crop_aspect() {
            let mut j = defaults();
            let src = vec![1111; 400 * 301 * 3];
            j.crop = [12.5, 0., 12.5, 0.];
            let size = |j: &Job| {
                let r = j.grade(&src, 400, 301, 3).unwrap();
                (r.w, r.h)
            };
            assert_eq!(size(&j), (300, 301));
            j.crop_aspect = Some(1.);
            assert_eq!(size(&j), (300, 300));
            j.turns = 1;
            j.crop = [0., 12.5, 0., 12.5];
            assert_eq!(size(&j), (300, 300));
            j.crop_aspect = Some(4. / 5.);
            assert_eq!(size(&j), (240, 300));
            j.crop_aspect = Some(0.);
            assert!(j.validate().is_err());
        }
        #[test]
        fn master_precision() {
            let mut j = defaults();
            j.crop = [0.25, 1.25, 0., 0.];
            assert!(j.validate().is_ok());
            let cut = j.grade(&vec![1111; 400 * 80 * 3], 400, 80, 3).unwrap();
            assert_eq!((cut.w, cut.h), (399, 79));
            j.crop = [0.; 4];
            let ramp: Vec<u16> = (0..4096).flat_map(|n| [n * 16, 2048, 64000]).collect();
            let img = j.grade(&ramp, 4096, 1, 3).unwrap();
            assert_eq!(img.pixels, ramp);
            let mut file = tempfile::NamedTempFile::new().unwrap();
            encode(file.as_file_mut(), &img, &j).unwrap();
            let got = image::load_from_memory(&std::fs::read(file.path()).unwrap())
                .unwrap()
                .into_rgb16();
            assert_eq!(got.as_raw(), &ramp);
            j.turns = 1;
            j.crop = [0., 25., 0., 25.];
            let r = j.grade(&ramp, 4096, 1, 3).unwrap();
            assert_eq!((r.w, r.h, r.pixels[0]), (1, 2048, 16384));
            j = defaults();
            j.angle = 6.4;
            let r = j.grade(&vec![22222; 120 * 80 * 3], 120, 80, 3).unwrap();
            assert_eq!((r.w, r.h), (103, 68));
            assert!(r.pixels.iter().all(|x| *x == 22222));
            j = defaults();
            j.size = 2;
            for x in 0..8 {
                j.values
                    .extend([(x >> 2) as f32, ((x >> 1) & 1) as f32, (x & 1) as f32])
            }
            j.curves[0][2] = 64;
            j.curves[1][1] = 200;
            assert_eq!(
                j.grade(&[32896, 0, 65535], 1, 1, 3).unwrap().pixels,
                [65535, 0, 51400]
            );
            j.values.pop();
            assert!(j.validate().is_err());
            j = defaults();
            j.target = Some([8, 8]);
            assert!(j.place(Raster::new(2, 1).unwrap()).is_err());
            j.upscale = true;
            let fit = j.place(Raster::new(2, 1).unwrap()).unwrap();
            assert_eq!(fit.pixels[0], 65535);
            assert_eq!(fit.pixels[8 * 3 * 3], 0);
            j.fill = true;
            j.position = [100, 50];
            assert_eq!(
                j.place(Raster {
                    w: 2,
                    h: 1,
                    pixels: vec![1, 2, 3, 4, 5, 6]
                })
                .unwrap()
                .pixels[7 * 3],
                4
            );
        }
        #[test]
        fn retouch_maps_before_rotation_and_crop_without_modifying_alpha() {
            let mut j = defaults();
            let pin = |x: u32, y: u32| [x * 256 + 128, y * 256 + 128];
            let work = serde_json::json!({"v":1,"ev":0.0,"strokes":[],
                "heals":[{"from":pin(40,40),"to":pin(190,100),"radius":425,"mix":100}]});
            j.retouch = Some(serde_json::from_value(work).unwrap());
            j.turns = 1;
            // Keep the right half of the source after a 90 degree turn.
            // The chosen donor is not in this crop.
            j.crop = [0., 50., 0., 0.];
            let mut src = [30000u16, 32000, 35000, 65535].repeat(256 * 256);
            src[(40 * 256 + 40) * 4] += 1730;
            src[(100 * 256 + 190) * 4] = 1000;
            let source = src.clone();
            assert!(j.grade(&src, 256, 256, 4).is_err());
            let frame = j.grade_mut(&mut src, 256, 256, 4).unwrap();
            assert_eq!((frame.w, frame.h), (256, 128));
            assert_eq!(frame.pixels[(62 * 256 + 155) * 3], 31730);
            assert_eq!(src[(40 * 256 + 40) * 4], 31730);
            assert!(src.chunks_exact(4).all(|p| p[3] == 65535));
            j.crop = [0.; 4];
            let full = j.grade_mut(&mut source.clone(), 256, 256, 4).unwrap();
            assert_eq!(&full.pixels[128 * 256 * 3..], frame.pixels);
        }
        #[test]
        fn highlights_require_the_compat_path_and_are_part_of_the_cache_key() {
            let mut j = defaults();
            j.highlight_ev = Some(0.);
            assert!(j.validate().is_err());
            j.route = "compat".into();
            j.validate().unwrap();
            assert!(j.grade(&[0; 3], 1, 1, 3).is_err());
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("test.RAF");
            std::fs::write(&path, b"identity").unwrap();
            let original = key(&path, &j).unwrap();
            j.highlight_ev = Some(-0.39);
            assert!(original != key(&path, &j).unwrap());
            j.highlight_ev = Some(4.01);
            assert!(j.validate().is_err());
            j.highlight_ev = None;
            assert!(original != key(&path, &j).unwrap());
        }
        #[test]
        fn master_positive() {
            extern "C" {
                fn cull_positive(src: *mut f32, n: usize, mask: *const f32, mono: bool) -> bool;
            }
            let mask = [0.8, 0.5, 0.2];
            let mut src = [0.4, 0.25, 0.1, 1., 0.8, 0.5, 0.2, 1.];
            assert!(unsafe { cull_positive(src.as_mut_ptr(), 2, mask.as_ptr(), false) });
            let p = unsafe { std::slice::from_raw_parts(src.as_ptr().cast::<u16>(), 8) };
            assert_eq!(p, [48192, 48192, 48192, 65535, 0, 0, 0, 65535]);
            let mut mono = [0., 0., 0., 1.];
            assert!(unsafe { cull_positive(mono.as_mut_ptr(), 1, mask.as_ptr(), true) });
            assert_eq!(unsafe { *mono.as_ptr().cast::<u16>() }, 65535);
        }
        #[test]
        #[ignore = "isolated fixture only"]
        fn master_fixture() {
            let dir = PathBuf::from(std::env::var_os("CULL_DEVELOP_OUT").unwrap());
            let src = PathBuf::from(std::env::var_os("CULL_DEVELOP_FIXTURE").unwrap());
            let job: Job =
                serde_json::from_slice(&std::fs::read(dir.join("job.json")).unwrap()).unwrap();
            let name = std::env::var("CULL_DEVELOP_NAME").unwrap();
            let result = save(&src, &dir, &name, &job).unwrap();
            assert!(save(&src, &dir, &name, &job)
                .unwrap_err()
                .contains("Name taken"));
            assert!(save(&src, &dir, "../outside", &job).is_err());
            println!("SAVED {result}");
        }
    }
}

// A native fixture can replace only the library lookup and output root.
#[cfg(all(feature = "test-support", target_os = "macos"))]
pub fn fixture_copy(path: &Path, dir: &Path, name: &str, job: &Job) -> Result<String, String> {
    mac::save(path, dir, name, job)
}
