// One disposable packet per renderer. Never used for exports or linear RAW.
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
const MIB: u64 = 1024 * 1024;

pub(crate) struct Packet(PathBuf, [u8; 32]);
impl Packet {
    pub fn new(dir: Option<&Path>, source: &Path, renderer: &str, lens: bool) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let mut hash = Sha256::new();
        hash.update(b"preview-v1");
        hash.update(renderer);
        hash.update([lens as u8]);
        hash.update(source.as_os_str().as_encoded_bytes());
        for m in [
            source.metadata().ok()?,
            std::env::current_exe().ok()?.metadata().ok()?,
            Path::new("/System/Library/CoreServices/SystemVersion.plist")
                .metadata()
                .ok()?,
        ] {
            for n in [
                m.dev(),
                m.ino(),
                m.len(),
                m.mtime() as u64,
                m.mtime_nsec() as u64,
                m.ctime() as u64,
                m.ctime_nsec() as u64,
            ] {
                hash.update(n.to_le_bytes());
            }
        }
        Some(Self(
            dir?.join("RAF-previews").join(renderer),
            hash.finalize().into(),
        ))
    }
    fn limit(&self) -> u64 {
        if self.0.ends_with("sensor") {
            96 * MIB
        } else {
            16 * MIB
        }
    }
    // A header match only suppresses speculative startup. Actual reads always
    // verify the complete payload before returning bytes to the webview.
    pub fn matches_header(&self) -> bool {
        let mut key = [0; 32];
        std::fs::File::open(&self.0)
            .and_then(|mut f| f.read_exact(&mut key))
            .is_ok()
            && key == self.1
    }
    pub fn read(&self) -> Option<Vec<u8>> {
        let mut file = std::fs::File::open(&self.0).ok()?;
        let mut header = [0; 64];
        file.read_exact(&mut header).ok()?;
        if header[..32] != self.1 {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(self.limit() + 1).read_to_end(&mut bytes).ok()?;
        if bytes.is_empty()
            || bytes.len() as u64 > self.limit()
            || Sha256::digest(&bytes)[..] != header[32..]
        {
            return None;
        }
        Some(bytes)
    }
    pub fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.len() as u64 > self.limit() {
            return Ok(());
        }
        let dir = self.0.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&self.1)?;
        file.write_all(&Sha256::digest(bytes))?;
        file.write_all(bytes)?;
        file.persist(&self.0)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_stale_and_corrupt_packets() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("test.raf");
        std::fs::write(&source, b"abc").unwrap();
        let cache = |lens| Packet::new(Some(dir.path()), &source, "apple", lens).unwrap();
        let p = cache(false);
        p.write(b"pixels").unwrap();
        assert_eq!(p.read().unwrap(), b"pixels");
        assert!(cache(true).read().is_none());
        std::fs::write(&source, b"xyz").unwrap();
        assert!(cache(false).read().is_none());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p.0)
            .unwrap()
            .write_all(b"!")
            .unwrap();
        assert!(p.read().is_none());
    }
}
