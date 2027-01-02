//! Only compiled in the packaged macOS smoke build. Never point at a user catalog.
use crate::db_core::{db::Database, thumbnails};
use rusqlite::params;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, ReadBuf};

pub fn active() -> bool {
    env::var_os("CULL_RECOVERY_DISCONNECT").is_some()
}

pub fn profile(identifier: &str) -> std::io::Result<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let support = home.join("Library/Application Support");
    let data = support.join(identifier);

    let meta = fs::symlink_metadata(&home)?;
    if home.parent() != Some(Path::new("/private/tmp"))
        || !home
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with("rd-")
        || !meta.is_dir()
        || meta.mode() & 0o077 != 0
        || meta.uid() != unsafe { libc::geteuid() }
        || env::var_os("CULL_NATIVE_SMOKE_ACTIVE").is_none()
        || identifier != "com.glebkalinin.cull.interaction-smoke"
        || data.try_exists()?
        || support.canonicalize()? != support
    {
        return Err(std::io::Error::other(
            "Recovery smoke needs an empty private profile",
        ));
    }
    Ok(home)
}

pub fn seed(db: &Database, data: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let root = data.join("archive");
    let old = data.join("unmounted");
    fs::create_dir_all(root.join("found"))?;
    db.set_setting("recovery_disconnect_smoke", "1")?;
    let c = db.conn.lock();
    c.execute(
        "INSERT INTO referenced_sources(id,display_name,last_mount_path,source_kind,last_seen_at,offline_at)
         VALUES ('old','Travel',?1,'folder','2026-01-01','2026-01-02'),
                ('new','Archive',?2,'folder','2026-01-02',NULL)",
        params![old.to_str(),root.to_str()],
    )?;
    for (id, source, color) in [
        ("anchor", "new", [30u8, 100, 170]),
        ("sunrise", "old", [220, 90, 45]),
    ] {
        let photo = root.join(format!("found/{id}.jpg"));
        image::RgbImage::from_pixel(320, 200, image::Rgb(color)).save(&photo)?;
        let cached = thumbnails::generate_thumbnail(&photo, data, id)?;
        if !cached.is_file() {
            return Err("Missing fixture thumbnail".into());
        }
        let bytes = fs::read(&photo)?;
        c.execute(
            "INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at)
             VALUES(?1,?2,320,200,'jpg',?3,'2026-01-01','2026-01-01')",
            params![id, hex::encode(Sha256::digest(&bytes)),bytes.len() as i64])?;
        let missing = source == "old";
        let relative = format!("{}/{id}.jpg", if missing { "shoot" } else { "found" });
        let path = if missing { old.join(&relative) } else { photo };
        c.execute(
            "INSERT INTO image_files(id,image_id,path,last_seen_at,missing_at,library_member)
             VALUES('file_'||?1,?1,?2,'2026-01-01',?3,0)",
            params![id, path.to_str(), missing.then_some("2026-01-02")],
        )?;
        c.execute(
            "INSERT INTO referenced_files(source_id,image_file_id,relative_path) VALUES(?1,'file_'||?2,?3)",
            params![source,id,relative])?;
    }
    c.execute_batch(
        "INSERT INTO media_assets(id,media_type,primary_image_id,sha256_hash,format,file_size,created_at,imported_at)
         SELECT 'asset_'||id,'image',id,sha256_hash,format,file_size,created_at,imported_at FROM images;
         INSERT INTO media_files(id,media_asset_id,path,last_seen_at,missing_at)
         SELECT 'mf_'||id,'asset_'||image_id,path,last_seen_at,missing_at FROM image_files;")?;
    Ok(())
}

// The driver releases the worker only after the socket has reached EOF and
// an independent reader has verified the pre-commit state. Timeout rolls back.
pub fn before_commit(phase: &str) -> Result<(), String> {
    if !active() {
        return Ok(());
    }
    let release = PathBuf::from(env::var("HOME").unwrap()).join(format!("{phase}.go"));
    eprintln!("RECOVERY_WAIT {phase}");
    let start = Instant::now();
    while !release.is_file() {
        if start.elapsed() > Duration::from_secs(15) {
            return Err("Recovery smoke gate timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

// The server's ordinary disconnect log waits for handlers to finish.
pub struct ObserveEof<T>(pub T);
impl<T: AsyncRead + Unpin> AsyncRead for ObserveEof<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let room = buf.remaining();
        let result = Pin::new(&mut self.0).poll_read(cx, buf);
        if room > 0 && room == buf.remaining() && matches!(result, Poll::Ready(Ok(()))) && active()
        {
            eprintln!("RECOVERY_EOF");
        }
        result
    }
}
