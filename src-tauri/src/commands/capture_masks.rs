//! Small, read-only subset of the observed XCon v3 mask container.
//! Only spatial anchors are sampled. No Capture One retouch algorithm is used.
//! Unsupported masks leave the source and the rendered reference alone.
use super::{
    capture_pixels::{FieldBias, Frame, Layer, Recipe, FIELD_EDGE},
    capture_versions::Versions,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

const W: usize = 11648;
const H: usize = 8736;
const TILE: usize = FIELD_EDGE;
const NX: usize = W.div_ceil(TILE);
const NY: usize = H.div_ceil(TILE);
const LIMIT: u64 = 24 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Grid {
    rect: [usize; 4],
    alpha: Vec<u8>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Masks {
    pub source: String,
    amounts: [f32; 4], // teeth desaturation, brightness, skin evenness, common opacity
    teeth: Option<Grid>,
    skin: Option<Grid>,
}
impl Grid {
    fn validate(&self) -> Result<()> {
        let [x, y, w, h] = self.rect;
        ensure!(
            w > 0
                && h > 0
                && w <= W
                && h <= H
                && x <= W - w
                && y <= H - h
                && self.alpha.len() == NX * NY,
            "Invalid mask crop"
        );
        let mut found = 0;
        for (i, &v) in self.alpha.iter().enumerate() {
            if v == 0 {
                continue;
            }
            let (px, py) = (i % NX * TILE, i / NX * TILE);
            ensure!(
                px + TILE >= x && px <= x + w + TILE && py + TILE >= y && py <= y + h + TILE,
                "Mask lies outside its declared bounds"
            );
            found += 1;
        }
        ensure!(found >= 4, "Too few mask anchors");
        Ok(())
    }
    fn sample(&self, x: usize, y: usize) -> f32 {
        let [l, t, w, h] = self.rect;
        if x < l || y < t || x >= l + w || y >= t + h {
            return 0.;
        }
        let (ix, iy) = (x / TILE, y / TILE);
        let (fx, fy) = ((x % TILE) as f32 / 64., (y % TILE) as f32 / 64.);
        let at = |xx: usize, yy: usize| self.alpha[yy.min(NY - 1) * NX + xx.min(NX - 1)] as f32;
        let row = |yy| at(ix, yy) * (1. - fx) + at(ix + 1, yy) * fx;
        ((1. - fy) * row(iy) + fy * row(iy + 1)) / 255.
    }
}
fn checked<'a>(b: &'a [u8], i: usize, n: usize) -> Result<&'a [u8]> {
    b.get(i..i.checked_add(n).context("Oversized block")?)
        .context("Truncated mask")
}
fn word(b: &[u8], i: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(checked(b, i, 4)?.try_into()?) as usize)
}
fn marker(b: &[u8], m: &[u8], offset: usize) -> Result<usize> {
    let end = b.len().min(offset + 1024);
    let slice = b.get(offset..end).context("Missing block")?;
    Ok(offset
        + slice
            .windows(m.len())
            .position(|q| q == m)
            .context("Unknown mask structure")?)
}
// The observed payload sizes use groups of six bits, delimited by bit 6.
fn length(b: &[u8], mut i: usize) -> Result<(usize, usize)> {
    let mut n = 0usize;
    for k in 0..5 {
        let a = *b.get(i).context("Missing block size")?;
        ensure!(a < 128 && (k != 0 || a >= 64), "Unknown mask size encoding");
        i += 1;
        n = (n << 6) + (a & 63) as usize;
        if k > 0 && a >= 64 {
            return Ok((i, n));
        }
    }
    bail!("Unknown block length")
}
fn maps(b: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    ensure!(
        b.len() as u64 <= LIMIT
            && b.starts_with(b"\x04XCon")
            && checked(b, 22, 15)? == b"CaptureOne Mask"
            && checked(b, 40, 8)? == b"VER\0\0\x02\x03\0"
            && word(b, 76)? == W
            && word(b, 80)? == H,
        "Unsupported mask version or dimensions"
    );
    let count = word(b, 72)?;
    ensure!((1..=8).contains(&count), "Unsupported mask count");
    let mut offset = 98;
    let mut maps = BTreeMap::new();
    for _ in 0..count {
        let map = marker(b, b"\x03Map\0\0", offset)?;
        ensure!(
            map >= 117 && checked(b, map - 117, 7)? == b"Info\0\x22\x24",
            "Invalid mask ID"
        );
        let id = std::str::from_utf8(checked(b, map - 110, 36)?)?.to_owned();
        ensure!(uuid::Uuid::parse_str(&id).is_ok(), "Invalid mask UUID");
        let (pos, n) = length(b, map + 6)?;
        ensure!(
            (NX * NY..=NX * NY * 3).contains(&n),
            "Unexpected map extent"
        );
        ensure!(
            maps.insert(id, checked(b, pos, n)?).is_none(),
            "Duplicate mask UUID"
        );
        offset = pos + n;
    }
    let block = marker(b, b"\x03Blk\0\x22", offset)?;
    let count = word(b, block + 16)?;
    ensure!(
        count > 0 && count <= u16::MAX as usize,
        "Invalid tile count"
    );
    let index = marker(b, b"\x03Idx\0\x22", block + 32)?;
    let mut i = index + 6;
    while i < index + 10 && b.get(i) == Some(&255) {
        i += 1;
    }
    let (pos, n) = length(b, i)?;
    ensure!(n == 2 * count, "Tile count differs from index");
    let sizes = checked(b, pos, n)?;
    let dat = marker(b, b"\x03dat\0\0", pos + n)?;
    let (pos, n) = length(b, dat + 6)?;
    let payload = checked(b, pos, n)?;
    let mut seeds = Vec::with_capacity(count);
    let mut cursor = 0;
    for pair in sizes.chunks_exact(2) {
        let size = u16::from_le_bytes([pair[0], pair[1]]) as usize;
        let tile = checked(payload, cursor, size)?;
        ensure!(
            size >= 2
                && ((tile[0] == 0 && size == 4097) || (tile[0] == 2 && (4..=4097).contains(&size))),
            "Unsupported tile"
        );
        seeds.push(tile[1]);
        cursor += size;
    }
    ensure!(cursor == payload.len(), "Incomplete mask payload");
    let mut out = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (uuid, encoded) in maps {
        let mut alpha = Vec::with_capacity(NX * NY);
        let mut next: Option<usize> = None;
        let mut it = encoded.iter().copied();
        while let Some(t) = it.next() {
            ensure!(alpha.len() < NX * NY, "Too many anchors");
            let value = match t {
                1 => 0,
                0 => it.next().context("Missing constant")?,
                8 | 9 => {
                    let index = if t == 9 {
                        u16::from_be_bytes([
                            it.next().context("Missing tile index")?,
                            it.next().context("Missing tile index")?,
                        ]) as usize
                    } else {
                        next.context("Missing initial tile")?
                    };
                    ensure!(used.insert(index), "Ambiguous tile");
                    next = Some(index + 1);
                    *seeds.get(index).context("Invalid tile reference")?
                }
                _ => bail!("Unsupported tile tag"),
            };
            alpha.push(value);
        }
        ensure!(alpha.len() == NX * NY, "Incomplete mask grid");
        out.insert(uuid, alpha);
    }
    ensure!(used.len() == seeds.len(), "Unassigned mask data");
    Ok(out)
}

