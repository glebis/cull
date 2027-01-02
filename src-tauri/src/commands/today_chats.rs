//! Optional, read-only local Codex evidence. Keep only file references in memory.
use super::*;
use rusqlite::{Connection, OpenFlags};
use std::{
    io::{BufRead, BufReader, Read},
    sync::{Arc, LazyLock},
    time::SystemTime,
};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub(super) enum Evidence {
    Folder,
    Reference,
    Reply,
    Verified,
}

#[derive(Serialize)]
pub struct Related {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) evidence: Evidence,
    pub(super) provider: &'static str,
}
pub(super) fn guardian(title: &str) -> bool {
    title
        .trim()
        .to_ascii_lowercase()
        .starts_with("guardian review")
}
#[derive(Default)]
struct References {
    paths: HashMap<PathBuf, Evidence>,
    checksums: HashMap<String, String>,
}
struct Cached {
    modified: SystemTime,
    size: u64,
    references: Arc<References>,
}
static CACHE: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(Default::default);

fn decoded(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut out = Vec::new();
    while let Some(c) = bytes.next() {
        if c == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
        } else {
            out.push(c)
        }
    }
    String::from_utf8(out).ok()
}

impl References {
    fn record(&mut self, root: &Path, raw: &str, evidence: Evidence) {
        let raw = raw.strip_prefix("file://").unwrap_or(raw);
        let path = root.join(raw.strip_prefix("./").unwrap_or(raw));
        if path.starts_with(root)
            && path.extension().is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().to_str(),
                    Some("jpg" | "jpeg" | "png" | "webp" | "mp4" | "mov")
                )
            })
        {
            let entry = self.paths.entry(path).or_insert(evidence);
            *entry = (*entry).max(evidence);
        }
    }
    fn ingest(&mut self, root: &Path, line: &[u8]) {
        if let Ok(event) = serde_json::from_slice(line) {
            self.ingest_event(root, &event)
        }
    }
    fn ingest_event(&mut self, root: &Path, event: &serde_json::Value) {
        static LINKS: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"\]\(([^)\n]+)\)").unwrap());
        static CHECKSUM: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?:SHA2-256|SHA256)\(([^)\n]+)\)= ([0-9a-fA-F]{64})\b").unwrap()
        });
        if event["type"] != "response_item" {
            return;
        }
        let payload = &event["payload"];
        let role = payload["type"].as_str().unwrap_or_default();
        if role == "message" && payload["role"] != "assistant" {
            return;
        }
        let mut extract = |text: &str| {
            if matches!(role, "custom_tool_call_output" | "function_call_output") {
                for cap in CHECKSUM.captures_iter(text) {
                    self.checksums
                        .insert(cap[1].to_owned(), cap[2].to_ascii_lowercase());
                }
                return;
            }
            if role == "message" {
                for cap in LINKS.captures_iter(text) {
                    if let Some(target) = decoded(&cap[1]) {
                        self.record(root, &target, Evidence::Reply);
                    }
                }
            }
            // Only path tokens qualify. A basename or directory listing is insufficient.
            for value in text.split(|c: char| c.is_whitespace() || "'\"()`;,=<>[]".contains(c)) {
                if value.contains('/') {
                    self.record(root, value, Evidence::Reference);
                }
            }
        };
        match role {
            "message" => {
                if let Some(parts) = payload["content"].as_array() {
                    for part in parts {
                        if let Some(t) = part["text"].as_str() {
                            extract(t)
                        }
                    }
                }
            }
            "custom_tool_call" | "function_call" => extract(
                payload["input"]
                    .as_str()
                    .or(payload["arguments"].as_str())
                    .unwrap_or_default(),
            ),
            "custom_tool_call_output" | "function_call_output" => {
                if let Some(items) = payload["output"].as_array() {
                    for item in items {
                        if let Some(t) = item["text"].as_str() {
                            extract(t)
                        }
                    }
                } else if let Some(t) = payload["output"].as_str() {
                    extract(t)
                }
            }
            _ => {}
        }
    }
}

fn local_rollout(home: &Path, rollout: &Path) -> Option<(PathBuf, fs::Metadata)> {
    let path = rollout.canonicalize().ok()?;
    if !path.starts_with(home.join(".codex/sessions")) || path.extension()? != "jsonl" {
        return None;
    }
    let meta = path.metadata().ok()?;
    if !meta.is_file() || policy::source_is_dataless(&meta) {
        return None;
    }
    Some((path, meta))
}

