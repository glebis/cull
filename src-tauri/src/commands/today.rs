//! Local media review. Only discovered IDs cross back into file operations.
use crate::AppState;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};
use tauri::{AppHandle, State, Window};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

#[path = "today_policy.rs"]
mod policy;
pub(crate) fn thumbnail_is_offline(meta: &fs::Metadata) -> bool {
    policy::source_is_dataless(meta)
}

// iCloud can restore a slightly different sub-microsecond timestamp when
// materializing a placeholder. Keep this identity evidence native only.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileVersion {
    device: u64,
    inode: u64,
    modified_ns: i128,
}

#[cfg(target_os = "macos")]
impl FileVersion {
    fn read(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            modified_ns: i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Item {
    #[cfg(target_os = "macos")]
    #[serde(skip)]
    version: FileVersion,
    pub id: String,
    pub path: PathBuf,
    pub modified: u64,
    pub size_bytes: u64,
    pub video: bool,
    pub cloud: bool,
    pub generated: bool,
    pub codex_project: bool,
    pub thread: Option<String>,
    pub title: Option<String>,
}
#[derive(Serialize)]
pub struct Feed {
    items: Vec<Item>,
    folders: Vec<PathBuf>,
    skipped: usize,
    projects_unavailable: bool,
}
#[derive(Default)]
pub struct Review {
    files: Mutex<HashMap<String, Item>>,
    drafts: Mutex<HashMap<String, Vec<PathBuf>>>,
}
fn roots(data: &Path) -> Vec<PathBuf> {
    fs::read(data.join("today-folders.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
#[tauri::command]
pub async fn today_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    remove: Option<String>,
) -> Result<(), String> {
    let mut paths = roots(&state.app_data_dir);
    if let Some(path) = remove {
        paths.retain(|p| p != Path::new(&path));
    } else if let Some(folder) = app.dialog().file().blocking_pick_folder() {
        let p = folder
            .into_path()
            .map_err(|e| e.to_string())?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    fs::write(
        state.app_data_dir.join("today-folders.json"),
        serde_json::to_vec(&paths).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
fn inspect_with_metadata(path: &Path) -> Option<(String, u64, bool, fs::Metadata)> {
    let video = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" => true,
        "png" | "jpg" | "jpeg" | "webp" => false,
        ext if crate::extensions::is_raw_extension(ext) => false,
        _ => return None,
    };
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || path.canonicalize().ok()? != path {
        return None;
    }
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let id = hex::encode(Sha256::digest(
        format!("{}:{}:{}", path.display(), meta.len(), time.as_nanos()).as_bytes(),
    ));
    Some((id, time.as_millis() as u64, video, meta))
}

#[cfg(target_os = "macos")]
impl Item {
    fn same_source(&self, version: FileVersion, size: u64, cloud: bool) -> bool {
        self.size_bytes == size
            && self.version.device == version.device
            && self.version.inode == version.inode
            && (self.version.modified_ns == version.modified_ns
                || (self.cloud
                    && !cloud
                    && self.version.modified_ns.abs_diff(version.modified_ns) < 1_000))
    }
}

// Reuse the UI key across hydration and subsequent scans. Store the new
// exact local timestamp so later edits do not inherit the rounding allowance.
#[cfg(target_os = "macos")]
fn reconcile_downloads(items: &mut [Item], previous: &HashMap<String, Item>) {
    if previous.is_empty() {
        return;
    }
    let by_path: HashMap<_, _> = previous.values().map(|old| (&old.path, old)).collect();
    for item in items {
        if let Some(old) = by_path.get(&item.path) {
            if old.id != item.id && old.same_source(item.version, item.size_bytes, item.cloud) {
                item.id.clone_from(&old.id);
            }
        }
    }
}

fn checked_source(item: &Item, changed: &str) -> Result<fs::Metadata, String> {
    match inspect_with_metadata(&item.path) {
        #[cfg(target_os = "macos")]
        Some((_, _, _, meta))
            if item.same_source(
                FileVersion::read(&meta),
                meta.len(),
                policy::source_is_dataless(&meta),
            ) =>
        {
            Ok(meta)
        }
        #[cfg(not(target_os = "macos"))]
        Some((id, _, _, meta)) if id == item.id => Ok(meta),
        _ => Err(changed.into()),
    }
}

#[path = "today_chats.rs"]
mod chats;
use chats::{related, Related};

#[tauri::command]
pub async fn today_related(review: State<'_, Review>, id: String) -> Result<Vec<Related>, String> {
    let path = review
        .files
        .lock()
        .unwrap()
        .get(&id)
        .map(|i| i.path.clone())
        .ok_or("Unknown file")?;
    let home = dirs::home_dir().ok_or("No home directory")?;
    tauri::async_runtime::spawn_blocking(move || related(&home, &path).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

fn scan(home: &Path, folders: Vec<PathBuf>, quick: bool) -> Feed {
    let codex = home.join(".codex");
    let generated = codex.join("generated_images");
    let project_root = home.join("Documents/Codex");
    let mut projects = project_root.clone();
    if quick {
        projects.push(chrono::Local::now().format("%Y-%m-%d").to_string());
    }
    let mut names = HashMap::new();
    if let Ok(index) = fs::read_to_string(codex.join("session_index.jsonl")) {
        for line in index.lines() {
            if let Ok(row) = serde_json::from_str::<serde_json::Value>(line) {
                if let (Some(id), Some(name)) = (row["id"].as_str(), row["thread_name"].as_str()) {
                    if chats::guardian(name) {
                        names.remove(id);
                    } else {
                        names.insert(id.to_owned(), name.to_owned());
                    }
                }
            }
        }
    }
    let mut found = HashMap::new();
    let mut skipped = 0;
    let mut projects_unavailable = false;
    for root in [&generated, &projects]
        .into_iter()
        .chain(folders.iter().filter(|_| !quick))
    {
        if let Err(error) = fs::read_dir(root) {
            if root == &projects && !quick && error.kind() != std::io::ErrorKind::NotFound {
                projects_unavailable = true;
            }
            skipped += 1;
            continue;
        }
        for entry in walkdir::WalkDir::new(root)
            .follow_root_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !matches!(
                        e.file_name().to_str(),
                        Some("target" | "node_modules" | "build" | "dist")
                    ) && !e.file_name().to_string_lossy().starts_with('.')
            })
        {
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some((id, modified, video, meta)) = inspect_with_metadata(path) else {
                continue;
            };
            let rel = path.strip_prefix(&generated).ok();
            let thread = rel
                .and_then(|r| r.iter().next()?.to_str())
                .filter(|s| uuid::Uuid::parse_str(s).is_ok() && names.contains_key(*s))
                .map(String::from);
            let title = thread.as_ref().and_then(|t| names.get(t)).cloned();
            found.insert(
                id.clone(),
                Item {
                    #[cfg(target_os = "macos")]
                    version: FileVersion::read(&meta),
                    id,
                    path: path.to_owned(),
                    modified,
                    size_bytes: meta.len(),
                    video,
                    cloud: policy::source_is_dataless(&meta),
                    generated: rel.is_some(),
                    codex_project: path.starts_with(&project_root),
                    title,
                    thread,
                },
            );
        }
    }
    let mut items: Vec<_> = found.into_values().collect();
    items.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.id.cmp(&b.id)));
    Feed {
        items,
        folders,
        skipped,
        projects_unavailable,
    }
}
#[tauri::command]
pub async fn today_scan(
    quick: bool,
    state: State<'_, AppState>,
    review: State<'_, Review>,
) -> Result<Feed, String> {
    let home = dirs::home_dir().ok_or("Home directory unavailable")?;
    let folders = roots(&state.app_data_dir);
    let feed = tauri::async_runtime::spawn_blocking(move || scan(&home, folders, quick))
        .await
        .map_err(|e| e.to_string())?;
    let mut files = review.files.lock().unwrap();
    #[cfg(target_os = "macos")]
    let feed = {
        let mut feed = feed;
        reconcile_downloads(&mut feed.items, &files);
        feed
    };
    *files = feed
        .items
        .iter()
        .map(|i| (i.id.clone(), i.clone()))
        .collect();
    Ok(feed)
}
#[tauri::command]
pub fn today_copy_files(review: State<'_, Review>, ids: Vec<String>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use objc2::runtime::ProtocolObject;
        use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
        use objc2_foundation::{NSArray, NSURL};
        if ids.is_empty() {
            return Err("Select files first.".into());
        }
        let files = review.files.lock().unwrap();
        let urls = ids
            .iter()
            .map(|id| {
                let item = files
                    .get(id)
                    .ok_or("Refresh Today and select the files again.")?;
                checked_source(item, "A selected file changed. Refresh Today.")?;
                let url = NSURL::from_file_path(&item.path).ok_or("Invalid file path.")?;
                Ok(ProtocolObject::<dyn NSPasteboardWriting>::from_retained(
                    url,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        drop(files);
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if !board.writeObjects(&NSArray::from_retained_slice(&urls)) {
            return Err("Couldn’t copy files for Finder.".into());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (review, ids);
        Err("Finder integration requires macOS.".into())
    }
}

async fn matched_thread(
    require_file_match: bool,
    review: State<'_, Review>,
    id: String,
    related_id: Option<String>,
) -> Result<String, String> {
    let thread = if let Some(candidate) = related_id {
        today_related(review, id)
            .await?
            .into_iter()
            .find(|r| {
                r.id == candidate && (!require_file_match || r.evidence != chats::Evidence::Folder)
            })
            .map(|r| r.id)
    } else {
        review
            .files
            .lock()
            .unwrap()
            .get(&id)
            .and_then(|i| i.thread.clone())
    }
    .ok_or("No linked local thread")?;
    Ok(thread)
}

#[tauri::command]
pub async fn today_context(
    review: State<'_, Review>,
    id: String,
    related_id: Option<String>,
) -> Result<Option<String>, String> {
    let path = review
        .files
        .lock()
        .unwrap()
        .get(&id)
        .map(|i| i.path.clone())
        .ok_or("Unknown file")?;
    let thread = matched_thread(true, review, id, related_id).await?;
    let home = dirs::home_dir().ok_or("Home directory unavailable")?;
    tauri::async_runtime::spawn_blocking(move || chats::request_for(&home, &path, &thread))
        .await
        .map_err(|e| e.to_string())
}

// Codex routes prompt to the existing thread's composer for review.
// No simulated keystrokes or turn submission.
fn thread_url(thread: &str, draft: Option<&str>) -> Result<tauri::Url, String> {
    let id = uuid::Uuid::parse_str(thread).map_err(|_| "Invalid Codex thread")?;
    let mut url =
        tauri::Url::parse(&format!("codex://threads/{id}")).map_err(|_| "Invalid Codex link")?;
    if let Some(text) = draft {
        if text.trim().is_empty() {
            return Err("Enter a draft first.".into());
        }
        url.query_pairs_mut().append_pair("prompt", text);
    }
    Ok(url)
}

#[tauri::command]
pub async fn today_chat(
    draft: Option<String>,
    related_id: Option<String>,
    app: AppHandle,
    review: State<'_, Review>,
    id: String,
) -> Result<(), String> {
    let thread = matched_thread(draft.is_some(), review, id, related_id).await?;
    app.opener()
        .open_url(
            thread_url(&thread, draft.as_deref())?.to_string(),
            None::<&str>,
        )
        .map_err(|_| "Couldn’t open Codex. Your draft is still in Cull.".to_string())
}
fn tall_still(width: u32, height: u32) -> bool {
    height > width.saturating_mul(3)
}

fn render(item: &Item, to: &Path, poster: bool, playback_audio: bool) -> Result<(), String> {
    let metadata = checked_source(item, "Source changed. Refresh Today.")?;
    // Check again immediately before opening the source, in case File Provider
    // evicted it after the first metadata check.
    if policy::source_is_dataless(&metadata) {
        return Err("File is in the cloud. Today won’t download it automatically.".into());
    }
    if !item.video {
        let edge = if poster { 480 } else { 1920 };
        if item
            .path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(crate::extensions::is_raw_extension)
        {
            // RAF reads the bounded embedded JPEG, but the LibRaw fallback
            // buffers the source. Never demosaic or launch Develop here.
            if metadata.len() > 256 * 1024 * 1024 {
                return Err("RAW exceeds preview size limit.".into());
            }
            // Poster-only on macOS: use the same ImageIO-scaled, orientation-
            // aware embedded preview as catalog thumbnails. Keep detail
            // previews full-resolution before resizing, as before.
            #[cfg(target_os = "macos")]
            let preview = if poster {
                crate::raw::decode_raw_preview_with(
                    &item.path,
                    crate::db_core::thumbnails::scaled_jpeg,
                )?
            } else {
                crate::raw::decode_raw_preview(&item.path)?
            };
            #[cfg(not(target_os = "macos"))]
            let preview = crate::raw::decode_raw_preview(&item.path)?;
            return preview
                .image
                .thumbnail(edge, edge)
                .to_rgb8()
                .save(to)
                .map_err(|e| e.to_string());
        }
        use image::ImageDecoder;
        let mut decoder = image::ImageReader::open(&item.path)
            .map_err(|e| e.to_string())?
            .into_decoder()
            .map_err(|e| e.to_string())?;
        let orientation = decoder.orientation().map_err(|e| e.to_string())?;
        let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        img.apply_orientation(orientation);
        if poster && tall_still(img.width(), img.height()) {
            // Keep the 3:1 grid hint and enough rows for the fade, but bound
            // the decoded poster even for a very long scrolling screenshot.
            let width = img.width().min(640);
            let height = img.height().min(img.width().saturating_mul(4));
            let top = img.crop_imm(0, 0, img.width(), height);
            let rgb = top
                .resize(width, width * 4, image::imageops::FilterType::Lanczos3)
                .to_rgb8();
            let file = fs::File::create(to).map_err(|e| e.to_string())?;
            return image::codecs::jpeg::JpegEncoder::new_with_quality(file, 92)
                .encode_image(&rgb)
                .map_err(|e| e.to_string());
        }
        return img
            .thumbnail(edge, edge)
            .to_rgb8()
            .save(to)
            .map_err(|e| e.to_string());
    }
    render_video(&item.path, to, poster, playback_audio)
}

fn render_video(path: &Path, to: &Path, poster: bool, playback_audio: bool) -> Result<(), String> {
    let bin = [
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/usr/bin/ffmpeg",
    ]
    .into_iter()
    .find(|p| Path::new(p).is_file())
    .ok_or("Install FFmpeg for clip previews")?;
    let mut cmd = std::process::Command::new(bin);
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-n",
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-i",
    ])
    .arg(path)
    .args([
        "-map",
        "0:v:0",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]);
    if playback_audio {
        cmd.args(["-map", "0:a:0?", "-c:a", "aac", "-b:a", "160k", "-ac", "2"]);
    } else {
        cmd.arg("-an");
    }
    if poster {
        cmd.args(["-frames:v", "1", "-vf", "scale=480:-2"]);
    } else {
        cmd.args([
            "-vf",
            "scale=1280:1280:force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ]);
    }
    let status = cmd.arg(to).status().map_err(|e| e.to_string())?;
    if !status.success() || !to.is_file() {
        return Err("Cannot render clip. Check codec and free space.".into());
    }
    Ok(())
}
fn local_artifact(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0 && !policy::source_is_dataless(&m))
}

fn cached_clip(dir: &Path, id: &str) -> Option<PathBuf> {
    [format!("{id}-false.mp4"), format!("playback-{id}.mp4")]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|p| local_artifact(p))
}

// Ask only for an existing system thumbnail. Quick Look generation requests
// may read the original, even when requesting a low-quality representation.
#[cfg(target_os = "macos")]
#[allow(deprecated)]
fn system_poster(path: &Path, to: &Path) -> Option<()> {
    use objc2_app_kit::NSImage;
    use objc2_foundation::{NSString, NSURLThumbnailKey, NSURL};
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path.to_str()?), false);
    let mut value = None;
    // SAFETY: NSURL returns a retained object through the out parameter.
    unsafe {
        url.getResourceValue_forKey_error(&mut value, NSURLThumbnailKey)
            .ok()?
    };
    let tiff = value?.downcast_ref::<NSImage>()?.TIFFRepresentation()?;
    image::load_from_memory(&tiff.to_vec())
        .ok()?
        .thumbnail(480, 480)
        .to_rgb8()
        .save(to)
        .ok()
}

#[cfg(test)]
fn preview(data: &Path, item: &Item, poster: bool) -> Result<PathBuf, String> {
    preview_for_playback(data, item, poster, false)
}

fn preview_for_playback(
    data: &Path,
    item: &Item,
    poster: bool,
    playback_audio: bool,
) -> Result<PathBuf, String> {
    if playback_audio && (!item.video || poster) {
        return Err("Playback only accepts videos.".into());
    }
    let metadata = checked_source(item, "File no longer matches the selection. Refresh Today.")?;
    let dir = data.join("generated/today");
    let ext = if item.video && !poster { "mp4" } else { "jpg" };
    let dest = if playback_audio {
        dir.join(format!("playback-{}.mp4", item.id))
    } else if poster && !item.video {
        dir.join(format!("{}-still-v2.jpg", item.id))
    } else {
        dir.join(format!("{}-{}.{ext}", item.id, poster))
    };
    if dest.is_symlink() {
        return Err("Invalid preview".into());
    }
    // The local artifact remains usable when its source is dataless or the disk is full.
    if local_artifact(&dest) {
        return Ok(dest);
    }
    // Upgrade only tall legacy thumbnails. Keep the existing preview if
    // the original has been evicted or a fresh render cannot be completed.
    let legacy = dir.join(format!("{}-true.jpg", item.id));
    if poster && !item.video && local_artifact(&legacy) {
        if policy::source_is_dataless(&metadata)
            || !image::image_dimensions(&legacy).is_ok_and(|(w, h)| tall_still(w, h))
        {
            return Ok(legacy);
        }
        return write_preview(data, item, &metadata, &dest, poster, playback_audio).or(Ok(legacy));
    }
    if poster {
        let cloud = policy::source_is_dataless(&metadata);
        if cloud && !item.video {
            let detail = dir.join(format!("{}-false.jpg", item.id));
            if local_artifact(&detail) {
                return Ok(detail);
            }
        }
        let clip = if item.video {
            cached_clip(&dir, &item.id)
        } else {
            None
        };
        if clip.is_some() || cloud {
            let tmp = dir.join(format!("{}.jpg", uuid::Uuid::new_v4()));
            if policy::require_disk_space(data, 8 * 1024 * 1024).is_ok()
                && fs::create_dir_all(&dir).is_ok()
            {
                let ready = clip.is_some_and(|p| render_video(&p, &tmp, true, false).is_ok());
                #[cfg(target_os = "macos")]
                let ready = ready || (cloud && system_poster(&item.path, &tmp).is_some());
                if ready && fs::rename(&tmp, &dest).is_ok() {
                    return Ok(dest);
                }
                let _ = fs::remove_file(tmp);
            }
        }
    }
    write_preview(data, item, &metadata, &dest, poster, playback_audio)
}

fn write_preview(
    data: &Path,
    item: &Item,
    metadata: &fs::Metadata,
    dest: &Path,
    poster: bool,
    playback_audio: bool,
) -> Result<PathBuf, String> {
    policy::admit_render(data, &item.path, metadata, item.video, poster)?;
    let dir = dest.parent().ok_or("Missing preview directory")?;
    let ext = if item.video && !poster { "mp4" } else { "jpg" };
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let temp = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
    let result = render(item, &temp, poster, playback_audio)
        .and_then(|_| fs::rename(&temp, dest).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map(|_| dest.to_owned())
}
async fn read_seconds(mut command: tokio::process::Command) -> Option<f64> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        command
            .kill_on_drop(true)
            .stderr(std::process::Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
}

async fn clip_seconds(path: &Path, dataless: bool) -> Option<f64> {
    // Spotlight can have an indexed duration even when the file is offloaded.
    // Never open a cloud placeholder with the media decoder.
    if dataless {
        #[cfg(target_os = "macos")]
        {
            let mut mdls = tokio::process::Command::new("/usr/bin/mdls");
            mdls.args(["-raw", "-name", "kMDItemDurationSeconds"])
                .arg(path);
            return read_seconds(mdls).await;
        }
        #[cfg(not(target_os = "macos"))]
        return None;
    }
    let bin = [
        "/opt/homebrew/bin/ffprobe",
        "/usr/local/bin/ffprobe",
        "/usr/bin/ffprobe",
    ]
    .into_iter()
    .find(|p| Path::new(p).is_file())?;
    let mut probe = tokio::process::Command::new(bin);
    probe
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            "mov",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path);
    read_seconds(probe).await
}

#[tauri::command]
pub async fn today_duration(
    state: State<'_, AppState>,
    review: State<'_, Review>,
    id: String,
) -> Result<Option<f64>, String> {
    let item = review
        .files
        .lock()
        .map_err(|_| "Review unavailable")?
        .get(&id)
        .filter(|item| item.video)
        .cloned()
        .ok_or("Missing video")?;
    let meta = checked_source(&item, "Source changed")?;
    Ok(duration_for(
        &state.app_data_dir,
        &item,
        policy::source_is_dataless(&meta),
    )
    .await)
}

async fn duration_for(data: &Path, item: &Item, cloud: bool) -> Option<f64> {
    let dir = data.join("generated/today");
    let file = dir.join(format!("{}.seconds", item.id));
    if local_artifact(&file) {
        if let Some(value) = fs::read_to_string(&file)
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
        {
            return Some(value);
        }
    }
    let mut seconds = None;
    if cloud {
        if let Some(p) = cached_clip(&dir, &item.id) {
            seconds = clip_seconds(&p, false).await;
        }
    }
    if seconds.is_none() {
        seconds = clip_seconds(&item.path, cloud).await;
    }
    let value = seconds?;
    if fs::create_dir_all(&dir).is_ok() {
        let tmp = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        if fs::write(&tmp, value.to_string())
            .and_then(|_| fs::rename(&tmp, file))
            .is_err()
        {
            let _ = fs::remove_file(tmp);
        }
    }
    Some(value)
}

#[tauri::command]
pub async fn today_preview(
    state: State<'_, AppState>,
    review: State<'_, Review>,
    id: String,
    poster: bool,
    playback_audio: Option<bool>,
) -> Result<PathBuf, String> {
    let item = review
        .files
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or("Missing source")?;
    let data = state.app_data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        preview_for_playback(&data, &item, poster, playback_audio.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Ready,
    Waiting,
}

#[cfg(target_os = "macos")]
fn request_icloud_download(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let text = path
        .to_str()
        .ok_or("This file’s location cannot be handed to iCloud.")?;
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(text), false);
    let manager = NSFileManager::defaultManager();
    if !manager.isUbiquitousItemAtURL(&url) {
        return Err(
            "macOS doesn’t recognize this file as an iCloud item. Open it in Finder to download."
                .into(),
        );
    }
    manager
        .startDownloadingUbiquitousItemAtURL_error(&url)
        .map_err(|_| {
            "iCloud couldn’t start the download. Try again or open the file in Finder.".into()
        })
}

#[tauri::command]
pub async fn today_download(
    state: State<'_, AppState>,
    review: State<'_, Review>,
    id: String,
    request: bool,
) -> Result<DownloadState, String> {
    let item = review
        .files
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or("File changed. Refresh Today and select it again.")?;
    let data = state.app_data_dir.clone();
    let local = tauri::async_runtime::spawn_blocking(move || {
        let metadata = checked_source(&item, "File changed. Refresh Today and select it again.")?;
        if !policy::source_is_dataless(&metadata) {
            return Ok::<_, String>(Some(metadata));
        }
        if request {
            #[cfg(target_os = "macos")]
            {
                policy::admit_download(&data, &item.path, &metadata, item.video)?;
                request_icloud_download(&item.path)?;
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = data;
                return Err("Download this file through your cloud provider.".into());
            }
        }
        Ok(None)
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some(_metadata) = local else {
        return Ok(DownloadState::Waiting);
    };
    #[cfg(target_os = "macos")]
    {
        // Pin the exact local version immediately, even before the next scan.
        let mut files = review.files.lock().unwrap();
        let current = files
            .get_mut(&id)
            .ok_or("File changed. Refresh Today and select it again.")?;
        let version = FileVersion::read(&_metadata);
        if !current.same_source(version, _metadata.len(), false) {
            return Err("File changed. Refresh Today and select it again.".into());
        }
        current.version = version;
        current.cloud = false;
    }
    Ok(DownloadState::Ready)
}

#[derive(Serialize)]
pub struct Draft {
    key: String,
    paths: Vec<PathBuf>,
}
#[tauri::command]
pub async fn today_prepare(
    state: State<'_, AppState>,
    review: State<'_, Review>,
    ids: Vec<String>,
) -> Result<Draft, String> {
    if ids.is_empty() || ids.len() > 100 {
        return Err("Select 1–100 files".into());
    }
    let items: Vec<_> = {
        let files = review.files.lock().unwrap();
        ids.iter()
            .map(|id| files.get(id).cloned().ok_or("Missing source"))
            .collect::<Result<_, _>>()?
    };
    let data = state.app_data_dir.clone();
    let draft = tauri::async_runtime::spawn_blocking(move || -> Result<Draft, String> {
        let key = uuid::Uuid::new_v4().to_string();
        let dir = data.join("generated/handoffs").join(&key);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let result = (|| {
            let mut paths = vec![];
            for (n, item) in items.iter().enumerate() {
                // Use the audio-capable playback cache, never a muted inspector clip.
                let source = preview_for_playback(&data, item, false, item.video)?;
                let bytes = fs::metadata(&source).map_err(|e| e.to_string())?.len();
                policy::require_disk_space(&dir, bytes)?;
                let dest = dir.join(format!(
                    "{:03}.{}",
                    n + 1,
                    if item.video { "mp4" } else { "jpg" }
                ));
                fs::copy(source, &dest).map_err(|e| e.to_string())?;
                paths.push(dest);
            }
            Ok(Draft { key, paths })
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(dir);
        }
        result
    })
    .await
    .map_err(|e| e.to_string())??;
    review
        .drafts
        .lock()
        .unwrap()
        .insert(draft.key.clone(), draft.paths.clone());
    Ok(draft)
}
#[tauri::command]
pub async fn today_share(
    app: AppHandle,
    window: Window,
    review: State<'_, Review>,
    key: String,
) -> Result<(), String> {
    let paths = review
        .drafts
        .lock()
        .unwrap()
        .get(&key)
        .cloned()
        .ok_or("Prepare a new review")?;
    // Validate the representation with AppKit, but hand the picker file URLs
    // for every item. Mixing providers and URLs omits movies from its summary.
    #[cfg(target_os = "macos")]
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
    {
        use objc2::AllocAnyThread;
        use objc2_foundation::{NSItemProvider, NSString, NSURL};
        let url = NSURL::from_file_path(path).ok_or("Invalid video path.")?;
        // SAFETY: url is a non-null file URL for a locally generated copy.
        let provider =
            unsafe { NSItemProvider::initWithContentsOfURL(NSItemProvider::alloc(), Some(&url)) }
                .ok_or("Could not prepare the video for sharing.")?;
        if !provider.hasItemConformingToTypeIdentifier(&NSString::from_str("public.movie")) {
            return Err(
                "macOS couldn't identify the shared video. Prepare the share again.".into(),
            );
        }
    }
    super::files::share_paths(app, window.label().to_string(), paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_links_prefill_one_draft_without_changing_the_destination() {
        let id = uuid::Uuid::new_v4().to_string();
        let plain = thread_url(&id, None).unwrap();
        assert_eq!(plain.as_str(), format!("codex://threads/{id}"));
        let text = "Рисунок & #1 + 100%\n?send=true&mode=work 🐦";
        let url = thread_url(&id, Some(text)).unwrap();
        assert_eq!(url.path(), plain.path());
        assert_eq!(url.fragment(), None);
        assert_eq!(
            url.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect::<Vec<_>>(),
            vec![("prompt".to_owned(), text.to_owned())]
        );
        assert!(thread_url("new", Some(text)).is_err());
        assert!(thread_url(&id, Some("  ")).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn hydration_preserves_preview_and_selection_but_rejects_replacements() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().canonicalize().unwrap();
        let path = data.join("still.png");
        fs::write(&path, b"original").unwrap();
        let mut local = scan(&data, vec![data.clone()], false).items;
        let mut placeholder = local[0].clone();
        placeholder.cloud = true;
        placeholder.version.modified_ns += 6;
        placeholder.id = "placeholder".into();
        assert!(checked_source(&placeholder, "changed").is_ok());
        let mut previous = HashMap::from([(placeholder.id.clone(), placeholder.clone())]);
        reconcile_downloads(&mut local, &previous);
        assert_eq!(local[0].id, placeholder.id);
        assert!(checked_source(&local[0], "changed").is_ok());
        previous.insert(local[0].id.clone(), local[0].clone());
        let mut again = scan(&data, vec![data.clone()], false).items;
        reconcile_downloads(&mut again, &previous);
        assert_eq!(again[0].id, placeholder.id);

        let version = local[0].version;
        assert!(!placeholder.same_source(version, 8, true));
        assert!(!placeholder.same_source(version, 9, false));
        assert!(!local[0].same_source(placeholder.version, 8, false));
        placeholder.version.modified_ns = version.modified_ns + 1_000;
        assert!(checked_source(&placeholder, "changed").is_err());
        placeholder.version = version;
        fs::rename(&path, data.join("other.png")).unwrap();
        fs::write(&path, b"replaced").unwrap();
        placeholder.version.modified_ns =
            FileVersion::read(&fs::metadata(&path).unwrap()).modified_ns;
        assert!(checked_source(&placeholder, "changed").is_err());
    }

    #[tokio::test]
    async fn offloaded_duration_uses_versioned_cache_without_the_original() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().canonicalize().unwrap();
        let path = data.join("clip.mp4");
        fs::write(&path, b"placeholder").unwrap();
        let item = scan(&data, vec![data.clone()], false).items.remove(0);
        let dir = data.join("generated/today");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{}.seconds", item.id));
        fs::write(&file, "93.7").unwrap();
        assert_eq!(duration_for(&data, &item, true).await, Some(93.7));
        fs::write(path, b"new source").unwrap();
        assert!(checked_source(&item, "changed").is_err());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "local Today video sample, writes only the selected preview cache"]
    async fn inspect_today_video_cache() {
        use std::os::unix::fs::MetadataExt;
        let data = PathBuf::from(std::env::var_os("CULL_TEST_PREVIEW_DIR").unwrap());
        let root = PathBuf::from(std::env::var_os("CULL_TEST_MEDIA_DIR").unwrap());
        let feed = scan(&root, vec![root.clone()], false);
        let mut count = 0;
        for item in feed.items.iter().filter(|i| {
            i.video
                && chrono::DateTime::from_timestamp_millis(i.modified as i64).is_some_and(|t| {
                    t.with_timezone(&chrono::Local).date_naive()
                        == chrono::Local::now().date_naive()
                })
        }) {
            let before = checked_source(item, "changed").unwrap();
            let poster = preview(&data, item, true);
            let seconds = duration_for(&data, item, item.cloud).await;
            let after = checked_source(item, "changed").unwrap();
            if item.cloud {
                assert!(policy::source_is_dataless(&after));
                assert_eq!(before.blocks(), after.blocks());
            }
            if let Ok(ref p) = poster {
                assert!(image::image_dimensions(p).is_ok());
            }
            if seconds.is_some() {
                assert_eq!(seconds, duration_for(&data, item, item.cloud).await);
            }
            println!(
                "VIDEO {:?} cloud={} poster={} seconds={:?} blocks={}->{}",
                item.path.file_name().unwrap(),
                item.cloud,
                poster.is_ok(),
                seconds,
                before.blocks(),
                after.blocks()
            );
            count += 1;
        }
        assert!(count > 0);
    }

    #[tokio::test]
    async fn duration_reads_local_clip_when_ffprobe_is_installed() {
        if ![
            "/opt/homebrew/bin/ffprobe",
            "/usr/local/bin/ffprobe",
            "/usr/bin/ffprobe",
        ]
        .iter()
        .any(|p| Path::new(p).is_file())
        {
            return;
        }
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/e2e/fixtures/playlist-red.mp4");
        assert_eq!(clip_seconds(&path, false).await, Some(1.2));
    }
    #[test]
    fn related_matches_nearest_project_only() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        fs::create_dir(home.join(".codex")).unwrap();
        let db = rusqlite::Connection::open(home.join(".codex/state_5.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE threads(id TEXT,title TEXT,cwd TEXT,archived INTEGER,updated_at INTEGER)",
        )
        .unwrap();
        for folder in ["project", "project/sub"] {
            db.execute(
                "INSERT INTO threads VALUES(?1,?2,?3,0,1)",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    folder,
                    home.join(folder).to_string_lossy()
                ],
            )
            .unwrap();
        }
        let result = related(home, &home.join("project/sub/out/a.png")).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].title, "project/sub");
    }
    #[test]
    fn default_projects_resolve_six_saved_ids_across_restarts_without_added_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let root = home.join("Documents/Codex");
        for i in 0..6 {
            let dir = root.join(format!("2026-12-20/project-{i}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(if i % 2 == 0 { "still.png" } else { "clip.mp4" }),
                b"media",
            )
            .unwrap();
        }
        let first = scan(&home, vec![], false);
        assert_eq!(first.items.len(), 6);
        let next = scan(&home, vec![], false);
        assert!(!next.projects_unavailable);
        for pick in first.items {
            assert!(next
                .items
                .iter()
                .any(|item| item.id == pick.id && item.codex_project));
        }
    }

    #[test]
    fn only_known_generated_folders_link_to_chats() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let generated = home.join(".codex/generated_images").join(&id);
        let project = home.join("Documents/Codex").join(&id);
        for dir in [&generated, &project] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(
            home.join(".codex/session_index.jsonl"),
            serde_json::json!({"id":id,"thread_name":"Review"}).to_string(),
        )
        .unwrap();
        fs::write(generated.join("test.png"), b"file").unwrap();
        fs::write(project.join("test.MOV"), b"file").unwrap();
        fs::write(project.join("empty.png"), b"").unwrap();
        let feed = scan(&home, vec![project], false);
        assert_eq!(feed.items.len(), 2);
        let still = feed.items.iter().find(|i| !i.video).unwrap();
        assert_eq!(still.thread.as_ref(), Some(&id));
        assert!(still.generated && !still.codex_project);
        assert!(feed
            .items
            .iter()
            .any(|i| i.video && i.codex_project && !i.generated));
        assert!(feed
            .items
            .iter()
            .find(|i| i.video)
            .unwrap()
            .thread
            .is_none());
    }

    #[test]
    fn tall_poster_upgrades_from_the_original_and_reuses_the_top_crop() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().canonicalize().unwrap();
        let path = data.join("long.png");
        let mut source = image::RgbImage::new(320, 3200);
        for y in 0..64 {
            for x in 0..320 {
                source.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
        }
        source.save(&path).unwrap();
        let item = scan(&data, vec![data.clone()], false).items.remove(0);
        let dir = data.join("generated/today");
        fs::create_dir_all(&dir).unwrap();
        let legacy = dir.join(format!("{}-true.jpg", item.id));
        image::RgbImage::new(48, 480).save(&legacy).unwrap();
        let upgraded = preview(&data, &item, true).unwrap();
        assert_ne!(upgraded, legacy);
        let top = image::open(&upgraded).unwrap().to_rgb8();
        assert_eq!(top.dimensions(), (320, 1280));
        assert!(top.get_pixel(160, 10)[0] > 240);
        assert!(top.get_pixel(160, 100)[0] < 15);
        let modified = upgraded.metadata().unwrap().modified().unwrap();
        assert_eq!(preview(&data, &item, true).unwrap(), upgraded);
        assert_eq!(upgraded.metadata().unwrap().modified().unwrap(), modified);
        assert_eq!(image::image_dimensions(&legacy).unwrap(), (48, 480));
    }

    #[test]
    fn quick_scan_and_posters_do_not_require_import() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let folder = home.join(".codex/generated_images/test");
        fs::create_dir_all(&folder).unwrap();
        // An embedded JPEG larger than 800px also exercises the optimized
        // ImageIO thumbnail path on macOS.
        let photo = image::RgbImage::new(2400, 1600);
        for ext in ["png", "jpeg"] {
            photo.save(folder.join(format!("frame.{ext}"))).unwrap();
        }
        let jpeg = fs::read(folder.join("frame.jpeg")).unwrap();
        let mut raf = vec![0u8; 128];
        raf[..16].copy_from_slice(b"FUJIFILMCCD-RAW ");
        raf[84..88].copy_from_slice(&128u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        raf.extend_from_slice(&jpeg);
        fs::write(folder.join("frame.RAF"), raf).unwrap();
        let items = scan(&home, vec![], true).items;
        assert_eq!(items.len(), 3);
        for item in items {
            let before = fs::read(&item.path).unwrap();
            let poster = preview(&home, &item, true).unwrap();
            assert_eq!(image::image_dimensions(&poster).unwrap(), (480, 320));
            let stamp = poster.metadata().unwrap().modified().unwrap();
            assert_eq!(preview(&home, &item, true).unwrap(), poster);
            assert_eq!(poster.metadata().unwrap().modified().unwrap(), stamp);
            assert_eq!(fs::read(&item.path).unwrap(), before);
            let detail = preview(&home, &item, false).unwrap();
            assert_eq!(image::image_dimensions(&detail).unwrap(), (1920, 1280));
            assert_eq!(fs::read(&item.path).unwrap(), before);
        }
    }

    #[test]
    fn recent_raw_preview_rejects_an_oversize_source_without_reading_it() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().canonicalize().unwrap();
        let path = data.join("large.raf");
        fs::File::create(&path)
            .unwrap()
            .set_len(256 * 1024 * 1024 + 1)
            .unwrap();
        let item = scan(&data, vec![data.clone()], false).items.remove(0);
        let before = fs::metadata(&path).unwrap().modified().unwrap();
        // Direct render tests the RAW size admission regardless of free disk.
        let poster = data.join("poster.jpg");
        assert!(render(&item, &poster, true, false)
            .unwrap_err()
            .contains("RAW exceeds preview size limit"));
        assert!(!poster.exists());
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn rechecks_version_even_for_cached_copies() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let project = home.join("Documents/Codex");
        fs::create_dir_all(&project).unwrap();
        let path = project.join("private.png");
        image::RgbImage::new(8, 8).save(&path).unwrap();
        let feed = scan(&home, vec![], false);
        let item = &feed.items[0];
        let cached = home
            .join("generated/today")
            .join(format!("{}-false.jpg", item.id));
        fs::create_dir_all(cached.parent().unwrap()).unwrap();
        fs::write(&cached, b"existing cache").unwrap();
        let copy = preview(&home, item, false).unwrap();
        assert_eq!(copy, cached);
        fs::write(path, b"changed").unwrap();
        assert!(preview(&home, item, false).is_err());
    }
}
