use std::{ffi::CString, os::unix::ffi::OsStrExt, path::Path};

extern "C" {
    fn cull_pdf(path: *const std::ffi::c_char, index: u32, edge: u32, fd: i32) -> bool;
}

const WORKER: &str = "--cull-pdf-worker";

fn process(path: &Path, index: u32, edge: u32, fd: i32) -> bool {
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: path lives through this synchronous call, which only writes to fd.
    unsafe { cull_pdf(path.as_ptr(), index, edge, fd) }
}

// Called before CLI, catalog, single-instance or GUI initialization.
pub(crate) fn run_worker() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(WORKER)) {
        return;
    }
    let mut number = || args.next()?.to_str()?.parse::<u32>().ok();
    let ok = match (number(), number(), args.next()) {
        (Some(index), Some(edge), Some(path)) => process(Path::new(&path), index, edge, 1),
        _ => false,
    };
    std::process::exit(if ok { 0 } else { 1 });
}

fn request(path: &Path, index: u32, edge: u32) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek};
    let mut file = tempfile::tempfile().map_err(|e| e.to_string())?;
    // The Rust test harness does not run Cull's main entry point.
    #[cfg(test)]
    let ok = process(path, index, edge, std::os::fd::AsRawFd::as_raw_fd(&file));
    #[cfg(not(test))]
    let ok = {
        use super::image_decode::{wait_for_child_with_timeout, PLATFORM_DECODE_TIMEOUT};
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .arg(WORKER)
            .arg(index.to_string())
            .arg(edge.to_string())
            .arg(path)
            .stdout(file.try_clone().map_err(|e| e.to_string())?)
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        wait_for_child_with_timeout(&mut child, PLATFORM_DECODE_TIMEOUT)?.success()
    };
    if !ok {
        return Err("Cannot read PDF page".into());
    }
    let mut data = Vec::new();
    file.rewind()
        .and_then(|_| file.read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    Ok(data)
}

pub fn render(path: &Path, index: u32, edge: u32) -> Result<Vec<u8>, String> {
    if !(1..=4096).contains(&edge) {
        return Err("Invalid PDF preview size".into());
    }
    request(path, index, edge)
}

type PageMetrics = (u32, Option<f64>, Option<f64>);

pub fn metrics(path: &Path) -> Result<Vec<PageMetrics>, String> {
    let data = request(path, 0, 0)?;
    std::str::from_utf8(&data)
        .map_err(|e| e.to_string())?
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let (w, h) = line.split_once(' ').ok_or("Malformed PDF dimensions")?;
            let dimension = |s: &str| s.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.);
            Ok((i as u32, dimension(w), dimension(h)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pdf_rotated_crop_fills_zoomed_raster() {
        // The red and blue blocks touch opposite corners of the visible crop.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdf/crops.pdf");
        for (i, (x, y)) in [(0.95, 0.05), (0.95, 0.95), (0.05, 0.95), (0.05, 0.05)]
            .into_iter()
            .enumerate()
        {
            let img = image::load_from_memory(&render(&path, i as u32, 1200).unwrap())
                .unwrap()
                .into_rgb8();
            assert_eq!(img.width() > img.height(), i % 2 == 1);
            let px = |x: f64, y: f64| {
                img.get_pixel(
                    (x * img.width() as f64) as u32,
                    (y * img.height() as f64) as u32,
                )
                .0
            };
            let [r, _, b] = px(x, y);
            assert!(r > 150 && b < 100);
            let [r, _, b] = px(1. - x, 1. - y);
            assert!(b > 150 && r < 100);
        }
    }
}