fn references(home: &Path, root: &Path, rollout: &Path) -> Option<Arc<References>> {
    let (path, meta) = local_rollout(home, rollout)?;
    let modified = meta.modified().ok()?;
    if let Some(c) = CACHE.lock().ok()?.get(&path) {
        if c.modified == modified && c.size == meta.len() {
            return Some(c.references.clone());
        }
    }
    let mut result = References::default();
    read_events(&path, 512 * 1024, |line| {
        result.ingest(root, line);
        true
    })?;
    let references = Arc::new(result);
    let mut cache = CACHE.lock().ok()?;
    if cache.len() >= 32 {
        cache.clear()
    }
    cache.insert(
        path,
        Cached {
            size: meta.len(),
            modified,
            references: references.clone(),
        },
    );
    Some(references)
}

fn read_events(path: &Path, limit: u64, mut visit: impl FnMut(&[u8]) -> bool) -> Option<()> {
    let mut reader = BufReader::with_capacity(65536, fs::File::open(path).ok()?);
    let mut buf = Vec::new();
    // Bound a record even when a session contains inline media.
    loop {
        buf.clear();
        let n = reader
            .by_ref()
            .take(limit)
            .read_until(b'\n', &mut buf)
            .ok()?;
        if n == 0 {
            break;
        }
        if n as u64 == limit && buf.last() != Some(&b'\n') {
            reader.skip_until(b'\n').ok()?;
            continue;
        }
        if !visit(&buf) {
            break;
        }
    }
    Some(())
}

// Extract only a single literal prompt. Never evaluate code from a session.
fn image_prompt(input: &str) -> Option<String> {
    static PROMPT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?s)(?:^|[,{])\s*["']?prompt["']?\s*:\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)\s*[,}]"#).unwrap()
    });
    let (_, args) = input.split_once("image_gen__imagegen(")?;
    if args.contains("image_gen__imagegen(") {
        return None;
    }
    let literal = PROMPT.captures(args)?.get(1)?.as_str();
    let text: String = if literal.starts_with('"') {
        serde_json::from_str(literal).ok()?
    } else {
        let text = &literal[1..literal.len() - 1];
        if literal.starts_with('`') && text.contains("${") {
            return None;
        }
        text.replace("\\n", "\n")
            .replace("\\'", "'")
            .replace("\\`", "`")
    };
    (!text.trim().is_empty()).then_some(text)
}

// Image bytes can dwarf the text. Increase the line bound only for a selected
// generated image, and deserialize large outputs only if they mention its path.
fn generation_for(log: &Path, path: &Path) -> Option<String> {
    let target = path.to_str()?;
    let mut pending = HashMap::new();
    let mut result = None;
    read_events(log, 32 * 1024 * 1024, |line| {
        if line.len() > 512 * 1024 && !String::from_utf8_lossy(line).contains(target) {
            return true;
        }
        let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else {
            return true;
        };
        if event["type"] != "response_item" {
            return true;
        }
        let payload = &event["payload"];
        let Some(id) = payload["call_id"].as_str() else {
            return true;
        };
        match payload["type"].as_str() {
            Some("custom_tool_call") => {
                if let Some(prompt) = payload["input"].as_str().and_then(image_prompt) {
                    pending.insert(id.to_owned(), prompt);
                }
            }
            Some("custom_tool_call_output") => {
                if let Some(prompt) = pending.remove(id) {
                    let matched = payload["output"].as_array().is_some_and(|parts| {
                        parts
                            .iter()
                            .filter_map(|part| part["text"].as_str())
                            .any(|text| text.split_whitespace().any(|token| token == target))
                    });
                    if matched {
                        result = Some(prompt);
                        return false;
                    }
                }
            }
            _ => {}
        }
        true
    })?;
    result
}

