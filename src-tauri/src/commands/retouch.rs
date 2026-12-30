//! Non-destructive retouch. Coordinates are fractions of the uncropped
//! oriented source, never preview pixels or screen points. Keep in sync
//! with src/lib/retouch.ts. No pixels are serialized into a recipe.
use anyhow::{ensure, Result};
use serde::Deserialize;

type Pin = [u16; 2];

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(serde::Serialize)]
pub(super) struct Stroke {
    add: bool,
    radius: u16,
    points: Vec<Pin>,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spot {
    from: Pin,
    to: Pin,
    radius: u16,
    mix: u8,
}
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Retouch {
    v: u8,
    ev: f64,
    strokes: Vec<Stroke>,
    heals: Vec<Spot>,
}

fn valid_radius(r: u16) -> bool {
    (8..=1000).contains(&r)
}
fn point([x, y]: Pin, w: usize, h: usize) -> (f64, f64) {
    (x as f64 / 65535. * w as f64, y as f64 / 65535. * h as f64)
}
fn radius(r: u16, w: usize, h: usize) -> f64 {
    r as f64 * w.min(h) as f64 / 10000.
}
fn feather(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn check_strokes(strokes: &[Stroke]) -> Result<()> {
    ensure!(strokes.len() <= 128, "Too many mask strokes");
    let mut count = 0;
    let mut work = 0.;
    for s in strokes {
        count += s.points.len();
        ensure!(
            count <= 4096 && !s.points.is_empty() && valid_radius(s.radius),
            "Invalid or oversized brush stroke"
        );
        let diameter = 2. * s.radius as f64 / 10000.;
        let mut last = s.points[0];
        for &p in &s.points {
            let d = p[0].abs_diff(last[0]) as f64 + p[1].abs_diff(last[1]) as f64;
            work += (d / 65535. + diameter) * diameter;
            last = p;
        }
    }
    ensure!(work <= 6., "Mask is too complex");
    Ok(())
}

// Allocate alpha only for painted tiles. Empty 102MP areas need no additional
// pixel buffers. Each swept disc is rasterized in continuous image space.
const TILE: usize = 64;
pub(super) struct Mask {
    tiles: Vec<Option<Box<[u8; TILE * TILE]>>>,
    cols: usize,
    default: u8,
}
impl Mask {
    pub(super) fn make(w: usize, h: usize, strokes: &[Stroke], full: bool) -> Self {
        let cols = w.div_ceil(TILE);
        let mut out = Self {
            tiles: vec![None; cols * h.div_ceil(TILE)],
            cols,
            default: if full { 255 } else { 0 },
        };
        for s in strokes {
            let r = radius(s.radius, w, h);
            let mut start = point(s.points[0], w, h);
            for &p in &s.points {
                let end = point(p, w, h);
                out.segment([w, h], start, end, r, s.add);
                start = end;
            }
        }
        out
    }
    fn segment(
        &mut self,
        [w, h]: [usize; 2],
        (x0, y0): (f64, f64),
        (x1, y1): (f64, f64),
        r: f64,
        add: bool,
    ) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = dx * dx + dy * dy;
        let y_min = (y0.min(y1) - r).floor() as usize;
        let y_max = h.min((y0.max(y1) + r).ceil() as usize);
        for y in y_min..y_max {
            let py = y as f64 + 0.5 - y0;
            let (a, b) = if dy == 0. {
                (x0, x1)
            } else {
                (
                    x0 + dx * ((py - r) / dy).clamp(0., 1.),
                    x0 + dx * ((py + r) / dy).clamp(0., 1.),
                )
            };
            let left = (a.min(b) - r).floor() as usize;
            let right = w.min((a.max(b) + r).ceil() as usize);
            for x in left..right {
                let px = x as f64 + 0.5 - x0;
                let t = if len > 0. {
                    ((px * dx + py * dy) / len).clamp(0., 1.)
                } else {
                    0.
                };
                let d = (px - t * dx).powi(2) + (py - t * dy).powi(2);
                if d >= r * r {
                    continue;
                }
                let brush = (255. * feather((1. - d.sqrt() / r) / 0.4)).round() as u8;
                let tile = self.tiles[y / TILE * self.cols + x / TILE]
                    .get_or_insert_with(|| Box::new([self.default; TILE * TILE]));
                let a = &mut tile[y % TILE * TILE + x % TILE];
                *a = if add {
                    (*a).max(brush)
                } else {
                    (*a).min(255 - brush)
                };
            }
        }
    }
    pub(super) fn at(&self, x: usize, y: usize) -> u8 {
        self.tiles[y / TILE * self.cols + x / TILE]
            .as_ref()
            .map(|tile| tile[y % TILE * TILE + x % TILE])
            .unwrap_or(self.default)
    }
    fn apply_ev(&self, src: &mut [u16], w: usize, ch: usize, ev: f64) {
        let delta = ev.exp2() - 1.;
        for (index, tile) in self.tiles.iter().enumerate() {
            let Some(tile) = tile else { continue };
            let x0 = index % self.cols * TILE;
            let y0 = index / self.cols * TILE;
            for (i, &alpha) in tile.iter().enumerate() {
                if alpha == 0 {
                    continue;
                }
                let factor = 1. + alpha as f64 / 255. * delta;
                let offset = ((y0 + i / TILE) * w + x0 + i % TILE) * ch;
                apply_gain(&mut src[offset..offset + 3], factor);
            }
        }
    }
}

fn apply_gain(rgb: &mut [u16], factor: f64) {
    for c in rgb {
        let v = *c as f64 / 65535.;
        let linear = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        let a = linear * factor;
        let code = if a <= 0.0031308 {
            12.92 * a
        } else {
            1.055 * a.powf(1. / 2.4) - 0.055
        };
        *c = (code.clamp(0., 1.) * 65535.).round() as u16;
    }
}

// Session color matching may reverse the direction of individual channels
// near black. Sample the healed pixel with and without the local gain under
// the same grade. Store the sparse mask, never a second full-size image.
pub(super) struct LightBrush {
    mask: Mask,
    delta: f64,
}
impl LightBrush {
    pub(super) fn sample(&self, x: usize, y: usize, src: &[u16]) -> Option<([u16; 3], bool)> {
        let alpha = self.mask.at(x, y);
        if alpha == 0 {
            return None;
        }
        let mut p = [src[0], src[1], src[2]];
        apply_gain(&mut p, 1. + alpha as f64 / 255. * self.delta);
        Some((p, self.delta > 0.))
    }
}

impl Spot {
    fn check(&self, w: usize, h: usize) -> Result<()> {
        let r = radius(self.radius, w, h);
        let (x, y) = point(self.to, w, h);
        let (a, b) = point(self.from, w, h);
        ensure!(
            r >= 0.95
                && [
                    x,
                    a,
                    w as f64 - x,
                    w as f64 - a,
                    y,
                    b,
                    h as f64 - y,
                    h as f64 - b
                ]
                .into_iter()
                .all(|q| q >= r + 0.5),
            "Keep both Heal circles inside the photo"
        );
        ensure!(
            (x - a).hypot(y - b) >= 2. * r + 1.5,
            "Move the Heal source away from the destination"
        );
        Ok(())
    }

