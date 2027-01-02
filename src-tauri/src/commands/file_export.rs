// Explicit native-picker grants for original-file delivery. Not exposed to MCP.
use crate::AppState;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

const TTL: Duration = Duration::from_secs(30 * 60);
type Res<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Clone)]
struct Grant {
    root: PathBuf,
    identity: (u64, u64),
    picked: Instant,
}
#[derive(Clone, Serialize)]
pub struct Destination {
    pub token: String,
    pub path: String,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    destination_token: String,
    image_ids: Vec<String>,
    collection: Option<String>,
    session: Option<String>,
    job: Option<String>,
    folder_template: String,
    filename_template: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Row {
    image_id: String,
    source: String,
    destination: String,
    bytes: u64,
    status: String,
    error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    id: String,
    destination: String,
    rows: Vec<Row>,
    ready: usize,
    bytes: u64,
    saved: usize,
    failed: usize,
    complete: bool,
    receipt_error: Option<String>,
    free_bytes: Option<u64>,
    blocked: Option<String>,
}
#[derive(Clone)]
struct Entry {
    row: Row,
    parts: Vec<String>,
    name: String,
    digest: String,
}
struct Plan {
    grant: Grant,
    entries: Vec<Entry>,
    id: String,
    running: bool,
}
#[derive(Default)]
struct Registry {
    grants: HashMap<String, Grant>,
    plans: HashMap<String, Plan>,
}
static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
fn registry() -> &'static Mutex<Registry> {
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}
fn fresh(grant: &Grant) -> bool {
    grant.picked.elapsed() < TTL
}
fn unique_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(unix)]
fn identity(path: &Path) -> Res<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(path).map_err(err)?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err("Choose an actual directory".into());
    }
    Ok((m.dev(), m.ino()))
}
#[cfg(not(unix))]
fn identity(_path: &Path) -> Res<(u64, u64)> {
    Err("Secure original-file export is not yet available on this platform".into())
}

#[tauri::command]
pub async fn choose_file_export_folder(app: tauri::AppHandle) -> Res<Option<Destination>> {
    let Some(picked) = app
        .dialog()
        .file()
        .set_title("Choose file export destination")
        .blocking_pick_folder()
    else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(err)?;
    // Reject a symlink chooser result rather than silently granting its target.
    if fs::symlink_metadata(&path)
        .map_err(err)?
        .file_type()
        .is_symlink()
    {
        return Err("Choose the actual folder, not a link".into());
    }
    let root = crate::db_core::path_policy::validate_path(
        &path.to_string_lossy(),
        crate::db_core::path_policy::PathMode::UserPicked,
    )?;
    let id = identity(&root)?;
    // System/hidden paths are not export destinations. User-picked paths can
    // be on an external volume, but no arbitrary frontend path becomes a grant.
    if root.parent().is_none()
        || root
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
    {
        return Err("Choose a visible output directory".into());
    }
    if [
        "/System",
        "/usr",
        "/bin",
        "/sbin",
        "/etc",
        "/private/etc",
        "/Library",
        "/Applications",
    ]
    .iter()
    .any(|p| root.starts_with(p))
    {
        return Err("Choose a personal or external-drive output directory".into());
    }
    let token = unique_id();
    let mut reg = registry().lock().map_err(err)?;
    reg.grants.retain(|_, g| fresh(g));
    reg.plans.retain(|_, p| p.running || fresh(&p.grant));
    reg.grants.insert(
        token.clone(),
        Grant {
            root: root.clone(),
            identity: id,
            picked: Instant::now(),
        },
    );
    Ok(Some(Destination {
        token,
        path: root.to_string_lossy().into_owned(),
    }))
}

