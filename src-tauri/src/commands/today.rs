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

#[derive(Clone, Serialize)]
pub struct Item {
    pub id: String,
    pub path: PathBuf,
    pub modified: u64,
    pub video: bool,
    pub generated: bool,
    pub thread: Option<String>,
    pub title: Option<String>,
}
#[derive(Serialize)]
pub struct Feed {
    items: Vec<Item>,
    folders: Vec<PathBuf>,
    skipped: usize,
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
fn inspect(path: &Path) -> Option<(String, u64, bool)> {
    let video = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" | "mov" => true,
        "png" | "jpg" | "jpeg" | "webp" => false,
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
    Some((id, time.as_millis() as u64, video))
}
// The local desktop index is optional. Its schema is private to the host app.
// Only look up threads for the opened file's ancestor projects, never messages.
#[derive(Serialize)]
pub struct Related {
    id: String,
    title: String,
}
fn related(home: &Path, path: &Path) -> rusqlite::Result<Vec<Related>> {
    use rusqlite::{Connection, OpenFlags};
    let db = Connection::open_with_flags(
        home.join(".codex/state_5.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    let mut statement=db.prepare("SELECT id, substr(title,1,100) FROM threads WHERE archived=0 AND cwd=?1 ORDER BY updated_at DESC LIMIT 20")?;
    for directory in path.ancestors().skip(1) {
        if directory == home
            || directory == home.join("Documents")
            || directory == home.join("Documents/Codex")
            || directory.parent().is_none()
        {
            break;
        }
        let mut chats = Vec::new();
        let mut rows = statement.query([directory.to_string_lossy().as_ref()])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if uuid::Uuid::parse_str(&id).is_ok() {
                chats.push(Related {
                    id,
                    title: row.get(1)?,
                });
            }
        }
        if !chats.is_empty() {
            return Ok(chats);
        }
    }
    Ok(Vec::new())
}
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
    Ok(related(&home, &path).unwrap_or_default())
}

fn scan(home: &Path, folders: Vec<PathBuf>, quick: bool) -> Feed {
    let codex = home.join(".codex");
    let generated = codex.join("generated_images");
    let mut projects = home.join("Documents/Codex");
    if quick {
        projects.push(chrono::Local::now().format("%Y-%m-%d").to_string());
    }
    let mut names = HashMap::new();
    if let Ok(index) = fs::read_to_string(codex.join("session_index.jsonl")) {
        for line in index.lines() {
            if let Ok(row) = serde_json::from_str::<serde_json::Value>(line) {
                if let (Some(id), Some(name)) = (row["id"].as_str(), row["thread_name"].as_str()) {
                    names.insert(id.to_owned(), name.to_owned());
                }
            }
        }
    }
    let mut found = HashMap::new();
    let mut skipped = 0;
    for root in [&generated, &projects]
        .into_iter()
        .chain(folders.iter().filter(|_| !quick))
    {
        if !root.exists() {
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
            let Some((id, modified, video)) = inspect(path) else {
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
                    id,
                    path: path.to_owned(),
                    modified,
                    video,
                    generated: rel.is_some(),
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
    *review.files.lock().unwrap() = feed
        .items
        .iter()
        .map(|i| (i.id.clone(), i.clone()))
        .collect();
    Ok(feed)
}
#[tauri::command]
pub async fn today_chat(
    related_id: Option<String>,
    app: AppHandle,
    review: State<'_, Review>,
    id: String,
) -> Result<(), String> {
    let thread = if let Some(candidate) = related_id {
        today_related(review, id)
            .await?
            .into_iter()
            .find(|r| r.id == candidate)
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
    app.opener()
        .open_url(format!("codex://threads/{thread}"), None::<&str>)
        .map_err(|e| e.to_string())
}
fn render(item: &Item, to: &Path, poster: bool) -> Result<(), String> {
    if !matches!(inspect(&item.path),Some((id,_,_)) if id==item.id) {
        return Err("Source changed. Refresh Today.".into());
    }
    if !item.video {
        use image::ImageDecoder;
        let mut decoder = image::ImageReader::open(&item.path)
            .map_err(|e| e.to_string())?
            .into_decoder()
            .map_err(|e| e.to_string())?;
        let orientation = decoder.orientation().map_err(|e| e.to_string())?;
        let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        img.apply_orientation(orientation);
        let edge = if poster { 480 } else { 1920 };
        return img
            .thumbnail(edge, edge)
            .to_rgb8()
            .save(to)
            .map_err(|e| e.to_string());
    }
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
    .arg(&item.path)
    .args([
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
    ]);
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
fn preview(data: &Path, item: &Item, poster: bool) -> Result<PathBuf, String> {
    if !matches!(inspect(&item.path),Some((id,_,_)) if id==item.id) {
        return Err("File no longer matches the selection. Refresh Today.".into());
    }
    let dir = data.join("generated/today");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ext = if item.video && !poster { "mp4" } else { "jpg" };
    let dest = dir.join(format!("{}-{}.{ext}", item.id, poster));
    if dest.is_symlink() {
        return Err("Invalid preview".into());
    }
    if !dest.exists() {
        let temp = dir.join(format!("{}.{ext}", uuid::Uuid::new_v4()));
        render(item, &temp, poster)?;
        fs::rename(temp, &dest).map_err(|e| e.to_string())?;
    }
    Ok(dest)
}
#[tauri::command]
pub async fn today_preview(
    state: State<'_, AppState>,
    review: State<'_, Review>,
    id: String,
    poster: bool,
) -> Result<PathBuf, String> {
    let item = review
        .files
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or("Missing source")?;
    let data = state.app_data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || preview(&data, &item, poster))
        .await
        .map_err(|e| e.to_string())?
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
        let mut paths = vec![];
        for (n, item) in items.iter().enumerate() {
            let source = preview(&data, item, false)?;
            let dest = dir.join(format!(
                "{:03}.{}",
                n + 1,
                if item.video { "mp4" } else { "jpg" }
            ));
            fs::copy(source, &dest).map_err(|e| e.to_string())?;
            paths.push(dest);
        }
        Ok(Draft { key, paths })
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
    super::files::share_paths(app, window.label().to_string(), paths)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(feed
            .items
            .iter()
            .find(|i| i.video)
            .unwrap()
            .thread
            .is_none());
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
        let copy = preview(&home, item, false).unwrap();
        assert_eq!(copy.extension().unwrap(), "jpg");
        fs::write(path, b"changed").unwrap();
        assert!(preview(&home, item, false).is_err());
    }
}