pub(super) fn read(
    file: &Path,
    cos: &[u8],
    amounts: [f32; 4],
    keys: [Option<(String, [usize; 4])>; 2],
) -> Result<Masks> {
    ensure!(
        file.canonicalize()? == file && file.is_file() && file.metadata()?.len() <= LIMIT,
        "Linked or oversized mask"
    );
    let mut b = Vec::new();
    std::fs::File::open(file)?
        .take(LIMIT + 1)
        .read_to_end(&mut b)?;
    let mut all = maps(&b)?;
    let mut hash = Sha256::new();
    hash.update(b"cull-retouch-anchors-v1");
    hash.update(Sha256::digest(cos));
    hash.update(Sha256::digest(&b));
    let mut find = |key: Option<(String, [usize; 4])>| -> Result<Option<Grid>> {
        let Some((id, rect)) = key else {
            return Ok(None);
        };
        let grid = Grid {
            rect,
            alpha: all.remove(&id).context("Unmatched layer ID")?,
        };
        grid.validate()?;
        Ok(Some(grid))
    };
    let [t, s] = keys;
    let (teeth, skin) = (find(t)?, find(s)?);
    ensure!(
        teeth.is_some() || skin.is_some(),
        "No supported retouching layers"
    );
    Ok(Masks {
        source: hex::encode(hash.finalize()),
        amounts,
        teeth,
        skin,
    })
}