fn valid_part(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.len() <= 160
        && !s.contains(['/', '\\', ':', '\0', '<', '>', '"', '|', '?', '*'])
        && !s.chars().any(|c| c.is_control())
}
fn render(template: &str, tokens: &HashMap<&str, String>) -> Res<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        let (prefix, token) = rest.split_at(i);
        if prefix.contains('}') {
            return Err("Unmatched template brace".into());
        }
        out.push_str(prefix);
        let end = token.find('}').ok_or("Unmatched template brace")?;
        let key = &token[1..end];
        if (matches!(key, "source_session" | "capture_date") || key.starts_with("capture_date:"))
            && !tokens.contains_key(key)
        {
            return Err(format!("{{{key}}} needs verified source metadata; use an explicit session, collection or export date"));
        }
        let value = tokens
            .get(key)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("Missing or unknown variable {{{key}}}"))?;
        if !valid_part(value) {
            return Err(format!("Unsafe name in {{{key}}}"));
        }
        out.push_str(value);
        rest = &token[end + 1..];
    }
    if rest.contains('}') {
        return Err("Unmatched template brace".into());
    }
    out.push_str(rest);
    if !valid_part(&out) {
        return Err(
            "Use a visible name without path separators or control characters (max 160 bytes)"
                .into(),
        );
    }
    Ok(out)
}
fn folders(template: &str, tokens: &HashMap<&str, String>) -> Res<Vec<String>> {
    if template.is_empty() {
        return Ok(vec![]);
    }
    let parts: Vec<_> = template
        .split('/')
        .map(|s| render(s, tokens))
        .collect::<Res<_>>()?;
    if parts.len() > 8 {
        return Err("Use no more than eight subfolder levels".into());
    }
    Ok(parts)
}
fn folded_path(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}
fn verify_root(grant: &Grant) -> Res<()> {
    if !fresh(grant) {
        return Err("Destination permission expired; choose folder again".into());
    }
    if identity(&grant.root)? != grant.identity {
        return Err("Destination has changed; choose folder again".into());
    }
    Ok(())
}
#[cfg(unix)]
fn free_space(path: &Path) -> Option<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut data = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(path.as_ptr(), data.as_mut_ptr()) } != 0 {
        return None;
    }
    let data = unsafe { data.assume_init() };
    Some((data.f_bavail as u64).saturating_mul(data.f_frsize as u64))
}
#[cfg(not(unix))]
fn free_space(_: &Path) -> Option<u64> {
    None
}
fn preview_dir(grant: &Grant, parts: &[String]) -> Res<PathBuf> {
    verify_root(grant)?;
    let mut path = grant.root.clone();
    for part in parts {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => return Err(format!("Subfolder is a file or link: {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err(e)),
        }
    }
    Ok(path)
}
fn candidate(dir: &Path, stem: &str, ext: &str, used: &mut HashSet<String>) -> Res<String> {
    for n in 1..=10000 {
        let name = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}_{n}.{ext}")
        };
        if name.len() > 240 {
            return Err("Output filename is too long".into());
        }
        let path = dir.join(&name);
        match fs::symlink_metadata(&path) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(err(e)),
        }
        if used.insert(folded_path(&path)) {
            return Ok(name);
        }
    }
    Err("Too many filename conflicts".into())
}
impl Plan {
    fn receipt(&self) -> Receipt {
        let rows: Vec<_> = self.entries.iter().map(|e| e.row.clone()).collect();
        let ready = rows.iter().filter(|r| r.status == "ready").count();
        let saved = rows.iter().filter(|r| r.status == "saved").count();
        let failed = rows.iter().filter(|r| r.status == "failed").count();
        let free_bytes = free_space(&self.grant.root);
        let pending_bytes: u64 = rows
            .iter()
            .filter(|r| r.status == "ready")
            .map(|r| r.bytes)
            .sum();
        let blocked = if ready > 0 && free_bytes.is_some_and(|b| b < pending_bytes) {
            Some("Insufficient destination space for the remaining files".into())
        } else {
            None
        };
        Receipt {
            id: self.id.clone(),
            destination: self.grant.root.to_string_lossy().into_owned(),
            bytes: rows.iter().map(|r| r.bytes).sum(),
            rows,
            ready,
            saved,
            failed,
            complete: ready == 0 && failed == 0,
            receipt_error: None,
            free_bytes,
            blocked,
        }
    }
}
fn source_session_for(
    db: &crate::db_core::db::Database,
    id: &str,
    current: &Path,
) -> Res<Option<String>> {
    // Capture One importer records the hash of the exact verified original
    // session root in c1.versions.source. Match the root fingerprint against
    // recorded source path ancestors, never arbitrary collection names.
    let metadata = db.get_vision_metadata(id).map_err(err)?;
    Ok(verified_session(&metadata, current))
}
fn verified_session(metadata: &[(String, String, String)], current: &Path) -> Option<String> {
    let sources: HashSet<_> = metadata
        .iter()
        .filter(|(k, _, s)| k == "c1.versions" && s.starts_with("capture-one-"))
        .map(|(_, _, s)| s.as_str())
        .collect();
    if sources.is_empty() {
        return None;
    }
    let mut paths = vec![current.to_path_buf()];
    for (key, value, source) in metadata {
        if key == "capture_one" && source == "capture_one" {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(value) {
                if let Some(path) = v.get("path").and_then(|v| v.as_str()) {
                    paths.push(path.into());
                }
            }
        }
    }
    let mut roots = HashSet::new();
    for path in paths {
        for root in path.ancestors().skip(1) {
            if !root.is_absolute() {
                continue;
            }
            let key = format!(
                "capture-one-{}",
                hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()))
            );
            if sources.contains(key.as_str())
                && path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|p| p.components().next())
                    .is_some_and(|c| matches!(c.as_os_str().to_str(), Some("Capture" | "Selects")))
            {
                roots.insert(root.to_path_buf());
            }
        }
    }
    if roots.len() == 1 {
        roots
            .into_iter()
            .next()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned))
    } else {
        None
    }
}
#[cfg(target_os = "macos")]
fn capture_date(path: &Path) -> Option<chrono::NaiveDate> {
    use std::{
        ffi::{c_char, CStr, CString},
        os::unix::ffi::OsStrExt,
    };
    unsafe extern "C" {
        fn cull_export_capture_date(path: *const c_char, out: *mut c_char, capacity: usize)
            -> bool;
    }
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut data = [0 as c_char; 32];
    if !unsafe { cull_export_capture_date(path.as_ptr(), data.as_mut_ptr(), data.len()) } {
        return None;
    }
    let date = unsafe { CStr::from_ptr(data.as_ptr()) }.to_str().ok()?;
    chrono::NaiveDateTime::parse_from_str(date, "%Y:%m:%d %H:%M:%S")
        .ok()
        .map(|d| d.date())
}
#[cfg(not(target_os = "macos"))]
fn capture_date(_: &Path) -> Option<chrono::NaiveDate> {
    None
}
fn add_calendar_tokens(
    tokens: &mut HashMap<&'static str, String>,
    date: chrono::NaiveDate,
    kind: &str,
) {
    let formats = [("%Y%m%d", "%Y-%m-%d"), ("%Y", "%m"), ("%d", "%Y%m")];
    let compact = date.format(formats[0].0).to_string();
    match kind {
        "capture" => {
            tokens.insert("capture_date", compact.clone());
            tokens.insert("capture_date:yyyyMMdd", compact);
            tokens.insert(
                "capture_date:yyyy-MM-dd",
                date.format("%Y-%m-%d").to_string(),
            );
            tokens.insert("capture_date:yyyy", date.format("%Y").to_string());
            tokens.insert("capture_date:MM", date.format("%m").to_string());
            tokens.insert("capture_date:dd", date.format("%d").to_string());
        }
        "session" => {
            tokens.insert("session_date", compact.clone());
            tokens.insert("session_date:yyyyMMdd", compact);
            tokens.insert("session_date:yyyyMM", date.format("%Y%m").to_string());
        }
        _ => {}
    }
}
fn plan(db: &crate::db_core::db::Database, grant: Grant, req: Request) -> Res<Plan> {
    verify_root(&grant)?;
    if req.image_ids.is_empty() || req.image_ids.len() > 10_000 {
        return Err("Select 1–10,000 explicit images".into());
    }
    let set: HashSet<_> = req.image_ids.iter().collect();
    if set.len() != req.image_ids.len() {
        return Err("Duplicate image IDs".into());
    }
    // Query in chunks to remain under SQLite's bind limit. Retain caller order.
    let mut by_id = HashMap::new();
    for chunk in req.image_ids.chunks(500) {
        let refs: Vec<_> = chunk.iter().map(String::as_str).collect();
        for row in db.get_images_by_ids(&refs).map_err(err)? {
            by_id.insert(row.image.id.clone(), row);
        }
    }
    let today = chrono::Local::now();
    let date = today.format("%Y%m%d").to_string();
    let mut entries = Vec::new();
    let mut used = HashSet::new();
    for (i, id) in req.image_ids.iter().enumerate() {
        let mut entry = Entry {
            row: Row {
                image_id: id.clone(),
                source: String::new(),
                destination: String::new(),
                bytes: 0,
                status: "ready".into(),
                error: None,
            },
            parts: vec![],
            name: String::new(),
            digest: String::new(),
        };
        let build = (|| -> Res<()> {
            let item = by_id
                .get(id)
                .ok_or("Source unavailable or not in library")?;
            entry.row.source = item.path.clone();
            let path = Path::new(&item.path);
            let meta = fs::symlink_metadata(path).map_err(err)?;
            if !meta.is_file() || meta.file_type().is_symlink() {
                return Err("Source is not a regular file".into());
            }
            if item.missing_at.is_some() || super::today::thumbnail_is_offline(&meta) {
                return Err(
                    "Source is offline or a cloud placeholder. Make it available locally first."
                        .into(),
                );
            }
            if meta.len() != item.image.file_size {
                return Err("Source size changed since import".into());
            }
            entry.row.bytes = meta.len();
            entry.digest = item.image.sha256_hash.clone();
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or("Source has no filename")?;
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .ok_or("Source has no extension")?;
            if !valid_part(ext) {
                return Err("Invalid source extension".into());
            }
            let source_folder = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            let mut tokens = HashMap::from([
                ("name", stem.to_owned()),
                ("image", stem.to_owned()),
                ("id", id.clone()),
                ("index", format!("{:04}", i + 1)),
                ("index1", (i + 1).to_string()),
                ("source_folder", source_folder.to_owned()),
                ("collection", req.collection.clone().unwrap_or_default()),
                ("session", req.session.clone().unwrap_or_default()),
                ("job", req.job.clone().unwrap_or_default()),
                ("format", ext.to_ascii_uppercase()),
                ("recipe", "Originals".into()),
                ("export_date", date.clone()),
                ("export_date:yyyyMMdd", date.clone()),
                ("date", today.format("%Y-%m-%d").to_string()),
                (
                    "export_date:yyyy-MM-dd",
                    today.format("%Y-%m-%d").to_string(),
                ),
                ("export_date:yyyy", today.format("%Y").to_string()),
                ("export_date:MM", today.format("%m").to_string()),
                ("export_date:dd", today.format("%d").to_string()),
            ]);
            let template = format!("{} {}", req.folder_template, req.filename_template);
            if template.contains("{source_session")
                || template.contains("{session_date")
                || template.contains("{session_title")
            {
                if let Some(name) = source_session_for(db, id, path)? {
                    tokens.insert("source_session", name.clone());
                    if let Some(prefix) = name.get(..8) {
                        if name.get(8..9) == Some(" ") {
                            if let Ok(date) = chrono::NaiveDate::parse_from_str(prefix, "%Y%m%d") {
                                add_calendar_tokens(&mut tokens, date, "session");
                                tokens.insert("session_title", name[9..].to_string());
                            }
                        }
                    }
                }
            }
            if template.contains("{capture_date") {
                let current = fs::symlink_metadata(path).map_err(err)?;
                if !current.is_file()
                    || current.file_type().is_symlink()
                    || super::today::thumbnail_is_offline(&current)
                {
                    return Err("Source became offline before reading EXIF".into());
                }
                if let Some(date) = capture_date(path) {
                    add_calendar_tokens(&mut tokens, date, "capture");
                }
            }
            entry.parts = folders(&req.folder_template, &tokens)?;
            let dir = preview_dir(&grant, &entry.parts)?;
            let output_stem = render(&req.filename_template, &tokens)?;
            entry.name = candidate(&dir, &output_stem, ext, &mut used)?;
            entry.row.destination = dir.join(&entry.name).to_string_lossy().into_owned();
            Ok(())
        })();
        if let Err(e) = build {
            entry.row.status = "failed".into();
            entry.row.error = Some(e);
        }
        entries.push(entry);
    }
    Ok(Plan {
        grant,
        entries,
        id: unique_id(),
        running: false,
    })
}
#[tauri::command]
pub async fn preview_file_export(state: State<'_, AppState>, request: Request) -> Res<Receipt> {
    let grant = registry()
        .lock()
        .map_err(err)?
        .grants
        .get(&request.destination_token)
        .cloned()
        .ok_or("Choose a destination first")?;
    let db = state.db.clone();
    let planned = tauri::async_runtime::spawn_blocking(move || plan(&db, grant, request))
        .await
        .map_err(err)??;
    let receipt = planned.receipt();
    let mut reg = registry().lock().map_err(err)?;
    reg.plans.retain(|_, p| p.running || fresh(&p.grant));
    reg.plans.insert(planned.id.clone(), planned);
    Ok(receipt)
}