// Only read request text for the file and chat the user explicitly opened.
// Never use the session title or an unrelated later turn as a generation prompt.
pub(super) fn request_for(home: &Path, path: &Path, thread: &str) -> Option<String> {
    let db = Connection::open_with_flags(
        home.join(".codex/state_5.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let (root,log):(String,String)=db.query_row(
        "SELECT cwd,rollout_path FROM threads WHERE id=?1 AND lower(trim(title)) NOT LIKE 'guardian review%'",
        [thread], |row| Ok((row.get(0)?,row.get(1)?))).ok()?;
    let (log, _) = local_rollout(home, Path::new(&log))?;
    let mut request = None;
    let mut found = None;
    let mut best = Evidence::Folder;
    let generated = home.join(".codex/generated_images").join(thread);
    if path.parent() == Some(generated.as_path()) {
        if let Some(prompt) = generation_for(&log, path) {
            return Some(prompt);
        }
    }
    read_events(&log, 512 * 1024, |line| {
        if let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) {
            let payload = &event["payload"];
            if event["type"] == "response_item"
                && payload["type"] == "message"
                && payload["role"] == "user"
            {
                request = payload["content"].as_array().and_then(|parts| {
                    parts
                        .iter()
                        .rev()
                        .filter(|part| part["type"] == "input_text")
                        .filter_map(|part| part["text"].as_str())
                        .map(str::trim)
                        .find(|t| {
                            !t.is_empty()
                                && !t.starts_with("# AGENTS.md")
                                && !t.starts_with("<environment_context>")
                        })
                        .map(|t| t.chars().take(4000).collect())
                });
                return true;
            }
            if event["type"] == "event_msg" && payload["type"] == "user_message" {
                request = payload["message"]
                    .as_str()
                    .map(|t| t.trim().chars().take(4000).collect::<String>())
                    .filter(|t| !t.is_empty());
                return true;
            }
            if path.starts_with(&generated)
                && (payload["type"] == "image_generation_end"
                    || payload["type"] == "image_generation_call")
            {
                let saved = payload["saved_path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == path);
                let matches_id = ["call_id", "id"]
                    .iter()
                    .filter_map(|k| payload[*k].as_str())
                    .any(|id| path.file_stem().and_then(|v| v.to_str()) == Some(id));
                if saved || matches_id {
                    found = request.clone();
                    return false;
                }
            }
            if request.is_some() {
                let mut refs = References::default();
                refs.ingest_event(Path::new(&root), &event);
                if let Some(&evidence) = refs.paths.get(path) {
                    if evidence > best {
                        best = evidence;
                        found = request.clone();
                    }
                }
            }
        }
        true
    })?;
    found
}

fn digest(path: &Path) -> Option<String> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return None;
    }
    if policy::source_is_dataless(&meta) {
        return None;
    }
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).ok()?;
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Some(hex::encode(hash.finalize()))
}

