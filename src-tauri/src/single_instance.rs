//! One macOS GUI per Cull family, including builds with an isolated preview database.
//! Keep the installed version's socket name and wire format so older Cull builds
//! recognize a new preview as the existing instance (and vice versa).
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const ENDPOINT: &str = "/tmp/com_glebkalinin_cull_si.sock";
const OLD_PREVIEW_ENDPOINT: &str = "/tmp/com_glebkalinin_cull_rafpreview_si.sock";

pub(crate) struct Primary {
    _lock: File,
    listener: UnixListener,
}

fn forward(path: &Path, request: &[u8]) -> io::Result<bool> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !metadata.file_type().is_socket() || metadata.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unexpected instance endpoint",
        ));
    }
    let mut stream = match UnixStream::connect(path) {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            return Ok(false)
        }
        Err(e) => return Err(e),
    };
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(request)?;
    Ok(true)
}

impl Primary {
    pub(crate) fn claim(identifier: &str) -> io::Result<Option<Self>> {
        // The combined test app must be usable alongside installed Cull.
        let develop = identifier == "com.glebkalinin.cull.develop";
        let combined = identifier == "com.glebkalinin.cull.combined";
        let smoke = std::env::var_os("CULL_NATIVE_SMOKE_ACTIVE").is_some();
        let path = if smoke {
            // The packaged smoke test already runs under a disposable HOME.
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            std::env::var_os("HOME").hash(&mut hash);
            PathBuf::from(format!("/tmp/cull_smoke_{:016x}.sock", hash.finish()))
        } else if develop {
            PathBuf::from("/tmp/com_glebkalinin_cull_develop_si.sock")
        } else if combined {
            PathBuf::from("/tmp/com_glebkalinin_cull_combined_si.sock")
        } else {
            PathBuf::from(ENDPOINT)
        };
        #[cfg(cull_native_smoke)]
        let path = if crate::recovery_smoke::active() {
            crate::recovery_smoke::profile(identifier)?.join("instance.sock")
        } else {
            path
        };
        let cwd = std::env::current_dir()?.to_string_lossy().into_owned();
        let args = std::env::args().collect::<Vec<_>>();
        let request = format!("{cwd}\0\0{}", args.join("\0"));
        // Old releases focus their window for any decoded notification. Probe
        // their socket without dispatching a request: their UTF-8 reader and
        // ours both ignore this byte. Only manual starts send launch arguments.
        let payload = if crate::is_background_instance_request(&args) {
            &[0xff][..]
        } else {
            request.as_bytes()
        };
        let legacy = (!smoke && !combined && !develop).then_some(Path::new(OLD_PREVIEW_ENDPOINT));
        Self::claim_at(&path, legacy, payload)
    }

    fn claim_at(path: &Path, legacy: Option<&Path>, request: &[u8]) -> io::Result<Option<Self>> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path.with_extension("lock"))?;
        let meta = lock.metadata()?;
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unexpected instance lock",
            ));
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let got_lock =
                unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
            if !got_lock {
                let err = io::Error::last_os_error();
                if err.kind() != io::ErrorKind::WouldBlock {
                    return Err(err);
                }
            }
            if forward(path, request)?
                || match legacy {
                    Some(legacy) => forward(legacy, request)?,
                    None => false,
                }
            {
                return Ok(None);
            }
            if got_lock {
                // A failed probe under the family lock means a previous process
                // left the socket behind (e.g. after Force Quit).
                match fs::remove_file(path) {
                    Ok(()) => (),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e),
                }
                let listener = UnixListener::bind(path)?;
                fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
                return Ok(Some(Self {
                    _lock: lock,
                    listener,
                }));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Cull is already starting",
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    pub(crate) fn listen(self, mut on_request: impl FnMut(Vec<String>, String) + Send + 'static) {
        std::thread::spawn(move || {
            // The lock must stay alive for the lifetime of the GUI.
            let Self { _lock, listener } = self;
            for stream in listener.incoming().flatten() {
                let mut uid = 0;
                let mut gid = 0;
                if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0
                    || uid != unsafe { libc::geteuid() }
                    || stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .is_err()
                {
                    continue;
                }
                let mut request = String::new();
                if stream
                    .take(256 * 1024 + 1)
                    .read_to_string(&mut request)
                    .is_err()
                {
                    continue;
                }
                if request.len() > 256 * 1024 {
                    continue;
                }
                if let Some((cwd, args)) = request.split_once("\0\0") {
                    on_request(
                        args.split('\0').map(str::to_owned).collect(),
                        cwd.to_owned(),
                    );
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn concurrent_starts_keep_one_owner_and_forward_arguments() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("cull.sock");
        let start = Arc::new(Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    Primary::claim_at(&path, None, b"/tmp\0\0cull\0sample.raf").unwrap()
                })
            })
            .collect();
        let mut owners: Vec<_> = threads
            .into_iter()
            .filter_map(|task| task.join().unwrap())
            .collect();
        assert_eq!(owners.len(), 1);
        let owner = owners.pop().unwrap();
        for _ in 0..7 {
            let (mut stream, _) = owner.listener.accept().unwrap();
            let mut s = Vec::new();
            stream.read_to_end(&mut s).unwrap();
            assert_eq!(s, b"/tmp\0\0cull\0sample.raf");
        }

        // Stale socket after an unclean exit must not block a new Cull.
        drop(owner);
        assert!(Primary::claim_at(&path, None, b"").unwrap().is_some());
    }

    #[test]
    fn existing_old_preview_receives_launch_without_creating_new_owner() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let main = dir.path().join("main.sock");
        let old_preview = dir.path().join("preview.sock");
        let legacy = UnixListener::bind(&old_preview).unwrap();
        assert!(
            Primary::claim_at(&main, Some(&old_preview), b"/tmp\0\0cull")
                .unwrap()
                .is_none()
        );
        assert!(!main.exists());
        let (mut stream, _) = legacy.accept().unwrap();
        let mut received = String::new();
        stream.read_to_string(&mut received).unwrap();
        assert_eq!(received, "/tmp\0\0cull");
    }

    #[test]
    fn background_probe_is_not_a_legacy_activation() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("cull.sock");
        let legacy = UnixListener::bind(&path).unwrap();
        assert!(Primary::claim_at(&path, None, &[0xff]).unwrap().is_none());
        let (mut stream, _) = legacy.accept().unwrap();
        let err = stream.read_to_string(&mut String::new()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