#[cfg(unix)]
fn publish(grant: &Grant, entry: &Entry) -> Res<()> {
    use std::{
        ffi::CString,
        os::unix::{
            fs::{MetadataExt, OpenOptionsExt},
            io::{AsRawFd, FromRawFd},
        },
    };
    verify_root(grant)?;
    let fd = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(&grant.root)
        .map_err(err)?;
    let m = fd.metadata().map_err(err)?;
    if (m.dev(), m.ino()) != grant.identity {
        return Err("Destination changed".into());
    }
    let mut dir = fd;
    for part in &entry.parts {
        let component = CString::new(part.as_bytes()).map_err(err)?;
        let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), component.as_ptr(), 0o755) };
        if rc != 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists {
            return Err(err(std::io::Error::last_os_error()));
        }
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                component.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(format!(
                "Could not open safe directory {part}: {}",
                std::io::Error::last_os_error()
            ));
        }
        dir = unsafe { fs::File::from_raw_fd(fd) };
        if dir.metadata().map_err(err)?.dev() != grant.identity.0 {
            return Err("Subfolder crosses a mount boundary".into());
        }
    }
    let source = Path::new(&entry.row.source);
    let source_metadata = fs::symlink_metadata(source).map_err(err)?;
    if !source_metadata.is_file()
        || source_metadata.file_type().is_symlink()
        || super::today::thumbnail_is_offline(&source_metadata)
    {
        return Err(
            "Source is offline or a cloud placeholder. Make it available locally first.".into(),
        );
    }
    let mut input = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(source)
        .map_err(err)?;
    let meta = input.metadata().map_err(err)?;
    if !meta.is_file()
        || meta.len() != entry.row.bytes
        || super::today::thumbnail_is_offline(&meta)
        || (meta.dev(), meta.ino()) != (source_metadata.dev(), source_metadata.ino())
    {
        return Err("Source changed since preview".into());
    }
    let tmp = CString::new(format!(".cull-export-{}.part", unique_id())).map_err(err)?;
    let name = CString::new(entry.name.as_bytes()).map_err(err)?;
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            tmp.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600,
        )
    };
    if fd < 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    let result = (|| -> Res<()> {
        let mut output = unsafe { fs::File::from_raw_fd(fd) };
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1024 * 1024];
        let mut bytes = 0u64;
        loop {
            let n = input.read(&mut buffer).map_err(err)?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > entry.row.bytes {
                return Err("Source changed while copying".into());
            }
            hasher.update(&buffer[..n]);
            output.write_all(&buffer[..n]).map_err(err)?;
        }
        if bytes != entry.row.bytes || hex::encode(hasher.finalize()) != entry.digest {
            return Err("Source checksum differs from catalog; no file published".into());
        }
        output.sync_all().map_err(err)?;
        drop(output);
        // Verify the exact planned directory is still the directory opened by
        // descriptor; never allow a substituted symlink or remounted drive.
        let expected = preview_dir(grant, &entry.parts)?;
        let check = fs::symlink_metadata(expected).map_err(err)?;
        let actual = dir.metadata().map_err(err)?;
        if (check.dev(), check.ino()) != (actual.dev(), actual.ino()) {
            return Err("Destination directory changed".into());
        }
        #[cfg(target_os = "macos")]
        let rc = unsafe {
            // RENAME_EXCL (0x4) is exclusive rename on Darwin. Unlike hard links,
            // this can also work on external filesystems that lack link support.
            unsafe extern "C" {
                fn renameatx_np(
                    fromfd: libc::c_int,
                    from: *const libc::c_char,
                    tofd: libc::c_int,
                    to: *const libc::c_char,
                    flags: libc::c_uint,
                ) -> libc::c_int;
            }
            renameatx_np(
                dir.as_raw_fd(),
                tmp.as_ptr(),
                dir.as_raw_fd(),
                name.as_ptr(),
                0x4,
            )
        };
        #[cfg(not(target_os = "macos"))]
        let rc = unsafe {
            libc::linkat(
                dir.as_raw_fd(),
                tmp.as_ptr(),
                dir.as_raw_fd(),
                name.as_ptr(),
                0,
            )
        };
        if rc != 0 {
            return Err(format!(
                "Cannot publish without overwrite: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    })();
    // A successful rename removed the temporary file; a failed write or
    // exclusive publication removes only this private staging file.
    unsafe {
        libc::unlinkat(dir.as_raw_fd(), tmp.as_ptr(), 0);
    }
    result
}
#[cfg(not(unix))]
fn publish(_: &Grant, _: &Entry) -> Res<()> {
    Err("Secure export not available on this platform".into())
}

fn persist_receipt(dir: &Path, receipt: &Receipt) -> Res<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
    serde_json::to_writer(&mut file, receipt).map_err(err)?;
    file.as_file().sync_all().map_err(err)?;
    file.persist(dir.join("file-export-last-receipt.json"))
        .map_err(err)?;
    Ok(())
}
#[tauri::command]
pub async fn run_file_export_next(state: State<'_, AppState>, plan_id: String) -> Res<Receipt> {
    let (grant, entry, index) = {
        let mut reg = registry().lock().map_err(err)?;
        let p = reg
            .plans
            .get_mut(&plan_id)
            .ok_or("Preview the export again")?;
        if p.running {
            return Err("Export is already running".into());
        }
        if let Some(reason) = p.receipt().blocked {
            return Err(reason);
        }
        // Any invalid preflight row blocks the entire initial plan; users must
        // explicitly fix scope/metadata rather than silently skip files.
        if p.entries
            .iter()
            .any(|e| e.row.status == "failed" && e.name.is_empty())
        {
            return Err("Resolve preflight errors first".into());
        }
        let Some(index) = p.entries.iter().position(|e| e.row.status == "ready") else {
            return Ok(p.receipt());
        };
        // A live explicit job renews its idle deadline between files; expired
        // idle plans cannot restart without another native picker.
        verify_root(&p.grant)?;
        p.grant.picked = Instant::now();
        p.running = true;
        (p.grant.clone(), p.entries[index].clone(), index)
    };
    let result = tauri::async_runtime::spawn_blocking(move || publish(&grant, &entry))
        .await
        .map_err(err)
        .and_then(|r| r);
    let mut receipt = {
        let mut reg = registry().lock().map_err(err)?;
        let p = reg
            .plans
            .get_mut(&plan_id)
            .ok_or("Export plan unavailable")?;
        p.running = false;
        let row = &mut p.entries[index].row;
        match result {
            Ok(()) => {
                row.status = "saved".into();
                row.error = None;
            }
            Err(e) => {
                row.status = "failed".into();
                row.error = Some(e);
            }
        }
        p.receipt()
    };
    if let Err(e) = persist_receipt(&state.app_data_dir, &receipt) {
        receipt.receipt_error = Some(format!("Could not save receipt: {e}"));
    }
    Ok(receipt)
}
#[tauri::command]
pub fn retry_file_export(plan_id: String) -> Res<Receipt> {
    let mut reg = registry().lock().map_err(err)?;
    let p = reg
        .plans
        .get_mut(&plan_id)
        .ok_or("Preview the export again")?;
    if p.running {
        return Err("Export is already running".into());
    }
    if p.entries
        .iter()
        .any(|e| e.row.status == "failed" && e.name.is_empty())
    {
        return Err("Resolve preflight errors first".into());
    }
    verify_root(&p.grant)?;
    for e in &mut p.entries {
        if e.row.status == "failed" {
            e.row.status = "ready".into();
            e.row.error = None;
        }
    }
    Ok(p.receipt())
}
#[tauri::command]
pub fn reveal_file_export(app: tauri::AppHandle, plan_id: String) -> Res<()> {
    let grant = registry()
        .lock()
        .map_err(err)?
        .plans
        .get(&plan_id)
        .map(|p| p.grant.clone())
        .ok_or("The folder grant expired. Open the receipt path in Finder manually.")?;
    verify_root(&grant)?;
    app.opener()
        .open_path(grant.root.to_string_lossy().to_string(), None::<&str>)
        .map_err(err)
}
#[tauri::command]
pub fn latest_file_export_receipt(state: State<'_, AppState>) -> Res<Option<Receipt>> {
    match fs::read(state.app_data_dir.join("file-export-last-receipt.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(err),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_template_no_traversal_or_fake_dates() {
        let t = HashMap::from([
            ("session", "20260607 Event".into()),
            ("recipe", "Originals".into()),
            ("job", "../escape".into()),
        ]);
        assert_eq!(
            folders("{session}/{recipe}", &t).unwrap(),
            vec!["20260607 Event", "Originals"]
        );
        for p in [
            "../escape",
            "/absolute",
            "a//b",
            "a/{job}",
            "a/{capture_date:yyyyMMdd}",
            "a/{source_session}",
            "a/{unknown}",
            "a/{session",
            "a/..",
            "a/.hidden",
        ] {
            assert!(folders(p, &t).is_err(), "{p}");
        }
    }
    #[test]
    #[cfg(unix)]
    fn exclusive_original_copy_and_source_integrity() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.jpg");
        fs::write(&source, b"original").unwrap();
        let root = temp.path().join("delivery");
        fs::create_dir(&root).unwrap();
        let g = Grant {
            identity: identity(&root).unwrap(),
            root: root.clone(),
            picked: Instant::now(),
        };
        let e = Entry {
            row: Row {
                image_id: "i".into(),
                source: source.to_string_lossy().into_owned(),
                destination: root
                    .join("20260607 Event/Originals/source.jpg")
                    .to_string_lossy()
                    .into_owned(),
                bytes: 8,
                status: "ready".into(),
                error: None,
            },
            parts: vec!["20260607 Event".into(), "Originals".into()],
            name: "source.jpg".into(),
            digest: hex::encode(Sha256::digest(b"original")),
        };
        assert!(publish(&g, &e).is_ok());
        let target = PathBuf::from(&e.row.destination);
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read(&source).unwrap(), b"original");
        fs::write(&target, b"keep").unwrap();
        assert!(publish(&g, &e).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let mut bad = e.clone();
        bad.name = "different.jpg".into();
        bad.digest = "bad".into();
        assert!(publish(&g, &bad).is_err());
        assert!(!target.parent().unwrap().join("different.jpg").exists());
    }
    #[test]
    #[cfg(unix)]
    fn preview_rejects_symlink_and_resolves_collisions() {
        let temp = tempfile::tempdir().unwrap();
        let g = Grant {
            identity: identity(temp.path()).unwrap(),
            root: temp.path().into(),
            picked: Instant::now(),
        };
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), temp.path().join("Link")).unwrap();
        assert!(preview_dir(&g, &["Link".into()]).is_err());
        fs::write(temp.path().join("frame.jpg"), b"keep").unwrap();
        let mut used = HashSet::new();
        assert_eq!(
            candidate(temp.path(), "frame", "jpg", &mut used).unwrap(),
            "frame_2.jpg"
        );
        assert_eq!(
            candidate(temp.path(), "frame", "jpg", &mut used).unwrap(),
            "frame_3.jpg"
        );
    }
    #[test]
    fn source_session_requires_unique_import_fingerprint() {
        let root = Path::new("/Archive/20260607 Event");
        let p = root.join("Capture/frame.RAF");
        let make = |path: &Path| {
            format!(
                "capture-one-{}",
                hex::encode(Sha256::digest(path.to_string_lossy().as_bytes()))
            )
        };
        let rows = vec![("c1.versions".into(), "[]".into(), make(root))];
        assert_eq!(
            verified_session(&rows, &p).as_deref(),
            Some("20260607 Event")
        );
        assert_eq!(
            verified_session(
                &rows,
                Path::new("/Archive/20260607 Other/Capture/frame.RAF")
            ),
            None
        );
        assert_eq!(
            verified_session(&rows, &root.join("Output/frame.RAF")),
            None
        );
        assert_eq!(verified_session(&[], &p), None);
    }
    #[test]
    #[cfg(target_os = "macos")]
    fn reads_real_exif_camera_date_not_import_time() {
        use image::{codecs::jpeg::JpegEncoder, ImageEncoder};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("date.jpg");
        // IFD0 ExifIFD pointer (26); Exif IFD DateTimeOriginal ASCII (44).
        let mut exif = vec![
            73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 105, 135, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0,
            1, 0, 3, 144, 2, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0,
        ];
        exif.extend(b"2026:06:07 23:59:58\0");
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        encoder.set_exif_metadata(exif).unwrap();
        encoder.encode_image(&image::RgbImage::new(8, 8)).unwrap();
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            capture_date(&path),
            chrono::NaiveDate::from_ymd_opt(2026, 6, 7)
        );
        image::RgbImage::new(8, 8)
            .save(tmp.path().join("no-date.jpg"))
            .unwrap();
        assert!(capture_date(&tmp.path().join("no-date.jpg")).is_none());
    }
}
