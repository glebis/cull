//! Locate changes only catalog links. Never walk or require the old folder.
pub(crate) mod local_mcp;
use super::undo::{self, ActionManager};
use crate::db_core::{db::Database, models::UndoRecord};
use crate::mounted_sources::{MountedSourceProvider, PlatformMountedSourceProvider};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const STALE: &str = "The catalog or volume changed. Preview the folder again.";
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Request {
    from: String,
    folder: String,
    to: String,
    destination: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
struct Source {
    id: String,
    volume: Option<String>,
    root: Option<PathBuf>,
    kind: String,
    offline: Option<String>,
}

fn source(c: &Connection, id: &str) -> Result<Source, String> {
    c.query_row("SELECT platform_volume_id,last_mount_path,source_kind,offline_at FROM referenced_sources WHERE id=?1",[id],|r| Ok(Source {
        id:id.into(), volume:r.get(0)?, root:r.get::<_,Option<String>>(1)?.map(PathBuf::from), kind:r.get(2)?,offline:r.get(3)?
    })).map_err(err)
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Hash, Copy, Clone, Debug)]
struct Identity(u64, u64);

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Result<Identity, String> {
    use std::os::unix::fs::MetadataExt;
    Ok(Identity(meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_: &fs::Metadata) -> Result<Identity, String> {
    Err("Volume verification unavailable on this platform".into())
}

impl Source {
    fn verify(&self) -> Result<Identity, String> {
        let root = self.root.as_ref().ok_or(STALE)?;
        if self.offline.is_some()
            || !root.is_absolute()
            || !root.is_dir()
            || root.canonicalize().map_err(err)? != *root
        {
            return Err(STALE.into());
        }
        if self.kind != "folder" || self.volume.is_some() {
            let volume = self
                .volume
                .as_deref()
                .filter(|v| !v.is_empty())
                .ok_or("Cannot verify volume ID")?;
            let mounts = PlatformMountedSourceProvider.list_mounted_sources()?;
            let mut matching = mounts
                .iter()
                .filter(|m| m.platform_volume_id.as_deref() == Some(volume));
            if matching.next().map(|m| &m.mount_path) != Some(root) || matching.next().is_some() {
                return Err(STALE.into());
            }
        }
        identity(&root.metadata().map_err(err)?)
    }
}

fn relative(s: &str) -> Result<&str, String> {
    if !s.is_empty()
        && (s.contains(['\\', '\0'])
            || s.split('/').any(|p| matches!(p, "" | "." | ".."))
            || Path::new(s).is_absolute())
    {
        return Err("Expected a relative folder without traversal".into());
    }
    Ok(s)
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
struct Mirror {
    asset: String,
    image: String,
    path: String,
    seen: String,
    missing: Option<String>,
    size: Option<i64>,
    mtime: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
struct Link {
    mirror: Option<Mirror>,
    file: String,
    image: String,
    hash: String,
    relative: String,
    path: String,
    missing: Option<String>,
    member: bool,
    seen: String,
    size: Option<i64>,
    mtime: Option<String>,
}

const LINKS: &str = "SELECT f.id,f.image_id,i.sha256_hash,r.relative_path,f.path,f.missing_at,
    f.library_member,f.last_seen_at,f.last_seen_size,f.last_seen_mtime,
    m.media_asset_id,a.primary_image_id,m.path,m.last_seen_at,m.missing_at,m.last_seen_size,m.last_seen_mtime
    FROM referenced_files r JOIN image_files f ON f.id=r.image_file_id JOIN images i ON i.id=f.image_id
    LEFT JOIN media_files m ON m.id='mf_'||f.id LEFT JOIN media_assets a ON a.id=m.media_asset_id
    WHERE r.source_id=?1";

fn link(r: &rusqlite::Row) -> rusqlite::Result<Link> {
    let mirror = match r.get::<_, Option<String>>(10)? {
        None => None,
        Some(asset) => Some(Mirror {
            asset,
            image: r.get(11)?,
            path: r.get(12)?,
            seen: r.get(13)?,
            missing: r.get(14)?,
            size: r.get(15)?,
            mtime: r.get(16)?,
        }),
    };
    Ok(Link {
        mirror,
        file: r.get(0)?,
        image: r.get(1)?,
        hash: r.get(2)?,
        relative: r.get(3)?,
        path: r.get(4)?,
        missing: r.get(5)?,
        member: r.get(6)?,
        seen: r.get(7)?,
        size: r.get(8)?,
        mtime: r.get(9)?,
    })
}

#[derive(Serialize, PartialEq)]
struct Catalog {
    from: Source,
    to: Source,
    files: Vec<Link>,
}

fn catalog(c: &Connection, q: &Request) -> Result<Catalog, String> {
    relative(&q.folder)?;
    relative(&q.destination)?;
    let mut stmt = c
        .prepare(&format!(
            "{LINKS} AND (?2='' OR substr(r.relative_path,1,length(?2)+1)=?2||'/') ORDER BY f.id"
        ))
        .map_err(err)?;
    let files = stmt
        .query_map(params![q.from, q.folder], link)
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(err)?;
    Ok(Catalog {
        from: source(c, &q.from)?,
        to: source(c, &q.to)?,
        files,
    })
}

// Check both namespaces. An ordinary library file can own a path without
// having a referenced_files entry. Never use INSERT OR REPLACE here.
fn vacant(c: &Connection, src: &Source, l: &Link) -> Result<(), String> {
    let occupied:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM image_files WHERE path=?1 AND id<>?2)
        OR EXISTS(SELECT 1 FROM media_files WHERE path=?1 AND id<>('mf_'||?2))
        OR EXISTS(SELECT 1 FROM referenced_files WHERE source_id=?3 AND relative_path=?4 AND image_file_id<>?2)",
        params![l.path,l.file,src.id,l.relative],|r| r.get(0)).map_err(err)?;
    if occupied {
        return Err(format!("Already cataloged: {}", l.relative));
    }
    Ok(())
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
struct State {
    source: Source,
    root: Option<Identity>,
    links: Vec<Link>,
}

#[derive(Serialize)]
pub struct Preview {
    token: String,
    matched: Vec<String>,
    conflicts: Vec<String>,
    missing: Vec<String>,
}

struct Plan {
    preview: Preview,
    catalog: Catalog,
    before: State,
    after: State,
    checks: Vec<Check>,
}

fn checked_path(
    path: &Path,
    root: &Path,
    device: Identity,
) -> Result<(Identity, fs::Metadata), String> {
    if !path.starts_with(root) || path.canonicalize().map_err(err)? != path {
        return Err(format!("Unsafe path: {}", path.display()));
    }
    let meta = path.metadata().map_err(err)?;
    let id = identity(&meta)?;
    if id.0 != device.0 {
        return Err(STALE.into());
    }
    Ok((id, meta))
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct Stamp {
    id: Identity,
    size: u64,
    multiple: bool,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}

fn stamp(meta: &fs::Metadata) -> Result<Stamp, String> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Stamp {
        id: identity(meta)?,
        size: meta.len(),
        #[cfg(unix)]
        multiple: meta.nlink() > 1,
        #[cfg(not(unix))]
        multiple: true,
        modified: meta.modified().map_err(err)?,
        #[cfg(unix)]
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}

#[derive(Serialize)]
struct Check {
    path: PathBuf,
    file: String,
    stamp: Stamp,
}

// Check physical aliases as well as the two indexed catalog keys. This
// catches case and normalization aliases on macOS and distinct hard links.
fn verify_targets(c: &Connection, state: &State, checks: &[Check]) -> Result<(), String> {
    let device = state.source.verify()?;
    if Some(device) != state.root {
        return Err(STALE.into());
    }
    let root = state.source.root.as_ref().ok_or(STALE)?;
    let mut owners = HashMap::new();
    for check in checks {
        let (id, meta) = checked_path(&check.path, root, device)?;
        if stamp(&meta)? != check.stamp || owners.insert(id, &check.file).is_some() {
            return Err(format!(
                "Changed or duplicate target: {}",
                check.path.display()
            ));
        }
    }
    if checks.is_empty() {
        return Ok(());
    }
    // Avoid probing unrelated offline media for ordinary single-link files.
    // Case and normalization aliases may still name the same inode.
    let folded: HashSet<_> = checks
        .iter()
        .map(|ch| ch.path.to_string_lossy().to_lowercase())
        .collect();
    let multiple = checks.iter().any(|ch| ch.stamp.multiple);
    let mut stmt = c
        .prepare(
            "SELECT id,path FROM image_files UNION ALL
         SELECT CASE WHEN substr(id,1,3)='mf_' THEN substr(id,4) END,path FROM media_files",
        )
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let path: String = row.get(1).map_err(err)?;
        if !multiple && path.is_ascii() && !folded.contains(&path.to_lowercase()) {
            continue;
        }
        if let Ok(meta) = fs::metadata(&path) {
            if let Some(owner) = owners.get(&identity(&meta)?) {
                if Some(owner.as_str()) != row.get::<_, Option<String>>(0).map_err(err)?.as_deref()
                {
                    return Err(format!("Already cataloged: {path}"));
                }
            }
        }
    }
    Ok(())
}

fn digest(
    path: &Path,
    meta: &fs::Metadata,
    file: &str,
    checks: &mut Vec<Check>,
) -> Result<String, String> {
    use std::io::Read;
    let initial = stamp(meta)?;
    let mut f = fs::File::open(path).map_err(err)?;
    if stamp(&f.metadata().map_err(err)?)? != initial {
        return Err(STALE.into());
    }
    let mut h = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = f.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    if stamp(&f.metadata().map_err(err)?)? != initial {
        return Err(STALE.into());
    }
    checks.push(Check {
        path: path.to_owned(),
        file: file.to_owned(),
        stamp: initial,
    });
    Ok(hex::encode(h.finalize()))
}

fn plan(db: &Database, q: &Request) -> Result<Plan, String> {
    let cat = catalog(&db.conn.lock(), q)?;
    plan_for_catalog(db, q, cat)
}

fn plan_for_catalog(db: &Database, q: &Request, cat: Catalog) -> Result<Plan, String> {
    let device = cat.to.verify()?;
    let root = cat.to.root.as_ref().ok_or(STALE)?;
    let folder = root.join(&q.destination);
    let (directory, meta) = checked_path(&folder, root, device)?;
    if !meta.is_dir() {
        return Err("Select a folder".into());
    }
    let old = if cat.from.offline.is_some()
        || cat
            .from
            .root
            .as_ref()
            .is_none_or(|p| !p.try_exists().unwrap_or(true))
    {
        None
    } else {
        Some(cat.from.verify()?)
    };
    let mut before = State {
        source: cat.from.clone(),
        root: old,
        links: vec![],
    };
    let mut after = State {
        source: cat.to.clone(),
        root: Some(device),
        links: vec![],
    };
    let mut preview = Preview {
        token: String::new(),
        matched: vec![],
        conflicts: vec![],
        missing: vec![],
    };
    let mut targets = HashSet::new();
    let mut identities = vec![];
    let mut checks = vec![];
    for file in &cat.files {
        if file
            .mirror
            .as_ref()
            .is_some_and(|m| m.path != file.path || m.image != file.image)
        {
            return Err(format!(
                "Media link differs from image file: {}",
                file.relative
            ));
        }
        let original = Path::new(relative(&file.relative)?);
        if original.as_os_str().is_empty()
            || cat
                .from
                .root
                .as_ref()
                .is_some_and(|p| p.join(original) != Path::new(&file.path))
        {
            return Err(STALE.into());
        }
        let suffix = original.strip_prefix(&q.folder).map_err(err)?;
        let path = folder.join(suffix);
        let mut next = file.clone();
        next.path = path.to_str().ok_or(STALE)?.into();
        next.relative = path
            .strip_prefix(root)
            .map_err(err)?
            .to_str()
            .ok_or(STALE)?
            .into();
        if path == Path::new(&file.path) && cat.from.id == cat.to.id {
            return Err("Choose a different destination".into());
        }
        // Recovery must leave a vacant slot for undo. A legacy media record
        // with a noncanonical ID can own the old path without joining LINKS.
        vacant(&db.conn.lock(), &cat.from, file)?;
        vacant(&db.conn.lock(), &cat.to, &next)?;
        if !path.try_exists().map_err(err)? {
            preview.missing.push(file.relative.clone());
            continue;
        }
        let (id, meta) = checked_path(&path, &folder, device)?;
        if !meta.is_file() || !targets.insert(id) {
            return Err(format!("Unsafe or duplicate target: {}", next.relative));
        }
        let hash = digest(&path, &meta, &file.file, &mut checks)?;
        identities.push((id, hash.clone()));
        if hash != file.hash {
            preview.conflicts.push(file.relative.clone());
            continue;
        }
        next.missing = None;
        next.size = Some(i64::try_from(meta.len()).map_err(err)?);
        next.mtime =
            Some(chrono::DateTime::<chrono::Utc>::from(meta.modified().map_err(err)?).to_rfc3339());
        if let Some(m) = &mut next.mirror {
            m.path.clone_from(&next.path);
            m.missing = None;
            m.size = next.size;
            m.mtime.clone_from(&next.mtime);
        }
        preview.matched.push(file.relative.clone());
        before.links.push(file.clone());
        after.links.push(next);
    }
    verify_targets(&db.conn.lock(), &after, &checks)?;
    // Browsing updates last_seen_at without changing identity. Preserve
    // the latest timestamp in the journal but exclude it from the token.
    let mut stable = cat.files.clone();
    for l in &mut stable {
        l.seen.clear();
        if let Some(m) = &mut l.mirror {
            m.seen.clear()
        }
    }
    let bytes = serde_json::to_vec(&(
        q, &cat.from, &cat.to, old, device, stable, directory, identities, &checks,
    ))
    .map_err(err)?;
    preview.token = hex::encode(Sha256::digest(bytes));
    Ok(Plan {
        preview,
        catalog: cat,
        checks,
        before,
        after,
    })
}

pub fn preview(db: &Database, q: &Request) -> Result<Preview, String> {
    Ok(plan(db, q)?.preview)
}

fn write(c: &Connection, state: &State) -> Result<(), String> {
    for l in &state.links {
        vacant(c, &state.source, l)?;
        let n = c
            .execute(
                "UPDATE referenced_files SET source_id=?1,relative_path=?2 WHERE image_file_id=?3",
                params![state.source.id, l.relative, l.file],
            )
            .map_err(err)?;
        let m=c.execute("UPDATE image_files SET path=?1,missing_at=?2,last_seen_at=?3,last_seen_size=?4,last_seen_mtime=?5 WHERE id=?6 AND image_id=?7",
        params![l.path,l.missing,l.seen,l.size,l.mtime,l.file,l.image]).map_err(err)?;
        if let Some(mirror) = &l.mirror {
            let updated = c
                .execute(
                    "UPDATE media_files SET path=?1,missing_at=?2,last_seen_at=?3,
                last_seen_size=?4,last_seen_mtime=?5 WHERE id='mf_'||?6 AND media_asset_id=?7",
                    params![
                        mirror.path,
                        mirror.missing,
                        mirror.seen,
                        mirror.size,
                        mirror.mtime,
                        l.file,
                        mirror.asset
                    ],
                )
                .map_err(err)?;
            if updated != 1 {
                return Err(STALE.into());
            }
        }
        if n != 1 || m != 1 {
            return Err(STALE.into());
        }
    }
    Ok(())
}

pub fn apply(
    db: &Database,
    manager: &ActionManager,
    q: &Request,
    token: &str,
) -> Result<usize, String> {
    let p = plan(db, q)?;
    if token != p.preview.token || p.after.links.is_empty() {
        return Err(STALE.into());
    }
    commit_plan(db, manager, q, p).map(|(count, _)| count)
}

fn commit_plan(
    db: &Database,
    manager: &ActionManager,
    q: &Request,
    mut p: Plan,
) -> Result<(usize, String), String> {
    let _operation = manager.operation.lock().unwrap();
    let mut c = db.conn.lock();
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let latest = catalog(&tx, q)?;
    let seen: HashMap<_, _> = latest.files.iter().map(|l| (&l.file, l)).collect();
    for l in p.catalog.files.iter_mut().chain(&mut p.before.links) {
        let current = seen.get(&l.file).ok_or(STALE)?;
        l.seen.clone_from(&current.seen);
        if let (Some(m), Some(cur)) = (&mut l.mirror, &current.mirror) {
            m.seen.clone_from(&cur.seen)
        }
    }
    if latest != p.catalog {
        return Err(STALE.into());
    }
    let now = chrono::Utc::now().to_rfc3339();
    for l in &mut p.after.links {
        l.seen.clone_from(&now);
        if let Some(m) = &mut l.mirror {
            m.seen.clone_from(&now)
        }
    }
    let count = p.after.links.len();
    let ids = p
        .after
        .links
        .iter()
        .map(|l| l.image.as_str())
        .collect::<Vec<_>>()
        .join(",");
    for original in &p.before.links {
        vacant(&tx, &p.before.source, original)?;
    }
    verify_targets(&tx, &p.after, &p.checks)?;
    undo::truncate_redo(&tx)?;
    write(&tx, &p.after)?;
    let record_id = uuid::Uuid::new_v4().to_string();
    tx.execute("INSERT INTO undo_records(id,action_type,label,before_json,after_json,affected_image_ids,created_at)
        VALUES(?1,'locate_folder',?2,?3,?4,?5,?6)",params![record_id,format!("Locate folder ({count} files)"),serde_json::to_string(&p.before).map_err(err)?,serde_json::to_string(&p.after).map_err(err)?,ids,now]).map_err(err)?;
    #[cfg(cull_native_smoke)]
    crate::recovery_smoke::before_commit("apply")?;
    tx.commit().map_err(err)?;
    drop(c);
    let _ = db.prune_oldest_undo_records(manager.depth_limit());
    Ok((count, record_id))
}

pub(super) fn replay(
    db: &Database,
    record: &UndoRecord,
    cursor: Option<i64>,
    next: Option<i64>,
    redo: bool,
) -> Result<(), String> {
    let mut before: State = serde_json::from_str(&record.before_json).map_err(err)?;
    // Never restore a fast-path fingerprint for an unverified original.
    // Normalize identically for undo and redo, retaining the actual before
    // values in the journal. Missing/conflicting preview rows are untouched.
    for l in &mut before.links {
        if before.root.is_none()
            || l.missing.is_some()
            || !Path::new(&l.path).try_exists().map_err(err)?
        {
            l.size = None;
            l.mtime = None;
            if let Some(m) = &mut l.mirror {
                m.size = None;
                m.mtime = None;
            }
        }
    }
    let after: State = serde_json::from_str(&record.after_json).map_err(err)?;
    let (expected, target) = if redo {
        (&before, &after)
    } else {
        (&after, &before)
    };
    if expected.links.is_empty() || expected.links.len() != target.links.len() {
        return Err(STALE.into());
    }
    for state in [&before, &after] {
        if source(&db.conn.lock(), &state.source.id)? != state.source {
            return Err(STALE.into());
        }
        if let Some(id) = state.root {
            if state.source.verify()? != id {
                return Err(STALE.into());
            }
        }
    }
    let root = after.source.root.as_ref().ok_or(STALE)?;
    let mut targets = HashSet::new();
    let mut checks = vec![];
    let mut old_checks = vec![];
    for (a, b) in after.links.iter().zip(&before.links) {
        if a.file != b.file
            || a.image != b.image
            || a.hash != b.hash
            || root.join(relative(&a.relative)?) != Path::new(&a.path)
        {
            return Err(STALE.into());
        }
        let path = Path::new(&a.path);
        let (id, meta) = checked_path(path, root, after.root.ok_or(STALE)?)?;
        if !meta.is_file()
            || !targets.insert(id)
            || digest(path, &meta, &a.file, &mut checks)? != a.hash
        {
            return Err(STALE.into());
        }
        if let Some(old) = before.root {
            let path = Path::new(&b.path);
            if path.try_exists().map_err(err)? {
                let (_, meta) = checked_path(path, before.source.root.as_ref().ok_or(STALE)?, old)?;
                if !meta.is_file() || digest(path, &meta, &b.file, &mut old_checks)? != b.hash {
                    return Err(format!("Original changed: {}", b.relative));
                }
            }
        }
    }
    let mut c = db.conn.lock();
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(err)?;
    let current: Option<i64> = tx
        .query_row(
            "SELECT max(seq) FROM undo_records WHERE ?1 IS NULL OR seq<?1",
            [cursor],
            |r| r.get(0),
        )
        .map_err(err)?;
    if undo::position(&tx)? != cursor
        || (if redo { cursor } else { current }) != Some(record.seq)
        || source(&tx, &expected.source.id)? != expected.source
        || source(&tx, &target.source.id)? != target.source
    {
        return Err(STALE.into());
    }
    for l in &expected.links {
        let mut actual = tx
            .query_row(
                &format!("{LINKS} AND f.id=?2"),
                params![expected.source.id, l.file],
                link,
            )
            .map_err(err)?;
        // A normal browse refreshes this timestamp even for unchanged files.
        actual.seen.clone_from(&l.seen);
        if let (Some(m), Some(old)) = (&mut actual.mirror, &l.mirror) {
            m.seen.clone_from(&old.seen)
        }
        if actual != *l {
            return Err(format!("Catalog link changed: {}", l.relative));
        }
    }
    verify_targets(&tx, &after, &checks)?;
    if before.root.is_some() {
        verify_targets(&tx, &before, &old_checks)?;
    } else if before.source.root.as_ref().is_some_and(|p| p.exists())
        && (before.source.offline.is_none() || before.source.kind == "folder")
    {
        return Err(STALE.into());
    }
    write(&tx, target)?;
    undo::move_to(&tx, next)?;
    #[cfg(cull_native_smoke)]
    crate::recovery_smoke::before_commit("undo")?;
    tx.commit().map_err(err)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tempfile::TempDir;

    pub(super) fn fixture(count: usize) -> (TempDir, Database, Request, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let db = Database::open(&base.join("test.db")).unwrap();
        let root = base.join("connected");
        let target = root.join("found/nested");
        fs::create_dir_all(&target).unwrap();
        {
            let c = db.conn.lock();
            c.execute("INSERT INTO referenced_sources(id,display_name,last_mount_path,source_kind,last_seen_at,offline_at) VALUES ('old','Same',?1,'folder','then','offline'),('new','Same',?2,'folder','now',NULL)",params![base.join("unmounted").to_str(),root.to_str()]).unwrap();
            c.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at) VALUES('image',?1,1,1,'jpg',4,'then','then')",[hex::encode(Sha256::digest(b"same"))]).unwrap();
            c.execute("INSERT INTO media_assets(id,media_type,primary_image_id,sha256_hash,format,file_size,created_at,imported_at) SELECT 'asset','image',id,sha256_hash,format,file_size,created_at,imported_at FROM images",[]).unwrap();
            for i in 0..count {
                let name = format!(".{i}.jpg");
                fs::write(target.join(&name), b"same").unwrap();
                let rel = format!("shoot_%/nested/{name}");
                let id = format!("file{i}");
                c.execute("INSERT INTO image_files(id,image_id,path,last_seen_at,missing_at,library_member) VALUES(?1,'image',?2,'then','lost',0)",params![id,base.join("unmounted").join(&rel).to_str()]).unwrap();
                c.execute("INSERT INTO referenced_files(source_id,image_file_id,relative_path) VALUES ('old',?1,?2)",params![id,rel]).unwrap();
            }
        }
        db.conn.lock().execute("INSERT INTO media_files(id,media_asset_id,path,last_seen_at,missing_at) SELECT 'mf_'||id,'asset',path,'then','lost' FROM image_files",[]).unwrap();
        db.set_decision("image", "reject").unwrap();
        (
            dir,
            db,
            Request {
                from: "old".into(),
                to: "new".into(),
                folder: "shoot_%".into(),
                destination: "found".into(),
            },
            target,
        )
    }

    fn commit(db: &Database, q: &Request) -> usize {
        let token = preview(db, q).unwrap().token;
        apply(db, &ActionManager::new(), q, &token).unwrap()
    }

    #[test]
    fn four_matches_conflict_missing_and_offline_undo() {
        let (_dir, db, q, target) = fixture(6);
        fs::write(target.join(".4.jpg"), b"diff").unwrap();
        fs::rename(target.join(".5.jpg"), target.join("elsewhere")).unwrap();
        let p = preview(&db, &q).unwrap();
        assert_eq!(
            (p.matched.len(), p.conflicts.len(), p.missing.len()),
            (4, 1, 1)
        );
        let original = catalog(&db.conn.lock(), &q).unwrap().files;
        assert_eq!(apply(&db, &ActionManager::new(), &q, &p.token).unwrap(), 4);
        let c = db.conn.lock();
        let moved:i64=c.query_row("SELECT count(*) FROM referenced_files r JOIN image_files f ON f.id=r.image_file_id WHERE source_id='new' AND f.id IN ('file0','file1','file2','file3') AND f.image_id='image' AND missing_at IS NULL AND library_member=0",[],|r|r.get(0)).unwrap();
        assert_eq!(moved, 4);
        assert_eq!(catalog(&c, &q).unwrap().files, original[4..]);
        drop(c);
        ActionManager::new().undo(&db).unwrap().unwrap();
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files, original);
        assert_eq!(fs::read(target.join(".4.jpg")).unwrap(), b"diff");
    }

    #[test]
    fn every_copy_beyond_page_including_hidden_rejected_missing() {
        let (_dir, db, q, _) = fixture(257);
        assert_eq!(commit(&db, &q), 257);
        assert_eq!(db.count_undo_records().unwrap(), 1);
    }

    #[test]
    fn stale_content_occupied_path_and_occupied_relative_link() {
        let (_dir, db, q, target) = fixture(2);
        let token = preview(&db, &q).unwrap().token;
        let path = target.join(".0.jpg");
        fs::write(&path, b"diff").unwrap();
        assert!(apply(&db, &ActionManager::new(), &q, &token).is_err());
        fs::write(&path, b"same").unwrap();
        db.conn.lock().execute("INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES('other','image',?1,'then')",[path.to_str()]).unwrap();
        assert!(apply(&db, &ActionManager::new(), &q, &token).is_err());
        db.conn.lock().execute_batch("UPDATE image_files SET path='different' WHERE id='other';
            INSERT INTO referenced_files(source_id,image_file_id,relative_path) VALUES ('new','other','found/nested/.0.jpg');").unwrap();
        assert!(preview(&db, &q).is_err());
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 2);
        assert_eq!(db.count_undo_records().unwrap(), 0);
    }

    #[test]
    fn duplicate_physical_target_and_escape_are_blocked() {
        let (dir, db, mut q, target) = fixture(2);
        let path = target.join(".1.jpg");
        fs::rename(&path, dir.path().join("outside")).unwrap();
        fs::hard_link(target.join(".0.jpg"), &path).unwrap();
        assert!(preview(&db, &q).is_err());
        fs::rename(&path, target.join("other")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("outside"), &path).unwrap();
        assert!(preview(&db, &q).is_err());
        q.destination = "../outside".into();
        assert!(preview(&db, &q).is_err());
    }

    #[test]
    fn journal_and_cursor_failures_roll_back_every_mapping() {
        let (_dir, db, q, _) = fixture(3);
        let manager = ActionManager::new();
        let token = preview(&db, &q).unwrap().token;
        db.conn.lock().execute_batch("CREATE TRIGGER fail BEFORE INSERT ON undo_records BEGIN SELECT RAISE(ABORT,'journal'); END;").unwrap();
        assert!(apply(&db, &manager, &q, &token).is_err());
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 3);
        assert_eq!(db.count_undo_records().unwrap(), 0);
        db.conn.lock().execute_batch("DROP TRIGGER fail").unwrap();
        commit(&db, &q);
        db.conn.lock().execute_batch("CREATE TRIGGER fail BEFORE UPDATE ON undo_position BEGIN SELECT RAISE(ABORT,'cursor'); END;").unwrap();
        assert!(manager.undo(&db).is_err());
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 0);
        assert!(!manager.status(&db).can_redo);
    }

    #[test]
    fn reopen_undo_reopen_redo_and_truncate_branch() {
        let (dir, db, q, _) = fixture(2);
        commit(&db, &q);
        drop(db);
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        ActionManager::new().undo(&db).unwrap().unwrap();
        drop(db);
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let manager = ActionManager::new();
        assert!(manager.status(&db).can_redo);
        manager.redo(&db).unwrap().unwrap();
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 0);
        manager.undo(&db).unwrap();
        ActionManager::new()
            .execute(
                &db,
                undo::Action::SetRating {
                    image_id: "image".into(),
                    rating: 4,
                },
            )
            .unwrap();
        assert!(manager.redo(&db).unwrap().is_none());
        assert_eq!(db.count_undo_records().unwrap(), 1);
    }

    #[test]
    fn stale_mapping_remount_and_changed_content_block_replay() {
        let (_dir, db, q, target) = fixture(2);
        let m = ActionManager::new();
        commit(&db, &q);
        db.conn
            .lock()
            .execute_batch(
                "UPDATE referenced_sources SET platform_volume_id='different' WHERE id='new'",
            )
            .unwrap();
        assert!(m.undo(&db).is_err());
        db.conn.lock().execute_batch("UPDATE referenced_sources SET platform_volume_id=NULL WHERE id='new'; UPDATE image_files SET missing_at='again' WHERE id='file1'").unwrap();
        assert!(m.undo(&db).is_err());
        db.conn
            .lock()
            .execute_batch("UPDATE image_files SET missing_at=NULL WHERE id='file1'")
            .unwrap();
        m.undo(&db).unwrap().unwrap();
        fs::write(target.join(".1.jpg"), b"diff").unwrap();
        assert!(m.redo(&db).is_err());
        assert!(m.status(&db).can_redo);
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 2);
    }

    #[test]
    fn swap_after_hash_and_alias_occupancy_are_rejected() {
        let (dir, db, q, target) = fixture(2);
        let p = plan(&db, &q).unwrap();
        let file = target.join(".0.jpg");
        fs::rename(&file, target.join("moved")).unwrap();
        fs::write(&file, b"same").unwrap();
        assert!(commit_plan(&db, &ActionManager::new(), &q, p).is_err());
        let alias = dir.path().join("alias");
        fs::hard_link(&file, &alias).unwrap();
        db.conn.lock().execute("INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES('alias','image',?1,'now')",[alias.to_str()]).unwrap();
        assert!(preview(&db, &q).is_err());
        assert_eq!(db.count_undo_records().unwrap(), 0);
    }

    #[test]
    fn sibling_prefix_and_browse_timestamps_do_not_change_scope() {
        let (_dir, db, q, _) = fixture(3);
        db.conn.lock().execute_batch("UPDATE referenced_files SET relative_path='shoot_%-other/file' WHERE image_file_id='file2'").unwrap();
        let p = preview(&db, &q).unwrap();
        assert_eq!(p.matched.len(), 2);
        db.conn
            .lock()
            .execute_batch("UPDATE image_files SET last_seen_at='refreshed'")
            .unwrap();
        let manager = ActionManager::new();
        apply(&db, &manager, &q, &p.token).unwrap();
        db.conn
            .lock()
            .execute_batch("UPDATE image_files SET last_seen_at='browsed'")
            .unwrap();
        manager.undo(&db).unwrap().unwrap();
        manager.redo(&db).unwrap().unwrap();
    }

    #[test]
    fn legacy_media_owner_must_not_make_recovery_irreversible() {
        let (_dir, db, q, _) = fixture(1);
        let planned = plan(&db, &q).unwrap();
        db.conn.lock().execute("INSERT INTO media_files(id,media_asset_id,path,last_seen_at) SELECT 'other','asset',path,'then' FROM image_files WHERE id='file0'",[]).unwrap();
        assert!(preview(&db, &q).is_err());
        assert!(commit_plan(&db, &ActionManager::new(), &q, planned).is_err());
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 1);
        assert_eq!(db.count_undo_records().unwrap(), 0);
    }

    #[test]
    fn mirror_updates_and_occupancy_are_atomic() {
        let (_dir, db, q, target) = fixture(2);
        let manager = ActionManager::new();
        let token = preview(&db, &q).unwrap().token;
        db.conn.lock().execute_batch("CREATE TRIGGER fail BEFORE UPDATE ON media_files BEGIN SELECT RAISE(ABORT,'mirror'); END;").unwrap();
        assert!(apply(&db, &manager, &q, &token).is_err());
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files.len(), 2);
        assert_eq!(db.count_undo_records().unwrap(), 0);
        db.conn.lock().execute_batch("DROP TRIGGER fail").unwrap();
        commit(&db, &q);
        let check = || {
            let count:i64=db.conn.lock().query_row("SELECT count(*) FROM image_files f JOIN media_files m ON m.id='mf_'||f.id WHERE f.path=m.path AND f.missing_at IS m.missing_at AND f.last_seen_size IS m.last_seen_size AND f.last_seen_mtime IS m.last_seen_mtime",[],|r|r.get(0)).unwrap();
            assert_eq!(count, 2);
        };
        check();
        manager.undo(&db).unwrap().unwrap();
        check();
        manager.redo(&db).unwrap().unwrap();
        check();
        manager.undo(&db).unwrap().unwrap();
        db.conn.lock().execute("INSERT INTO media_files(id,media_asset_id,path,last_seen_at) VALUES('occupied','asset',?1,'now')",[target.join(".0.jpg").to_str()]).unwrap();
        assert!(manager.redo(&db).is_err());
        assert!(manager.status(&db).can_redo);
        check();
    }

    #[test]
    fn offline_undo_clears_unverified_fast_path_and_redo_revalidates() {
        let (_dir, db, q, _) = fixture(1);
        db.conn
            .lock()
            .execute_batch(
                "UPDATE image_files SET last_seen_size=4,last_seen_mtime='stale';
            UPDATE media_files SET last_seen_size=4,last_seen_mtime='stale'",
            )
            .unwrap();
        commit(&db, &q);
        let m = ActionManager::new();
        m.undo(&db).unwrap().unwrap();
        let l = catalog(&db.conn.lock(), &q).unwrap().files.pop().unwrap();
        assert!(l.size.is_none() && l.mtime.is_none());
        let mirror = l.mirror.unwrap();
        assert!(mirror.size.is_none() && mirror.mtime.is_none());
        m.redo(&db).unwrap().unwrap();
    }
}
