//! Admission policy for generated Today previews. Cached reads never spend this budget.
use std::{fs::Metadata, io, path::Path};

const MIB: u64 = 1024 * 1024;
const RESERVE: u64 = 1024 * MIB;

// Darwin's SF_DATALESS is exported by <sys/stat.h>. A dataless file may have a
// nonzero logical length; checking file size alone can trigger materialization.
#[cfg(target_os = "macos")]
pub(super) fn source_is_dataless(metadata: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    metadata.st_flags() & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
pub(super) fn source_is_dataless(_: &Metadata) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn available_bytes(path: &Path) -> io::Result<u64> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};

    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Invalid cache path"))?;
    let mut buffer = MaybeUninit::<libc::statvfs>::uninit();
    // statvfs initializes the buffer on success; the path lives through the call.
    if unsafe { libc::statvfs(path.as_ptr(), buffer.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { buffer.assume_init() };
    Ok(u64::from(stat.f_frsize).saturating_mul(u64::from(stat.f_bavail)))
}

fn render_budget(video: bool, poster: bool, source_bytes: u64) -> u64 {
    match (video, poster) {
        (_, true) => 8 * MIB,
        (false, false) => 32 * MIB,
        (true, false) => source_bytes.saturating_mul(2).max(64 * MIB),
    }
}

fn disk_error(available: u64, budget: u64) -> Option<String> {
    let required = RESERVE.saturating_add(budget);
    (available < required).then(|| {
        format!(
            "Not enough space for a new preview: {} MiB free, {} MiB needed (including a 1 GiB reserve). Cached previews still work.",
            available / MIB,
            required / MIB
        )
    })
}

pub(super) fn require_disk_space(path: &Path, budget: u64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let available = available_bytes(path).map_err(|e| {
            format!("Cannot check preview storage. Cached previews still work. {e}")
        })?;
        if let Some(error) = disk_error(available, budget) {
            return Err(error);
        }
    }

    #[cfg(not(target_os = "macos"))]
    let _ = (path, budget);

    Ok(())
}

// Reserve both the original and the subsequent preview when they share a disk.
#[cfg(target_os = "macos")]
pub(super) fn admit_download(
    cache_root: &Path,
    source_path: &Path,
    metadata: &Metadata,
    video: bool,
) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let budget = render_budget(video, false, metadata.len());
    let source_volume = source_path
        .parent()
        .ok_or("Download location is unavailable.")?;
    let cache_device = cache_root
        .metadata()
        .map_err(|_| "Cannot check preview storage.")?
        .dev();
    let check = |path: &Path, bytes: u64| -> Result<(), String> {
        let available =
            available_bytes(path).map_err(|_| "Cannot check free space for this download.")?;
        let needed = RESERVE.saturating_add(bytes);
        if available < needed {
            return Err(format!("Not enough free space to download and preview this file: {} MiB free, {} MiB needed, including a 1 GiB reserve.", available / MIB, needed.saturating_add(MIB-1) / MIB));
        }
        Ok(())
    };
    if cache_device == metadata.dev() {
        check(source_volume, metadata.len().saturating_add(budget))
    } else {
        check(source_volume, metadata.len())?;
        check(cache_root, budget)
    }
}

pub(super) fn admit_render(
    cache_root: &Path,
    source_path: &Path,
    metadata: &Metadata,
    video: bool,
    poster: bool,
) -> Result<(), String> {
    if source_is_dataless(metadata) {
        let local = source_path.parent().unwrap_or(cache_root);
        let guidance = match require_disk_space(local, metadata.len()) {
            Ok(()) => {
                "Download only this file in Finder if you need more than the cached version.".into()
            }
            Err(_) => {
                format!(
                "Before downloading it in Finder, allow at least {} MiB for the file and reserve.",
                metadata.len().saturating_add(RESERVE).saturating_add(MIB - 1) / MIB
            )
            }
        };
        return Err(format!(
            "File is in the cloud. Today won’t download it automatically. {guidance}"
        ));
    }
    require_disk_space(cache_root, render_budget(video, poster, metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_preview_works_at_exact_reserve_boundary() {
        let budget = render_budget(false, true, 250 * MIB);
        assert!(disk_error(RESERVE + budget - 1, budget).is_some());
        assert!(disk_error(RESERVE + budget, budget).is_none());
    }

    #[test]
    fn video_transcode_needs_more_than_its_poster() {
        let src = 200 * MIB;
        assert_eq!(render_budget(true, false, src), 400 * MIB);
        assert_eq!(render_budget(true, true, src), 8 * MIB);
        assert_eq!(render_budget(true, false, 1), 64 * MIB);
        assert_eq!(render_budget(true, false, u64::MAX), u64::MAX);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn read_volume_capacity_without_opening_any_media() {
        let directory = std::env::temp_dir();
        assert!(available_bytes(&directory).is_ok());
        assert!(!source_is_dataless(&directory.metadata().unwrap()));
    }
}