pub(super) fn related(home: &Path, path: &Path) -> rusqlite::Result<Vec<Related>> {
    let db = Connection::open_with_flags(
        home.join(".codex/state_5.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    let has_rollouts = db
        .prepare("SELECT rollout_path FROM threads LIMIT 0")
        .is_ok();
    let column = if has_rollouts { "rollout_path" } else { "NULL" };
    let mut statement = db.prepare(&format!(
        "SELECT id, substr(title,1,160), {column} FROM threads
      WHERE archived=0 AND cwd=?1 AND lower(trim(title)) NOT LIKE 'guardian review%'
      ORDER BY updated_at DESC LIMIT 200"
    ))?;
    let mut exact = vec![];
    let mut fallback = vec![];
    let mut checksum = None;
    for directory in path.ancestors().skip(1) {
        if directory == home
            || directory == home.join("Documents")
            || directory == home.join("Documents/Codex")
            || directory.parent().is_none()
        {
            break;
        }
        let mut candidates = vec![];
        {
            let mut rows = statement.query([directory.to_string_lossy().as_ref()])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let title: String = row.get(1)?;
                if uuid::Uuid::parse_str(&id).is_ok() && !guardian(&title) {
                    candidates.push((
                        Related {
                            id,
                            title,
                            evidence: Evidence::Folder,
                            provider: "codex",
                        },
                        row.get::<_, Option<String>>(2)?,
                    ));
                }
            }
        }
        let nearest = fallback.is_empty();
        for (mut chat, rollout) in candidates {
            if let Some(index) = rollout.and_then(|r| references(home, directory, Path::new(&r))) {
                if let Some(&evidence) = index.paths.get(path) {
                    chat.evidence = evidence;
                    if let Some(expected) = index
                        .checksums
                        .get(path.to_string_lossy().as_ref())
                        .or_else(|| {
                            path.file_name()?
                                .to_str()
                                .and_then(|n| index.checksums.get(n))
                        })
                    {
                        if let Some(actual) = checksum.get_or_insert_with(|| digest(path)).as_ref()
                        {
                            chat.evidence = if actual == expected {
                                Evidence::Verified
                            } else {
                                Evidence::Reference
                            };
                        }
                    }
                }
            }
            if chat.evidence > Evidence::Folder {
                exact.push(chat)
            } else if nearest && fallback.len() < 20 {
                fallback.push(chat)
            }
        }
    }
    if exact.is_empty() {
        return Ok(fallback);
    }
    exact.sort_by_key(|chat| std::cmp::Reverse(chat.evidence));
    Ok(exact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn generation_matches_exact_output_and_call_across_large_inline_media() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("session.jsonl");
        let call = |id: &str, text: &str| {
            json!({"type":"response_item","payload":{"type":"custom_tool_call","call_id":id,"input":format!("await tools.image_gen__imagegen({{prompt:`{text}`}})")}}).to_string()
        };
        let output = json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"first","output":[{"image":"a".repeat(900000)},{"text":"Saved as /image.png by default."}]}});
        fs::write(
            &log,
            format!(
                "{}\n{}\n{output}\n",
                call("first", "Draw a square"),
                call("other", "Wrong turn")
            ),
        )
        .unwrap();
        assert_eq!(
            generation_for(&log, Path::new("/image.png")).as_deref(),
            Some("Draw a square")
        );
        assert!(generation_for(&log, Path::new("/image.p")).is_none());
        assert!(image_prompt("image_gen__imagegen({prompt:variable})").is_none());
    }
    #[test]
    fn exact_evidence_beats_newer_folder_suggestions() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().canonicalize().unwrap();
        let sessions = home.join(".codex/sessions");
        fs::create_dir_all(&sessions).unwrap();
        let db = Connection::open(home.join(".codex/state_5.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE threads(id TEXT,title TEXT,cwd TEXT,archived INTEGER,updated_at INTEGER,rollout_path TEXT)").unwrap();
        let root = home.join("project");
        fs::create_dir_all(root.join("out")).unwrap();
        let video = root.join("out/final cut.mp4");
        fs::write(&video, b"reel").unwrap();
        let hash = digest(&video).unwrap();
        for (i, title) in [
            "delivery",
            "folder",
            "Guardian review",
            "  GUARDIAN REVIEW #5",
            "other link",
        ]
        .iter()
        .enumerate()
        {
            let id = uuid::Uuid::new_v4().to_string();
            let log = sessions.join(format!("{id}.jsonl"));
            let target = if i == 1 {
                "elsewhere/final%20cut.mp4"
            } else {
                "out/final%20cut.mp4"
            };
            let reply = json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"text":format!("[Watch]({target})")}]}});
            let turn = json!({"type":"event_msg","payload":{"type":"user_message","message":"Make a short reel"}});
            let later = json!({"type":"event_msg","payload":{"type":"user_message","message":"Unrelated follow-up"}});
            let output = json!({"type":"response_item","payload":{"type":"custom_tool_call_output","output":[{"text":format!("SHA2-256(final cut.mp4)= {hash}")}]}});
            fs::write(
                &log,
                if i == 0 {
                    format!("{turn}\n{reply}\n{output}\n{later}\n{reply}\n")
                } else {
                    reply.to_string()
                },
            )
            .unwrap();
            db.execute(
                "INSERT INTO threads VALUES(?1,?2,?3,0,?4,?5)",
                rusqlite::params![
                    id,
                    title,
                    root.to_string_lossy(),
                    i as i64,
                    log.to_string_lossy()
                ],
            )
            .unwrap();
        }
        let matches = related(&home, &video).unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].title, "delivery");
        assert_eq!(
            request_for(&home, &video, &matches[0].id).as_deref(),
            Some("Make a short reel")
        );
        assert!(request_for(&home, &root.join("other.jpg"), &matches[0].id).is_none());
        assert_eq!(matches[0].evidence, Evidence::Verified);
        assert_eq!(matches[1].evidence, Evidence::Reply);
        let fallback = related(&home, &root.join("other/final cut.mp4")).unwrap();
        assert_eq!(fallback.len(), 3);
        assert!(fallback
            .iter()
            .all(|c| c.evidence == Evidence::Folder && !guardian(&c.title)));
    }
    #[test]
    fn ignores_user_quotes_and_filename_only() {
        let mut r = References::default();
        for (role, text) in [("user", "[a](out/a.mp4)"), ("assistant", "a.mp4")] {
            r.ingest(Path::new("/project"),json!({"type":"response_item","payload":{"type":"message","role":role,"content":[{"text":text}]}}).to_string().as_bytes());
        }
        assert!(r.paths.is_empty());
    }
    #[test]
    #[ignore = "explicit local media check only"]
    fn inspect_local_matches() {
        let home = dirs::home_dir().unwrap();
        for p in std::env::var("CULL_TEST_MEDIA").unwrap().split('|') {
            let start = std::time::Instant::now();
            let chats = related(&home, Path::new(p)).unwrap();
            println!(
                "{:?} {:?} {:?}",
                Path::new(p).file_name(),
                start.elapsed(),
                chats
                    .iter()
                    .map(|c| (&c.id, c.evidence))
                    .collect::<Vec<_>>()
            );
            assert!(chats.iter().all(|c| !guardian(&c.title)));
        }
    }
}
