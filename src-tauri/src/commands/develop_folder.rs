// One child directory beneath the user-selected export root. The existing
// encoders still write exclusively to a private staging directory on that volume.
use std::path::Path;
pub(super) fn export_in(
    root: &Path,
    folder: Option<&str>,
    name: &str,
    ext: &str,
    save: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<String, String> {
    let Some(child) = folder.filter(|s| !s.is_empty()) else {
        return save(root);
    };
    for s in [name, child, ext] {
        if s.trim().is_empty()
            || s.trim() != s
            || s.len() > 160
            || s.starts_with('.')
            || s.contains(['/', '\\', ':'])
            || s.chars().any(char::is_control)
        {
            return Err("Invalid file or folder name".into());
        }
    }
    if !matches!(ext, "jpg" | "tif" | "png") {
        return Err("Invalid extension".into());
    }
    #[cfg(not(target_os = "macos"))]
    return Err("Subfolders require macOS".into());
    #[cfg(target_os = "macos")]
    {
        use std::{
            ffi::CString,
            fs::OpenOptions,
            os::unix::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawFd},
        };
        let dir = root.join(child);
        let file = format!("{name}.{ext}");
        let dest = dir.join(&file);
        let err = |e: std::io::Error| e.to_string();
        if let Ok(meta) = dir.symlink_metadata() {
            if !meta.is_dir() {
                return Err("Choose a real subfolder, not a file or link".into());
            }
            if dest.symlink_metadata().is_ok() {
                return Err("Name taken. Choose another copy name.".into());
            }
        }
        let stage = tempfile::tempdir_in(root).map_err(err)?;
        let result = save(stage.path())?;
        let source = stage.path().join(&file);
        let source_c = CString::new(source.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let file_c = CString::new(file).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::create_dir(&dir) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(err(e));
            }
        }
        let parent = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(&dir)
            .map_err(err)?;
        // linkat publishes the complete file with exclusive creation. A competing
        // writer cannot replace it, nor can a substituted symlink redirect it.
        let rc = unsafe {
            libc::linkat(
                libc::AT_FDCWD,
                source_c.as_ptr(),
                parent.as_raw_fd(),
                file_c.as_ptr(),
                0,
            )
        };
        if rc != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Name taken. Choose another copy name.".into()
            } else {
                err(e)
            });
        }
        Ok(result.replacen(&*source.to_string_lossy(), &dest.to_string_lossy(), 1))
    }
}

#[test]
#[cfg(target_os = "macos")]
fn safe_export_folder() {
    use std::{fs, os::unix::fs::symlink};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let publish = |s: &str| {
        export_in(dir, Some(s), "frame", "jpg", |out| {
            let p = out.join("frame.jpg");
            fs::write(&p, b"photo").unwrap();
            Ok(format!("{} · 8 × 8", p.display()))
        })
    };
    let result = publish("Portraits").unwrap();
    let dest = dir.join("Portraits/frame.jpg");
    assert_eq!(result, format!("{} · 8 × 8", dest.display()));
    fs::write(&dest, b"protected").unwrap();
    assert!(publish("Portraits").is_err());
    assert_eq!(fs::read(dest).unwrap(), b"protected");
    symlink(dir, dir.join("Link")).unwrap();
    for invalid in ["..", "../escape", "a/b", "a:b", "Link", ".hidden", "a\\b"] {
        assert!(publish(invalid).is_err())
    }
    assert!(!dir.join("frame.jpg").exists());
    assert!(export_in(dir, Some("New"), "frame", "jpg", |_| Err("Failed".into())).is_err());
    assert!(!dir.join("New").exists());
}