    // Estimate a planar RGB correction from the outer ring. This matches the
    // receiving tone while preserving donor pores and grain. Non-overlap
    // guarantees that this spot cannot sample its own output.
    fn apply(&self, src: &mut [u16], w: usize, h: usize, ch: usize) {
        let (x, y) = point(self.to, w, h);
        let (a, b) = point(self.from, w, h);
        let r = radius(self.radius, w, h);
        let offset =
            ((b - y).round() as isize * w as isize + (a - x).round() as isize) * ch as isize;
        let mut plane = [[0.; 3]; 3];
        for i in 0..64 {
            let (sin, cos) = (std::f64::consts::TAU * i as f64 / 64.).sin_cos();
            let (u, v) = (0.9 * cos, 0.9 * sin);
            let k = (((y + r * v).floor() as usize) * w + (x + r * u).floor() as usize) * ch;
            for c in 0..3 {
                let diff = (src[k + c] as f64
                    - src[k.checked_add_signed(offset).unwrap() + c] as f64)
                    / 64.;
                plane[c][0] += diff;
                plane[c][1] += 2. * u * diff / 0.81;
                plane[c][2] += 2. * v * diff / 0.81;
            }
        }
        for row in (y - r).floor() as usize..(y + r).ceil() as usize {
            let v = (row as f64 + 0.5 - y) / r;
            for col in (x - r).floor() as usize..(x + r).ceil() as usize {
                let u = (col as f64 + 0.5 - x) / r;
                let d = u.hypot(v);
                if d >= 1. {
                    continue;
                }
                let weight = feather((1. - d) / 0.4) * self.mix as f64 / 100.;
                let k = (row * w + col) * ch;
                for c in 0..3 {
                    let dest = src[k + c] as f64;
                    let [flat, sx, sy] = plane[c];
                    let texture = src[k.checked_add_signed(offset).unwrap() + c] as f64
                        + flat
                        + sx * u
                        + sy * v;
                    src[k + c] =
                        (dest + weight * (texture - dest)).clamp(0., 65535.).round() as u16;
                }
            }
        }
    }
}

impl Retouch {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.v == 1 && self.ev.is_finite() && self.ev.abs() <= 2.,
            "Invalid local exposure"
        );
        check_strokes(&self.strokes)?;
        ensure!(
            self.heals.len() <= 48
                && self.heals.iter().all(|p| p.from != p.to
                    && valid_radius(p.radius)
                    && (1..=100).contains(&p.mix)),
            "Invalid Heal settings"
        );
        Ok(())
    }
    pub(super) fn validate_frame(&self, w: usize, h: usize) -> Result<()> {
        self.validate()?;
        ensure!(
            (1..=30000).contains(&w) && (1..=30000).contains(&h) && w * h <= 150_000_000,
            "Invalid retouch dimensions"
        );
        for hspot in &self.heals {
            hspot.check(w, h)?;
        }
        Ok(())
    }
    pub(super) fn has_strokes(&self) -> bool {
        !self.strokes.is_empty()
    }

    pub(super) fn heal(&self, src: &mut [u16], w: usize, h: usize, ch: usize) -> Result<()> {
        self.validate_frame(w, h)?;
        ensure!(
            matches!(ch, 3 | 4) && src.len() == w * h * ch,
            "Invalid retouch buffer"
        );
        for spot in &self.heals {
            spot.apply(src, w, h, ch);
        }
        Ok(())
    }
    pub(super) fn brush(&self, w: usize, h: usize) -> Option<LightBrush> {
        (self.has_strokes() && self.ev != 0.).then(|| LightBrush {
            mask: Mask::make(w, h, &self.strokes, false),
            delta: self.ev.exp2() - 1.,
        })
    }
    pub(super) fn apply(&self, src: &mut [u16], w: usize, h: usize, ch: usize) -> Result<()> {
        self.heal(src, w, h, ch)?;
        if self.has_strokes() && self.ev != 0. {
            Mask::make(w, h, &self.strokes, false).apply_ev(src, w, ch, self.ev);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn pin(x: usize, y: usize) -> Pin {
        [x, y].map(|p| (((p as f64 + 0.5) * 65535. / 256.).round()) as u16)
    }
    fn spot() -> Spot {
        Spot {
            from: pin(70, 80),
            to: pin(160, 84),
            radius: 500,
            mix: 100,
        }
    }
    fn manual() -> Retouch {
        Retouch {
            v: 1,
            ev: 1.,
            strokes: vec![],
            heals: vec![spot()],
        }
    }
    #[test]
    fn swept_erase_and_restore_have_no_gaps() {
        let mut path = vec![Stroke {
            add: false,
            radius: 180,
            points: vec![pin(7, 79), pin(244, 79)],
        }];
        let cut = Mask::make(256, 256, &path, true);
        assert!((7..244).all(|x| cut.at(x, 79) == 0));
        assert_eq!(cut.at(130, 87), 255);
        assert!((1..255).contains(&cut.at(130, 83)));
        path.push(Stroke {
            add: true,
            radius: 120,
            points: vec![pin(130, 79)],
        });
        let next = Mask::make(256, 256, &path, true);
        assert_eq!(next.at(130, 79), 255);
        assert_eq!(next.at(110, 79), 0);
    }
    #[test]
    fn donor_keeps_texture_and_adjusts_tone_rgb16_and_alpha() {
        for ch in [3usize, 4] {
            let mut raw = vec![65535u16; 256 * 256 * ch];
            for y in 0..256 {
                for x in 0..256 {
                    let n = (x + y * 256) * ch;
                    for c in 0..3 {
                        raw[n + c] = (18000 + x * 27 + y * 13 + c * 2100) as u16;
                    }
                }
            }
            let at = |x: usize, y: usize| (256 * y + x) * ch;
            let k = at(160, 84);
            let expected = raw[k];
            raw[at(70, 80)] += 473;
            raw[k..k + 3].fill(4000);
            let original = raw.clone();
            manual().apply(&mut raw, 256, 256, ch).unwrap();
            assert!((raw[k] as i32 - expected as i32 - 473).abs() <= 1);
            assert_eq!(raw[k + 1], expected + 2100);
            assert_eq!(raw[at(70, 80)], original[at(70, 80)]);
            assert!(raw
                .iter()
                .zip(&original)
                .enumerate()
                .all(|(i, (a, b))| (k..k + 3).contains(&i) || a == b));
            assert_ne!(raw[k] % 257, 0);
        }
    }
    #[test]
    fn mask_ev_affects_only_paint_and_is_not_limited_to_8bit() {
        let mut r = manual();
        r.heals.clear();
        r.strokes.push(Stroke {
            add: true,
            radius: 500,
            points: vec![pin(100, 111), pin(143, 111)],
        });
        r.strokes.push(Stroke {
            add: false,
            radius: 230,
            points: vec![pin(130, 111)],
        });
        let mut src = vec![13107; 256 * 256 * 3];
        r.apply(&mut src, 256, 256, 3).unwrap();
        assert_eq!(src[0], 13107);
        assert_eq!(src[(111 * 256 + 130) * 3], 13107);
        let v = src[(111 * 256 + 110) * 3];
        assert!(v > 18000 && v < 19000);
        assert_ne!(v % 257, 0);
    }
    #[test]
    fn malformed_recipes_and_invalid_donors_fail_closed() {
        let mut pixels = vec![3141; 256 * 256 * 3];
        for pin in [pin(165, 84), pin(0, 0), pin(251, 228)] {
            let mut r = manual();
            r.heals.push(Spot {
                from: pin,
                ..spot()
            });
            assert!(r.apply(&mut pixels, 256, 256, 3).is_err());
            assert!(pixels.iter().all(|p| *p == 3141));
        }
        let mut r = manual();
        r.heals = vec![spot(); 49];
        assert!(r.validate().is_err());
        assert!(check_strokes(&[Stroke {
            add: true,
            radius: 42,
            points: vec![pin(16, 16); 4097]
        }])
        .is_err());
        assert!(check_strokes(&[Stroke {
            add: true,
            radius: 1000,
            points: vec![pin(1, 1), pin(250, 250)].repeat(60)
        }])
        .is_err());
        assert!(serde_json::from_value::<Retouch>(
            json!({"v":1,"ev":0,"strokes":[],"heals":[],"unknown":3})
        )
        .is_err());
        assert!(serde_json::from_value::<Stroke>(
            json!({"add":true,"radius":31,"points":[[-1,0]]})
        )
        .is_err());
    }
}
