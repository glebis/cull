// Q95, 4:4:4, baseline JPEG. Each new strip starts with zero DC predictors.
// A restart marker makes the decoder reset predictors at the same boundary.
fn jpeg(data: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode(data, w, h, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(bytes)
}

// Only parse headers produced by our own encoder. Reject sampling or scan
// layout changes and fall back to the original single encoder.
fn split_header(j: &[u8]) -> Option<(usize, usize, usize)> {
    if !j.starts_with(&[255, 216]) || !j.ends_with(&[255, 217]) {
        return None;
    }
    let mut p = 2;
    let mut height = None;
    while j.get(p) == Some(&255) {
        let marker = *j.get(p + 1)?;
        let len = u16::from_be_bytes(j.get(p + 2..p + 4)?.try_into().ok()?) as usize;
        let end = p + 2 + len;
        let segment = j.get(p + 4..end)?;
        match marker {
            0xc0 if segment.len() == 15
                && segment[0] == 8
                && segment[5] == 3
                && segment[6..].chunks_exact(3).all(|c| c[1] == 0x11) =>
            {
                height = Some(p + 5)
            }
            0xda if segment.first() == Some(&3) && end < j.len() - 2 => {
                return Some((height?, p, end))
            }
            0xe0 | 0xdb | 0xc4 => (),
            _ => return None,
        }
        p = end;
    }
    None
}

fn parallel(data: &[u8], w: u32, h: u32, cancel: &(impl Fn() -> bool + Sync)) -> Option<Vec<u8>> {
    let full_height = u16::try_from(h).ok()?.to_be_bytes();
    let cols = w.div_ceil(8);
    let rows = (65535 / cols).min(64);
    if rows == 0 || h <= rows * 8 {
        return None;
    }
    let interval = ((cols * rows) as u16).to_be_bytes();
    let stride = w as usize * 3;
    let step = stride * rows as usize * 8;
    let n = data.len().div_ceil(step);
    let threads = std::thread::available_parallelism()
        .ok()?
        .get()
        .min(6)
        .min(n);
    if threads < 2 {
        return None;
    }
    let mut strips = vec![Vec::new(); n];
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for group in 0..threads {
            jobs.push(
                std::thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        let mut out = Vec::new();
                        for i in (group..n).step_by(threads) {
                            if cancel() {
                                return None;
                            }
                            let chunk = &data[i * step..data.len().min((i + 1) * step)];
                            out.push((i, jpeg(chunk, w, (chunk.len() / stride) as u32)?));
                        }
                        Some(out)
                    })
                    .ok()?,
            );
        }
        for job in jobs {
            for (i, buf) in job.join().ok()?? {
                strips[i] = buf
            }
        }
        Some(())
    })?;
    let (pos, sos, scan) = split_header(&strips[0])?;
    let mut out = Vec::with_capacity(strips.iter().map(Vec::len).sum());
    out.extend_from_slice(&strips[0][..sos]);
    out[pos..pos + 2].copy_from_slice(&full_height);
    out.extend_from_slice(&[255, 0xdd, 0, 4, interval[0], interval[1]]);
    out.extend_from_slice(&strips[0][sos..scan]);
    for (i, s) in strips.iter().enumerate() {
        if split_header(s)? != (pos, sos, scan)
            || s[..pos] != strips[0][..pos]
            || s[pos + 2..scan] != strips[0][pos + 2..scan]
        {
            return None;
        }
        if i > 0 {
            out.extend_from_slice(&[255, 0xd0 + ((i - 1) % 8) as u8])
        }
        out.extend_from_slice(&s[scan..s.len() - 2]);
    }
    out.extend_from_slice(&[255, 217]);
    Some(out)
}

pub(super) fn encode(
    data: &[u8],
    w: u32,
    h: u32,
    cancel: &(impl Fn() -> bool + Sync),
) -> Result<Vec<u8>, String> {
    if w == 0 || h == 0 || data.len() as u64 != w as u64 * h as u64 * 3 {
        return Err("Invalid sensor buffer".into());
    }
    let bytes = if w as u64 * h as u64 >= 8_000_000 {
        parallel(data, w, h, cancel)
    } else {
        None
    };
    if cancel() {
        return Err("RAW preview request was superseded".into());
    }
    bytes
        .or_else(|| jpeg(data, w, h))
        .ok_or_else(|| "Cannot encode RAF sensor preview".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_boundaries_match_single_encoder() {
        if std::thread::available_parallelism().unwrap().get() < 2 {
            return;
        }
        for (w, h) in [(37, 512 * 10 + 3), (64, 1024), (11662, 715), (8737, 1243)] {
            let input: Vec<u8> = (0..w * h * 3)
                .map(|p| ((p * 13) ^ (p / 37)) as u8)
                .collect();
            let a = parallel(&input, w, h, &|| false).unwrap();
            let b = jpeg(&input, w, h).unwrap();
            assert!(image::load_from_memory(&a).unwrap() == image::load_from_memory(&b).unwrap());
            assert!(parallel(&input, w, h, &|| true).is_none());
        }
    }
    #[test]
    fn invalid_headers_and_small_frames() {
        assert!(split_header(&[255, 216, 255, 192, 0, 1, 255, 217]).is_none());
        assert_eq!(
            encode(&[5; 48], 4, 4, &|| false).unwrap(),
            jpeg(&[5; 48], 4, 4).unwrap()
        );
        assert!(encode(&[], 1, 1, &|| false).is_err());
    }
}