pub(super) struct Adjustment {
    masks: Masks,
    amounts: [f32; 4],
    protect_lips: bool,
    enamel_detail: f32,
    cuts: Vec<super::retouch::Stroke>,
}

pub(super) fn prepare(v: &Versions, r: &Recipe, frame: Frame) -> Result<Option<Adjustment>> {
    let Some(ref edit) = r.capture_retouch else {
        return Ok(None);
    };
    let masks = v
        .masks
        .as_ref()
        .context("Retouch mask unavailable. Reimport or turn off retouching.")?;
    ensure!(
        frame.width == W && frame.height == H && edit.source == masks.source,
        "Mask changed or wrong active area. Review this frame."
    );
    if let Some(t) = &masks.teeth {
        t.validate()?;
    } else {
        ensure!(
            edit.amounts[0] == 0.
                && edit.amounts[1] == 0.
                && !edit.protect_lips
                && edit.enamel_detail == 0.,
            "No teeth mask"
        );
    }
    if let Some(s) = &masks.skin {
        s.validate()?;
    } else {
        ensure!(edit.amounts[2] == 0., "No skin mask");
    }
    Ok(Some(Adjustment {
        masks: masks.clone(),
        amounts: if edit.disabled { [0.; 4] } else { edit.amounts },
        protect_lips: edit.protect_lips,
        enamel_detail: edit.enamel_detail * 0.01,
        cuts: edit.cuts.clone(),
    }))
}
// Low-frequency light correction in the crop, never a blur of the final image.
// A small tone field keeps the original high-frequency detail and limits memory.
fn skin_deltas(src: &[u16], w: usize, h: usize, bias: &[FieldBias]) -> (Vec<f32>, usize, usize) {
    let (nx, ny) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let mut luma = vec![0.; nx * ny];
    for y in 0..ny {
        for x in 0..nx {
            let (x0, x1, y0, y1) = (x * w / nx, (x + 1) * w / nx, y * h / ny, (y + 1) * h / ny);
            let mut s = [0i64; 3];
            for j in y0..y1 {
                for p in src[(j * w + x0) * 3..(j * w + x1) * 3].chunks_exact(3) {
                    s[0] += p[0] as i64;
                    s[1] += p[1] as i64;
                    s[2] += p[2] as i64;
                }
            }
            for cells in bias {
                for (v, change) in s.iter_mut().zip(cells.at(y * nx + x)) {
                    *v += change;
                }
            }
            luma[y * nx + x] = (0.2126 * s[0] as f32 + 0.7152 * s[1] as f32 + 0.0722 * s[2] as f32)
                / (((x1 - x0) * (y1 - y0)) as f32 * 65535.);
        }
    }
    let mut result = vec![0.; nx * ny];
    for y in 0..ny {
        for x in 0..nx {
            let mut sum = 0.;
            let mut total = 0.;
            for j in y.saturating_sub(2)..=(y + 2).min(ny - 1) {
                for i in x.saturating_sub(2)..=(x + 2).min(nx - 1) {
                    let d = luma[j * nx + i] - luma[y * nx + x];
                    let weight = 1.
                        / (1.
                            + (i.abs_diff(x).pow(2) + j.abs_diff(y).pow(2)) as f32 / 4.
                            + (d * 14.).powi(2));
                    sum += weight * d;
                    total += weight;
                }
            }
            result[y * nx + x] = (1.8 * sum / total).clamp(-0.04, 0.04);
        }
    }
    (result, nx, ny)
}
fn correction((z, nx, ny): &(Vec<f32>, usize, usize), u: f32, v: f32) -> f32 {
    let (nx, ny) = (*nx, *ny);
    let (x, y) = (
        (u * nx as f32 - 0.5).clamp(0., (nx - 1) as f32),
        (v * ny as f32 - 0.5).clamp(0., (ny - 1) as f32),
    );
    let (i, j) = (x as usize, y as usize);
    let (fx, fy) = (x - i as f32, y - j as f32);
    let row = |r: usize| z[r * nx + i] * (1. - fx) + z[r * nx + (i + 1).min(nx - 1)] * fx;
    row(j) * (1. - fy) + row((j + 1).min(ny - 1)) * fy
}
// The masked grade has a compressed white shoulder. Expand its existing
// gradations around a near-white pivot in encoded sRGB, without adding
// grain or transferring reference pixels. See capture-retouch.ts.
fn smooth(lo: f32, hi: f32, v: f32) -> f32 {
    let x = ((v - lo) / (hi - lo)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn enamel_weight(p: &[u16], lum: f32, coverage: f32) -> f32 {
    // Check color *before* whitening. Otherwise desaturation could turn a
    // pink mask fringe into an apparent tooth. Soften weak mask anchors.
    let red = (p[0] as f32 - p[1] as f32) / 65535.;
    let span = (p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) as f32 / 65535.;
    smooth(0., 0.35, coverage)
        * smooth(0.69, 0.85, lum / 65535.)
        * (1. - smooth(0.05, 0.12, red))
        * (1. - smooth(0.10, 0.19, span))
}

// The preview already integrates about 7x7 sensor samples per displayed
// pixel. For a full-size master estimate the signal under that footprint
// from the *unpainted* grade. Only the added offset follows this estimate.
// A brush or a healed spot cannot propagate through the neighborhood.
// Reject edges so gum lines don't modulate the enamel beside them.
fn guided_offset(
    crop: Frame,
    x: usize,
    y: usize,
    center: f32,
    light: &dyn Fn(usize, usize) -> f32,
) -> f32 {
    const NEIGHBORS: [(isize, isize); 12] = [
        (-1, -1),
        (-1, 1),
        (1, -1),
        (1, 1),
        (-2, -2),
        (-2, 2),
        (2, -2),
        (2, 2),
        (-3, 0),
        (3, 0),
        (0, -3),
        (0, 3),
    ];
    let mut sum = 0.;
    let mut total = 1.;
    for (dx, dy) in NEIGHBORS {
        let i = x.wrapping_add_signed(dx);
        let j = y.wrapping_add_signed(dy);
        if i >= crop.width || j >= crop.height {
            continue;
        }
        let diff = light(i, j) - center;
        let weight = 1. - smooth(0., 0.055, diff.abs());
        sum += diff * weight;
        total += weight;
    }
    sum / total
}

fn enamel_contrast(p: &mut [u16], amount: f32, offset: f32) {
    let y = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 65535.;
    let delta = 0.55 * (y + offset - 0.972);
    // Soft-limit the change to 4% and leave at least half the headroom.
    // Use one integer offset so neither chroma differences nor precision
    // depend on a channel's rounding direction.
    let shift = 65535. * delta / (1. + (delta / 0.04).powi(2)).sqrt();
    let low = p[0].min(p[1]).min(p[2]) as f32;
    let high = p[0].max(p[1]).max(p[2]) as f32;
    let step = (amount * shift.clamp(-(low * 0.5).floor(), ((65535. - high) * 0.5).floor())).round()
        as i32;
    for c in p {
        *c = (*c as i32 + step) as u16;
    }
}

// Use the encoded color under the mask, not the reference JPEG. Mask anchors
// straddling a boundary can span the lips. Favor warm enamel over reds and
// magentas without giving a nearly neutral highlight a new color cast.
fn enamel(p: &[u16]) -> (f32, f32) {
    let yellow = (p[1] as f32 - p[2] as f32) / 65535.;
    let red = (p[0] as f32 - p[1] as f32) / 65535. - 1.5 * yellow;
    (
        1. - smooth(0.04, 0.22, red),
        0.55 + 0.45 * smooth(0.01, 0.08, yellow),
    )
}

impl Layer for Adjustment {
    fn paint(
        &self,
        crop: Frame,
        dst: &mut [u16],
        bias: &[FieldBias],
        light: &dyn Fn(usize, usize) -> f32,
    ) {
        let [desat, bright, skin, opacity] = self.amounts.map(|x| x * 0.01);
        if opacity == 0. {
            return;
        }
        let (w, h) = (crop.width, crop.height);
        let coverage =
            (!self.cuts.is_empty()).then(|| super::retouch::Mask::make(W, H, &self.cuts, true));
        let field = (skin > 0. && self.masks.skin.is_some()).then(|| skin_deltas(dst, w, h, bias));
        for (t, grid) in [(true, &self.masks.teeth), (false, &self.masks.skin)] {
            let Some(mask) = grid else { continue };
            let [l, top, dx, dy] = mask.rect;
            let x0 = l.saturating_sub(crop.left);
            let x1 = (l + dx).saturating_sub(crop.left).min(w);
            if x1 <= x0 {
                continue;
            }
            for y in top.saturating_sub(crop.top)..(top + dy).saturating_sub(crop.top).min(h) {
                for (i, p) in dst[(y * w + x0) * 3..(y * w + x1) * 3]
                    .chunks_exact_mut(3)
                    .enumerate()
                {
                    let x = x0 + i;
                    let (sx, sy) = (x + crop.left, y + crop.top);
                    let anchor = mask.sample(sx, sy);
                    let brush = coverage.as_ref().map_or(1., |c| c.at(sx, sy) as f32 / 255.);
                    let mut a = opacity * anchor * brush;
                    if a == 0. {
                        continue;
                    }
                    let lum = 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32;
                    let (fade, lift) = if t {
                        let (protection, response) = if self.protect_lips {
                            enamel(p)
                        } else {
                            (1., 0.55)
                        };
                        a *= protection;
                        (
                            a * desat * response,
                            a * bright * 2. * lum * (1. - lum / 65535.)
                                / (1. + 2. * bright * lum / 65535.),
                        )
                    } else if let Some(ref delta) = field {
                        (
                            0.,
                            a * skin
                                * 65535.
                                * correction(
                                    delta,
                                    (x as f32 + 0.5) / w as f32,
                                    (y as f32 + 0.5) / h as f32,
                                ),
                        )
                    } else {
                        continue;
                    };
                    if !t {
                        // A common rounded step keeps skin colour differences exact.
                        // Reserve a code at either end without moving an existing
                        // zero or white away from the boundary on a zero lift.
                        let low = i32::from(p[0].min(p[1]).min(p[2]));
                        let high = i32::from(p[0].max(p[1]).max(p[2]));
                        let step = ((lift + 0.5).floor() as i32)
                            .clamp((1 - low).min(0), (65534 - high).max(0));
                        for c in p {
                            *c = (i32::from(*c) + step) as u16;
                        }
                        continue;
                    }
                    let texture = if self.enamel_detail > 0.
                        && a > 0.
                        && !self
                            .masks
                            .skin
                            .as_ref()
                            .is_some_and(|s| s.sample(sx, sy) > 0.)
                    {
                        self.enamel_detail * a * enamel_weight(p, lum, anchor * brush)
                    } else {
                        0.
                    };
                    for c in p.iter_mut() {
                        let value = *c as f32;
                        *c = (value + fade * (lum - value) + lift + 0.5).clamp(0., 65535.) as u16;
                    }
                    if texture > 0. {
                        let offset = guided_offset(crop, x, y, lum / 65535., light);
                        enamel_contrast(p, texture, offset);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    impl Adjustment {
        fn paint_fixture(&self, frame: Frame, out: &mut [u16], bias: &[FieldBias]) {
            let base = out.to_vec();
            self.paint(frame, out, bias, &|x, y| {
                let p = &base[(y * frame.width + x) * 3..];
                (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 65535.
            });
        }
    }

    #[test]
    fn texture_uses_the_light_field_without_blurring_pixels_or_crossing_edges() {
        let center = 0.93;
        let f = Frame::camera(7, 7, false);
        let across = guided_offset(f, 3, 3, center, &|_, _| 0.51);
        assert_eq!(across, 0.);
        let near = guided_offset(f, 3, 3, center, &|_, _| center + 0.01);
        assert!(near > 0.008 && near < 0.01);
        let mut layer = texture_layer();
        layer.enamel_detail = 1.;
        let mut out = vec![235 * 257; 49 * 3];
        let k = 24 * 3;
        out[k..k + 3].fill(235 * 257 + 400);
        let guide = |_: usize, _: usize| 235. / 255.;
        layer.paint(f, &mut out, &[], &guide);
        // Keep the original fluctuation, with minimal additional noise gain.
        let contrast = out[k] - out[0];
        assert!((400..=425).contains(&contrast), "{contrast}");
        assert_eq!(out[0], out[3]);
        assert_eq!(out[3], out[k - 3]);
    }

    fn texture_layer() -> Adjustment {
        Adjustment {
            masks: Masks {
                source: "a".repeat(64),
                skin: None,
                teeth: Some(Grid {
                    rect: [0, 0, 128, 64],
                    alpha: vec![255; NX * NY],
                }),
                amounts: [0.; 4],
            },
            amounts: [0., 0., 0., 100.],
            protect_lips: true,
            enamel_detail: 0.9,
            cuts: vec![],
        }
    }

    #[test]
    fn texture_preserves_lips_skin_cuts_and_original_coordinates() {
        let mut layer = texture_layer();
        let data = [
            234, 232, 228, 251, 250, 249, 255, 203, 209, 250, 217, 192, 154, 150, 149, 255, 255,
            255,
        ]
        .map(|v: u16| v * 257);
        let mut out = data;
        layer.paint_fixture(Frame::camera(6, 1, false), &mut out, &[]);
        assert!(out[0] < data[0] && out[3] > data[3]);
        assert_eq!(&out[6..], &data[6..]);
        for i in [0, 3] {
            for j in 1..=2 {
                assert_eq!(
                    out[i] as i32 - out[i + j] as i32,
                    data[i] as i32 - data[i + j] as i32
                );
            }
        }
        let base = vec![235 * 257; 192 * 3];
        let render = |layer: &Adjustment| {
            let mut out = base.clone();
            layer.paint_fixture(Frame::camera(192, 1, false), &mut out, &[]);
            out
        };
        layer.masks.skin = Some(Grid {
            rect: [70, 0, 12, 1],
            alpha: vec![255; NX * NY],
        });
        layer.cuts =
            serde_json::from_str(r#"[{"add":false,"radius":8,"points":[[180,0]]}]"#).unwrap();
        let all = render(&layer);
        assert!(all[0] < base[0]);
        assert_eq!(all[32 * 3], base[32 * 3]); // hand exclusion
        assert_eq!(&all[70 * 3..82 * 3], &base[70 * 3..82 * 3]); // overlapping skin
        assert_eq!(&all[128 * 3..], &base[128 * 3..]); // outside teeth
        let mut crop = base[..3 * 64].to_vec();
        layer.paint_fixture(
            Frame {
                left: 64,
                top: 0,
                width: 64,
                height: 1,
            },
            &mut crop,
            &[],
        );
        assert_eq!(&crop[..], &all[64 * 3..128 * 3]);
        layer.amounts[3] = 0.;
        assert_eq!(render(&layer), base);
        layer.amounts[3] = 100.;
        layer.enamel_detail = 0.;
        assert_eq!(render(&layer), base);
    }

    #[test]
    fn texture_is_monotone_on_a_full_16_bit_ramp_and_adds_no_clipping() {
        let mut layer = texture_layer();
        layer.enamel_detail = 1.;
        let mut previous = 0;
        for i in 0..=u16::MAX {
            let mut rgb = [i; 3];
            layer.paint_fixture(Frame::camera(1, 1, false), &mut rgb, &[]);
            assert_eq!(rgb, [rgb[0]; 3]);
            assert!(rgb[0] >= previous, "reversed at {i}");
            if i < 45000 || i == u16::MAX {
                assert_eq!(rgb[0], i);
            }
            if i < u16::MAX {
                assert_ne!(rgb[0], u16::MAX);
            }
            previous = rgb[0];
        }
    }

    #[test]
    fn guarded_mask_spares_lips_at_full_precision() {
        let mut layer = Adjustment {
            masks: Masks {
                source: "a".repeat(64),
                skin: None,
                teeth: Some(Grid {
                    rect: [0, 0, 4, 1],
                    alpha: vec![255; NX * NY],
                }),
                amounts: [0.; 4],
            },
            amounts: [100., 0., 0., 100.],
            protect_lips: true,
            enamel_detail: 0.,
            cuts: vec![],
        };
        let base =
            [205, 115, 130, 184, 100, 147, 220, 220, 220, 205, 177, 150].map(|c: u16| c * 257);
        let mut out = base;
        layer.paint_fixture(Frame::camera(4, 1, false), &mut out, &[]);
        assert_eq!(&out[..9], &base[..9]);
        assert_eq!(out[9], out[10]);
        assert_eq!(out[9], out[11]);
        assert_eq!((out[9] + 128) / 257, 181);
        assert_ne!(out[9] % 257, 0);
        layer.amounts[1] = 100.;
        let mut brighter = base;
        layer.paint_fixture(Frame::camera(4, 1, false), &mut brighter, &[]);
        assert_eq!(&brighter[..6], &base[..6]);
        assert!(brighter[9] > out[9]);
        layer.protect_lips = false;
        let mut legacy = base;
        layer.paint_fixture(Frame::camera(4, 1, false), &mut legacy, &[]);
        assert_ne!(&legacy[..6], &base[..6]);
    }
    #[test]
    fn local_mask_is_anchored_in_original_coordinates() {
        let mut alpha = vec![0; NX * NY];
        for i in [1, 2, NX + 1, NX + 2] {
            alpha[i] = 255;
        }
        let teeth = Grid {
            rect: [64, 0, 64, 64],
            alpha,
        };
        teeth.validate().unwrap();
        let mut layer = Adjustment {
            masks: Masks {
                source: "a".repeat(64),
                teeth: Some(teeth),
                skin: None,
                amounts: [0.; 4],
            },
            amounts: [100., 0., 0., 100.],
            protect_lips: false,
            enamel_detail: 0.,
            cuts: vec![],
        };
        let full = Frame::camera(128, 64, false);
        let mut all = [52000u16, 42000, 28000].repeat(128 * 64);
        layer.paint_fixture(full, &mut all, &[]);
        assert_eq!(&all[..3], &[52000, 42000, 28000]);
        assert!(all[192] < 52000 && all[194] > 28000);
        let mut cropped = [52000u16, 42000, 28000].repeat(64 * 64);
        layer.paint_fixture(
            Frame {
                left: 64,
                top: 0,
                width: 64,
                height: 64,
            },
            &mut cropped,
            &[],
        );
        assert_eq!(&cropped[..192], &all[192..384]);
        layer.amounts[3] = 0.;
        let old = cropped.clone();
        layer.paint_fixture(Frame::camera(64, 64, false), &mut cropped, &[]);
        assert_eq!(cropped, old);
    }
    #[test]
    fn skin_evenness_has_one_chroma_preserving_step_with_headroom() {
        let mut layer = texture_layer();
        layer.masks.skin = layer.masks.teeth.take();
        layer.amounts = [0., 0., 100., 100.];
        let mut pixels = [30000u16, 26000, 23000].repeat(128);
        for x in 64..128 {
            pixels[3 * x..3 * x + 3].copy_from_slice(&[37000, 34000, 27000]);
        }
        // Positive lift at the dark end, negative at the bright end.
        // Include one blue channel just two codes above the floor.
        for (x, rgb) in [
            (0, [65534, 26100, 13000]),
            (1, [65535, 26100, 13000]),
            (2, [65533, 26100, 13000]),
            (125, [8186, 1515, 2]),
            (126, [8186, 1515, 1]),
            (127, [8186, 1515, 0]),
        ] {
            pixels[3 * x..3 * x + 3].copy_from_slice(&rgb);
        }
        let base = pixels.clone();
        layer.paint_fixture(Frame::camera(128, 1, false), &mut pixels, &[]);
        assert!(pixels[9] > base[9] && pixels[372] < base[372]);
        assert_eq!(
            &pixels[0..9],
            &[65534, 26100, 13000, 65535, 26100, 13000, 65534, 26101, 13001]
        );
        assert_eq!(
            &pixels[375..],
            &[8185, 1514, 1, 8186, 1515, 1, 8186, 1515, 0]
        );
        for (old, new) in base.chunks_exact(3).zip(pixels.chunks_exact(3)) {
            let step = i32::from(new[0]) - i32::from(old[0]);
            for c in 1..3 {
                assert_eq!(i32::from(new[c]) - i32::from(old[c]), step);
            }
        }
    }

    #[test]
    fn skin_ignores_manual_spots_even_across_partial_cell_boundaries() {
        let (w, h) = (257, 149);
        let f = Frame::camera(w, h, false);
        let unpainted = [30000u16, 29000, 27000].repeat(w * h);
        let mut painted = unpainted.clone();
        let mut shifts = [FieldBias::new(w, h), FieldBias::new(w, h)];
        for y in 35..71 {
            for x in 44..61 {
                let k = (y * w + x) * 3;
                let before = [30000, 29000, 27000];
                let after = [10001, 23000, 25999];
                painted[k..k + 3].copy_from_slice(&after);
                shifts[y % 2].record(f, x, y, before, after);
            }
        }
        assert_ne!(
            skin_deltas(&unpainted, w, h, &[]),
            skin_deltas(&painted, w, h, &[])
        );
        assert_eq!(
            skin_deltas(&unpainted, w, h, &[]),
            skin_deltas(&painted, w, h, &shifts)
        );
    }
    #[test]
    fn evenness_keeps_flat_texture_and_detail() {
        let flat = [32123u16, 40000, 48000].repeat(256 * 192);
        let (q, _, _) = skin_deltas(&flat, 256, 192, &[]);
        assert!(q.into_iter().all(|v| v.abs() < 1e-5));
        let offset = skin_deltas(&[13579; 3], 1, 1, &[]);
        assert_eq!(correction(&offset, 0., 0.), 0.);
    }
    fn size(mut x: usize) -> Vec<u8> {
        let mut v = vec![(x & 63) as u8 | 64];
        x >>= 6;
        while x >= 64 {
            v.push((x & 63) as u8);
            x >>= 6;
        }
        v.push(x as u8 | 64);
        v.reverse();
        v
    }
    fn one_map() -> Vec<u8> {
        let mut data = vec![0u8; 250];
        data[..5].copy_from_slice(b"\x04XCon");
        data[22..37].copy_from_slice(b"CaptureOne Mask");
        data[40..48].copy_from_slice(b"VER\0\0\x02\x03\0");
        for (off, value) in [(72, 1u32), (76, W as u32), (80, H as u32)] {
            data[off..off + 4].copy_from_slice(&value.to_le_bytes());
        }
        data[133..140].copy_from_slice(b"Info\0\x22\x24");
        data[140..176].copy_from_slice(b"01234567-0123-4567-89ab-cdef12345678");
        data.extend_from_slice(b"\x03Map\0\0");
        let mut values = vec![9, 0, 0, 8, 0, 100, 0, 128];
        values.resize(NX * NY + 4, 1);
        data.extend(size(values.len()));
        data.extend(values);
        let mut hdr = [0u8; 36];
        hdr[..6].copy_from_slice(b"\x03Blk\0\x22");
        hdr[16] = 2;
        data.extend(hdr);
        data.extend_from_slice(b"\x03Idx\0\x22");
        data.extend(size(4));
        data.extend_from_slice(&[1, 16, 1, 16]);
        data.extend_from_slice(b"\x03dat\0\0");
        data.extend(size(8194));
        for seed in [45, 88] {
            let mut tile = [seed; 4097];
            tile[0] = 0;
            data.extend(tile);
        }
        data
    }
    #[test]
    fn exact_mask_link_and_fail_closed() {
        let mut data = one_map();
        let m = maps(&data).unwrap();
        let grid = m.get("01234567-0123-4567-89ab-cdef12345678").unwrap();
        assert_eq!(&grid[..6], &[45, 88, 100, 128, 0, 0]);
        let dir = tempfile::tempdir().unwrap();
        // macOS may alias the runner's temp root (/var or /tmp). Resolve
        // only that parent so the reader still rejects a linked mask file.
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("frame.RAF.comask");
        std::fs::write(&path, &data).unwrap();
        let keys = [
            Some((
                "01234567-0123-4567-89ab-cdef12345678".to_owned(),
                [0, 0, 256, 64],
            )),
            None,
        ];
        #[cfg(unix)]
        {
            let alias = root.join("linked.RAF.comask");
            std::os::unix::fs::symlink(&path, &alias).unwrap();
            let error = read(&alias, b"cos-a", [45., 0., 0., 100.], keys.clone());
            assert!(matches!(error, Err(e) if e.to_string().contains("Linked or oversized mask")));
        }
        let first = read(&path, b"cos-a", [45., 0., 0., 100.], keys.clone()).unwrap();
        let second = read(&path, b"cos-b", [45., 0., 0., 100.], keys.clone()).unwrap();
        assert_ne!(first.source, second.source);
        data[140] = b'f';
        std::fs::write(&path, &data).unwrap();
        assert!(read(&path, b"cos-a", [45., 0., 0., 100.], keys).is_err());
        data[140] = b'0';
        for pos in [1, 64, 100, 240, 259, 1000, data.len() - 1] {
            assert!(maps(&data[..pos]).is_err());
        }
        data[261] = 220;
        assert!(maps(&data).is_err());
    }
    #[test]
    fn truncated_or_invalid_container() {
        assert_eq!(length(&[0x46, 5, 0x68], 0).unwrap(), (3, 24936));
        for n in 0..300 {
            assert!(maps(&vec![0u8; n]).is_err());
        }
        assert!(length(&[64, 1], 0).is_err());
    }
}
