use crate::db_core::models::ImageWithFile;
use crate::db_core::thumbnails;
use crate::preview::histogram::{
    histogram_source_path, load_image_histogram_from_source, ImageHistogram,
};
use crate::preview::state::PreviewState;
use crate::AppState;
use bytes::Bytes;
use http::header;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use parking_lot::Mutex;
use rand::RngExt;
use serde::Serialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use subtle::ConstantTimeEq;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_PREVIEW_WEB_STREAM_HOST: &str = "127.0.0.1";
pub const DEFAULT_PREVIEW_WEB_STREAM_PORT: u16 = 8723;
pub const PREVIEW_WEB_STREAM_CHANGED_EVENT: &str = "preview:web-stream-changed";
const SERVER_PORT_FALLBACK_ATTEMPTS: u16 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewWebStreamToken(String);

impl PreviewWebStreamToken {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        rand::rng().fill(&mut bytes);
        Self(hex::encode(bytes))
    }

    #[doc(hidden)]
    pub fn for_test(value: &str) -> Self {
        Self(value.to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewWebStreamStatus {
    pub active: bool,
    pub url: Option<String>,
    pub host: Option<String>,
    pub bound_host: Option<String>,
    pub port: Option<u16>,
    pub remote_access: bool,
}

impl PreviewWebStreamStatus {
    pub fn inactive() -> Self {
        Self {
            active: false,
            url: None,
            host: None,
            bound_host: None,
            port: None,
            remote_access: false,
        }
    }
}

#[derive(Debug, Clone)]
struct PreviewWebStreamHandle {
    status: PreviewWebStreamStatus,
    cancel: CancellationToken,
}

#[derive(Debug, PartialEq, Eq)]
struct RasterKey(String, u32, u32);

// One entry and one render in flight. All viewers of this presentation reuse it.
#[derive(Debug, Default)]
struct RasterCache(tokio::sync::Mutex<Option<(RasterKey, Bytes)>>);

impl RasterCache {
    async fn get(
        &self,
        key: RasterKey,
        valid: impl Fn() -> bool,
        render: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Option<Bytes> {
        let mut slot = self.0.lock().await;
        if !valid() {
            return None;
        }
        if let Some((cached, bytes)) = slot.as_ref() {
            if cached == &key {
                return Some(bytes.clone());
            }
        }
        let bytes = Bytes::from(tokio::task::spawn_blocking(render).await.ok()?.ok()?);
        if !valid() {
            return None;
        }
        *slot = Some((key, bytes.clone()));
        Some(bytes)
    }
}

#[derive(Default)]
pub struct PreviewWebStreamController {
    raster: RasterCache,
    inner: Mutex<Option<PreviewWebStreamHandle>>,
    histogram_cache: Mutex<HashMap<String, ImageHistogram>>,
}

impl PreviewWebStreamController {
    pub async fn start(
        &self,
        app: AppHandle,
        requested_host: Option<String>,
        requested_port: Option<u16>,
    ) -> Result<PreviewWebStreamStatus, String> {
        if let Some(handle) = self.inner.lock().as_ref() {
            return Ok(handle.status.clone());
        }

        let bind_host = preview_web_stream_bind_host(requested_host.as_deref());
        let port = requested_port.unwrap_or(DEFAULT_PREVIEW_WEB_STREAM_PORT);
        let (listener, actual_addr) = bind_preview_web_stream_listener(&bind_host, port).await?;
        let public_host = preview_web_stream_public_host(&bind_host);
        let token = PreviewWebStreamToken::generate();
        let url = preview_web_stream_url(&public_host, actual_addr.port(), &token);
        let cancel = CancellationToken::new();
        let status = PreviewWebStreamStatus {
            active: true,
            url: Some(url),
            host: Some(public_host),
            bound_host: Some(actual_addr.ip().to_string()),
            port: Some(actual_addr.port()),
            remote_access: bind_host == "0.0.0.0",
        };

        spawn_preview_web_stream_server(app, listener, token, cancel.clone());
        *self.inner.lock() = Some(PreviewWebStreamHandle {
            status: status.clone(),
            cancel,
        });
        Ok(status)
    }

    pub fn stop(&self) -> PreviewWebStreamStatus {
        if let Some(handle) = self.inner.lock().take() {
            handle.cancel.cancel();
        }
        PreviewWebStreamStatus::inactive()
    }

    pub fn status(&self) -> PreviewWebStreamStatus {
        self.inner
            .lock()
            .as_ref()
            .map(|handle| handle.status.clone())
            .unwrap_or_else(PreviewWebStreamStatus::inactive)
    }

    pub fn histogram_for_image(
        &self,
        image: &ImageWithFile,
        app_data_dir: &Path,
    ) -> Result<ImageHistogram, String> {
        let (path, source) = histogram_source_path(image, app_data_dir);
        let key = histogram_cache_key(&image.image.id, &path, source);
        if let Some(histogram) = self.histogram_cache.lock().get(&key).cloned() {
            return Ok(histogram);
        }

        let histogram = load_image_histogram_from_source(&image.image.id, &path, source)?;
        self.histogram_cache.lock().insert(key, histogram.clone());
        Ok(histogram)
    }
}

fn histogram_cache_key(
    image_id: &str,
    path: &Path,
    source: crate::preview::histogram::HistogramSource,
) -> String {
    let metadata = path.metadata().ok();
    let len = metadata
        .as_ref()
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let modified_ns = metadata
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!(
        "{}|{:?}|{}|{}|{}",
        image_id,
        source,
        path.display(),
        len,
        modified_ns
    )
}

pub fn preview_web_stream_url(host: &str, port: u16, token: &PreviewWebStreamToken) -> String {
    format!("http://{}:{}/?token={}", host, port, token.as_str())
}

pub fn preview_web_stream_port_candidates(port: u16) -> Vec<u16> {
    if port == 0 {
        return vec![0];
    }

    let mut candidates: Vec<u16> = (0..=SERVER_PORT_FALLBACK_ATTEMPTS)
        .filter_map(|offset| port.checked_add(offset))
        .collect();
    candidates.push(0);
    candidates
}

pub fn token_from_query(query: &str) -> Option<String> {
    query.split('&').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key == "token").then(|| value.to_string())
    })
}

pub fn constant_time_token_matches(
    expected: &PreviewWebStreamToken,
    provided: Option<&str>,
) -> bool {
    let Some(provided) = provided else {
        return false;
    };
    expected
        .as_str()
        .as_bytes()
        .ct_eq(provided.as_bytes())
        .into()
}

pub fn preview_web_stream_bind_host(requested_host: Option<&str>) -> String {
    match requested_host.unwrap_or(DEFAULT_PREVIEW_WEB_STREAM_HOST) {
        "0.0.0.0" => "0.0.0.0".to_string(),
        "localhost" | "::1" | "127.0.0.1" => "127.0.0.1".to_string(),
        other => {
            crate::safe_eprintln!(
                "Preview Display web stream: rejecting unsupported host '{}', binding to 127.0.0.1",
                other
            );
            "127.0.0.1".to_string()
        }
    }
}

pub fn preview_web_stream_public_host(bind_host: &str) -> String {
    if bind_host == "0.0.0.0" {
        return local_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_string());
    }
    "127.0.0.1".to_string()
}

fn local_lan_ipv4() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?;
    match addr.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() => Some(ip.to_string()),
        _ => None,
    }
}

async fn bind_preview_web_stream_listener(
    host: &str,
    port: u16,
) -> Result<(tokio::net::TcpListener, SocketAddr), String> {
    let mut last_addr = None;
    let mut last_error = None;
    let candidates = preview_web_stream_port_candidates(port);
    let attempted_count = candidates.len();

    for candidate_port in candidates {
        let addr: SocketAddr = format!("{}:{}", host, candidate_port)
            .parse()
            .map_err(|e| format!("Invalid Preview Display web stream address: {}", e))?;

        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                let actual_addr = listener.local_addr().map_err(|e| {
                    format!("Failed to read Preview Display web stream address: {}", e)
                })?;
                if candidate_port != port {
                    crate::safe_eprintln!(
                        "Preview Display web stream: port {} was occupied, serving on {}",
                        port,
                        actual_addr.port()
                    );
                }
                return Ok((listener, actual_addr));
            }
            Err(err) if err.kind() == ErrorKind::AddrInUse && candidate_port != 0 => {
                last_addr = Some(addr);
                last_error = Some(err);
            }
            Err(err) => {
                return Err(format!(
                    "Failed to start Preview Display web stream on {}: {}",
                    addr, err
                ));
            }
        }
    }

    match (last_addr, last_error) {
        (Some(addr), Some(err)) => Err(format!(
            "Failed to start Preview Display web stream near {} after trying {} ports: {}",
            addr, attempted_count, err
        )),
        _ => Err("Failed to start Preview Display web stream: no candidate ports".to_string()),
    }
}

fn spawn_preview_web_stream_server(
    app: AppHandle,
    listener: tokio::net::TcpListener,
    token: PreviewWebStreamToken,
    cancel: CancellationToken,
) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                accepted = listener.accept() => {
                    let Ok((stream, _remote_addr)) = accepted else {
                        break;
                    };
                    let io = TokioIo::new(stream);
                    let app = app.clone();
                    let token = token.clone();
                    let cancel = cancel.clone();
                    tokio::spawn(async move {
                        let service = hyper::service::service_fn(move |req: Request<Incoming>| {
                            let app = app.clone();
                            let token = token.clone();
                            let cancel = cancel.clone();
                            async move {
                                Ok::<_, Infallible>(serve_preview_web_stream_request(app, token, cancel, req).await)
                            }
                        });
                        if let Err(err) = hyper::server::conn::http1::Builder::new()
                            .serve_connection(io, service)
                            .await
                        {
                            crate::safe_eprintln!("Preview Display web stream HTTP connection error: {}", err);
                        }
                    });
                }
            }
        }
    });
}

async fn serve_preview_web_stream_request(
    app: AppHandle,
    token: PreviewWebStreamToken,
    cancel: CancellationToken,
    req: Request<Incoming>,
) -> Response<Full<Bytes>> {
    if req.method() != hyper::Method::GET && req.method() != hyper::Method::HEAD {
        return text_response(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
    }
    if cancel.is_cancelled()
        || !constant_time_token_matches(
            &token,
            req.uri().query().and_then(token_from_query).as_deref(),
        )
    {
        return text_response(StatusCode::FORBIDDEN, "Forbidden");
    }

    match req.uri().path() {
        "/" => html_response(preview_web_stream_viewer_html()),
        "/state" => match preview_web_stream_snapshot(&app, &token) {
            Ok(snapshot)
                if !cancel.is_cancelled()
                    && snapshot.preview.version
                        == app.state::<AppState>().preview_state.get().version =>
            {
                json_response(&snapshot)
            }
            _ => text_response(StatusCode::CONFLICT, "Presentation changed"),
        },
        path if path.starts_with("/image/") => {
            let image_id = path.trim_start_matches("/image/");
            let version = req
                .uri()
                .query()
                .unwrap_or("")
                .split('&')
                .find_map(|part| part.strip_prefix("v=")?.parse::<u64>().ok());
            serve_preview_web_stream_image(app, image_id, version, cancel).await
        }
        _ => text_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

#[derive(Debug, Serialize)]
struct PreviewWebStreamSnapshot {
    preview: PublicPresentation,
    images: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct PublicPresentation {
    version: u64,
    blanked: bool,
    layout: super::state::PreviewDisplayLayout,
    overlay: super::state::PreviewOverlayConfig,
}

fn public_presentation(state: &PreviewState) -> PublicPresentation {
    PublicPresentation {
        version: state.version,
        blanked: state.blanked,
        layout: state.layout,
        overlay: if state.blanked {
            Default::default()
        } else {
            state.overlay
        },
    }
}

// URLs contain a version-scoped tile position, never a catalog identifier.
fn presented(state: &PreviewState, slot: usize, version: Option<u64>) -> Option<&str> {
    if state.blanked || version != Some(state.version) {
        return None;
    }
    state.image_ids.get(slot).map(String::as_str)
}

fn preview_web_stream_snapshot(
    app: &AppHandle,
    token: &PreviewWebStreamToken,
) -> Result<PreviewWebStreamSnapshot, String> {
    let state = app.state::<AppState>();
    let preview = state.preview_state.get();
    let images = if preview.blanked {
        Vec::new()
    } else {
        let image_ids = if preview.image_ids.is_empty() {
            preview
                .image_id
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        } else {
            preview
                .image_ids
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        };
        let images = state
            .db
            .get_images_by_ids(&image_ids)
            .map_err(|e| e.to_string())?;
        let by_id = images
            .iter()
            .map(|image| (image.image.id.as_str(), image))
            .collect::<HashMap<_, _>>();

        image_ids
            .iter()
            .enumerate()
            .filter_map(|(slot, image_id)| by_id.get(image_id).copied().map(|image| (slot, image)))
            .map(|(slot, image)| {
                let tags = if preview.overlay.show_tags {
                    state
                        .db
                        .list_image_tags(&image.image.id)
                        .map(|tags| tags.into_iter().map(|tag| tag.name).collect())
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let generation_run = if preview.overlay.show_prompt || preview.overlay.show_source {
                    state
                        .db
                        .get_generation_run_for_image(&image.image.id)
                        .ok()
                        .flatten()
                } else {
                    None
                };
                let histogram = if preview.overlay.show_histogram
                    && !image.image.format.eq_ignore_ascii_case("pdf")
                {
                    state
                        .preview_web_stream
                        .histogram_for_image(image, &state.app_data_dir)
                        .ok()
                } else {
                    None
                };
                let prompt = generation_run
                    .as_ref()
                    .and_then(|run| run.prompt.clone())
                    .or_else(|| image.image.ai_prompt.clone());
                let provider = generation_run.as_ref().and_then(|run| run.provider.clone());
                let model = generation_run.as_ref().and_then(|run| run.model.clone());
                let mut fields = public_fields(&preview, slot, token, image);
                if image.image.format.eq_ignore_ascii_case("pdf")
                    && (preview.overlay.show_filename || preview.overlay.show_dimensions)
                {
                    let index = if slot == 0 {
                        preview.pdf_page_index.unwrap_or(0)
                    } else {
                        0
                    };
                    if let Ok(Some((count, width, height))) =
                        state.db.presentation_page(&image.image.id, index)
                    {
                        if preview.overlay.show_filename {
                            fields["page"] =
                                serde_json::json!(format!("Page {}/{}", index + 1, count));
                        }
                        if preview.overlay.show_dimensions {
                            if let (Some(w), Some(h)) = (width, height) {
                                fields["points"] = serde_json::json!(format!("{w:.0} × {h:.0} pt"));
                            }
                        }
                    }
                }
                if preview.overlay.show_tags {
                    fields["tags"] = serde_json::json!(tags);
                }
                if preview.overlay.show_source {
                    fields["provider"] = serde_json::json!(provider);
                    fields["model"] = serde_json::json!(model);
                }
                if preview.overlay.show_prompt {
                    fields["prompt"] = serde_json::json!(prompt);
                }
                if let Some(histogram) = histogram {
                    fields["histogram"] = serde_json::json!(histogram);
                }
                fields
            })
            .collect()
    };
    Ok(PreviewWebStreamSnapshot {
        preview: public_presentation(&preview),
        images,
    })
}

fn public_fields(
    state: &PreviewState,
    slot: usize,
    token: &PreviewWebStreamToken,
    image: &ImageWithFile,
) -> serde_json::Value {
    use serde_json::json;
    let overlay = &state.overlay;
    let mut fields =
        json!({"url": format!("/image/{slot}?token={}&v={}", token.as_str(), state.version)});
    if overlay.show_filename {
        fields["filename"] = json!(Path::new(&image.path)
            .file_name()
            .and_then(|name| name.to_str()));
    }
    if overlay.show_rating {
        fields["rating"] = json!(image.selection.as_ref().and_then(|s| s.star_rating));
    }
    if overlay.show_decision {
        fields["decision"] = json!(image.selection.as_ref().map(|s| &s.decision));
    }
    if overlay.show_source {
        fields["source_label"] = json!(image.source_label);
    }
    if overlay.show_format {
        fields["format"] = json!(image.image.format);
    }
    if overlay.show_dimensions && !image.image.format.eq_ignore_ascii_case("pdf") {
        fields["width"] = json!(image.image.width);
        fields["height"] = json!(image.image.height);
    }
    fields
}

async fn serve_preview_web_stream_image(
    app: AppHandle,
    tile: &str,
    version: Option<u64>,
    cancel: CancellationToken,
) -> Response<Full<Bytes>> {
    let Ok(slot) = tile.parse::<usize>() else {
        return text_response(StatusCode::BAD_REQUEST, "Bad Request");
    };
    let current = || app.state::<AppState>().preview_state.get();
    let preview = current();
    let Some(image_id) = presented(&preview, slot, version) else {
        return text_response(StatusCode::FORBIDDEN, "Forbidden");
    };
    let (path, is_pdf) = {
        let state = app.state::<AppState>();
        let images = match state.db.get_images_by_ids(&[image_id]) {
            Ok(images) => images,
            Err(_) => {
                return text_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
            }
        };
        let Some(image) = images.first() else {
            return text_response(StatusCode::NOT_FOUND, "Not Found");
        };
        let pdf = image.image.format.eq_ignore_ascii_case("pdf");
        (
            if pdf {
                PathBuf::from(&image.path)
            } else {
                preview_image_file_for_web_stream(image, &state.app_data_dir)
            },
            pdf,
        )
    };
    if is_pdf {
        #[cfg(target_os = "macos")]
        {
            let page = if slot == 0 {
                preview.pdf_page_index.unwrap_or(0)
            } else {
                0
            };
            let edge = 2560;
            let valid =
                || !cancel.is_cancelled() && presented(&current(), slot, version) == Some(image_id);
            let state = app.state::<AppState>();
            let result = state
                .preview_web_stream
                .raster
                .get(
                    RasterKey(image_id.to_owned(), page, edge),
                    valid,
                    move || crate::db_core::pdf::render(&path, page, edge),
                )
                .await;
            if let Some(bytes) = result.filter(|_| valid()) {
                return bytes_response(StatusCode::OK, "image/png", bytes);
            }
        }
        return text_response(StatusCode::NOT_FOUND, "Page unavailable");
    }
    let mime = mime_for_image_path(&path);
    let result = tokio::fs::read(&path).await;
    if cancel.is_cancelled() || presented(&current(), slot, version) != Some(image_id) {
        return text_response(StatusCode::FORBIDDEN, "Forbidden");
    }
    match result {
        Ok(bytes) => bytes_response(StatusCode::OK, mime, bytes),
        Err(_) => text_response(StatusCode::NOT_FOUND, "Not Found"),
    }
}

fn preview_image_file_for_web_stream(image: &ImageWithFile, app_data_dir: &Path) -> PathBuf {
    let source = PathBuf::from(&image.path);
    if !image.image.format.eq_ignore_ascii_case("pdf")
        && browser_supported_image_path(&source)
        && source.exists()
    {
        return source;
    }

    thumbnails::thumbnail_path(app_data_dir, &image.image.id)
}

fn browser_supported_image_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("jpg" | "jpeg" | "png" | "webp" | "gif" | "svg" | "bmp")
    )
}

fn mime_for_image_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("bmp") => "image/bmp",
        _ => "application/octet-stream",
    }
}

fn preview_web_stream_viewer_html() -> &'static str {
    r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex,nofollow">
<title>Cull Preview Display</title>
<style>
:root { color-scheme: dark; --bg: #08080c; --surface: #0c0c12; --border: #1a1a2e; --text: #e0e0e0; --text-secondary: #7a7fa0; --blue: #7aa2f7; --green: #9ece6a; --orange: #e0af68; --red: #f7768e; font-family: "JetBrains Mono", monospace; }
html, body { margin: 0; width: 100%; height: 100%; background: var(--bg); color: var(--text); overflow: hidden; }
#app { position: fixed; inset: 0; display: grid; grid-template-columns: 1fr auto; }
#stage { position: relative; min-width: 0; min-height: 0; display: grid; place-items: center; background: var(--bg); }
#image { max-width: 100vw; max-height: 100vh; width: auto; height: auto; object-fit: contain; }
#layout { position: absolute; inset: 0; display: none; gap: 8px; padding: 16px; box-sizing: border-box; }
#layout[data-layout="compare"] { grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-rows: minmax(0, 1fr); }
#layout[data-layout="grid"] { grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-rows: repeat(2, minmax(0, 1fr)); }
.tile { min-width: 0; min-height: 0; display: grid; grid-template-rows: minmax(0, 1fr) auto; border: 1px solid var(--border); background: var(--surface); overflow: hidden; }
.tile img { width: 100%; height: 100%; min-width: 0; min-height: 0; object-fit: contain; }
.tile figcaption { min-height: 32px; padding: 6px 8px; border-top: 1px solid var(--border); color: var(--text-secondary); font-size: 11px; line-height: 1.25; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
#empty { color: var(--text-secondary); font-size: 12px; letter-spacing: 0; }
#overlay { position: absolute; left: 16px; bottom: 16px; display: flex; gap: 12px; align-items: center; padding: 8px 10px; background: rgba(12,12,18,.78); border: 1px solid var(--border); font-size: 12px; }
#rail { width: 320px; display: none; border-left: 1px solid var(--border); background: var(--surface); padding: 16px; box-sizing: border-box; overflow: hidden; max-height: 100vh; }
#rail.visible { display: block; }
#rail[data-side="left"] { order: -1; border-left: 0; border-right: 1px solid var(--border); }
#rail[data-width="narrow"] { width: 260px; }
#rail[data-width="wide"] { width: 440px; }
#rail[data-text="small"] .value { font-size: 11px; }
#rail[data-text="large"] .value { font-size: 13px; }
.label { color: var(--text-secondary); font-size: 10px; text-transform: uppercase; margin-top: 12px; }
.value { color: var(--text); font-size: 12px; overflow-wrap: anywhere; margin-top: 4px; }
.line-clamp { display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
.accent { color: var(--blue); }
</style>
</head>
<body>
<main id="app">
  <section id="stage">
    <img id="image" alt="">
    <div id="layout"></div>
    <div id="empty">Waiting for Preview Display</div>
    <div id="overlay"></div>
  </section>
  <aside id="rail"></aside>
</main>
<script>
const params = new URLSearchParams(location.search);
const token = params.get('token') || '';
let image = document.getElementById('image');
const layout = document.getElementById('layout');
const empty = document.getElementById('empty');
const overlay = document.getElementById('overlay');
const rail = document.getElementById('rail');
let lastVersion = -1;
function text(value) { return value == null || value === '' ? '—' : String(value); }
function escapeHtml(value) {
  return text(value).replace(/[&<>"']/g, (char) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;'
  })[char]);
}
let content = '', fingerprint = '', pending = '', generation = 0, latest;
function clearPresentation(message) {
  generation++;
  content = pending = fingerprint = '';
  image.removeAttribute('src');
  image.style.display = layout.style.display = overlay.style.display = 'none';
  overlay.textContent = '';
  rail.replaceChildren();
  rail.classList.remove('visible');
  layout.replaceChildren();
  empty.style.display = message ? 'block' : 'none';
  empty.textContent = message;
}
function render(snapshot) {
  const {preview, images: items} = snapshot;
  if (preview.version < lastVersion) return;
  lastVersion = preview.version;
  latest = snapshot;
  if (preview.blanked || !items.length) {
    clearPresentation(preview.blanked ? '' : 'Waiting for Preview Display');
    return;
  }
  const key = JSON.stringify([preview.layout, items.map(i => i.url)]);
  if (pending === key) return;
  if (content === key) { details(snapshot); return; }
  const seq = ++generation;
  pending = key;
  // Decode outside the polling loop so a newer blank can take effect immediately.
  Promise.all(items.map(async item => {
    const node = new Image();
    node.src = item.url;
    node.alt = '';
    try { await node.decode(); return node; } catch { return null; }
  })).then(nodes => {
    if (seq !== generation) return;
    pending = '';
    if (!nodes.some(Boolean)) { clearPresentation('Page unavailable'); return; }
    const single = preview.layout === 'single' || nodes.length === 1;
    layout.replaceChildren();
    if (single) {
      nodes[0].id = 'image';
      image.replaceWith(nodes[0]);
      image = nodes[0];
      image.style.display = 'block';
      layout.style.display = 'none';
    } else {
      image.removeAttribute('src');
      image.style.display = 'none';
      layout.dataset.layout = preview.layout;
      layout.style.display = 'grid';
      for (const node of nodes) {
        const tile = document.createElement('figure');
        tile.className = 'tile';
        tile.append(node || 'Page unavailable', document.createElement('figcaption'));
        layout.append(tile);
      }
    }
    empty.style.display = 'none';
    content = nodes.every(Boolean) ? key : '';
    fingerprint = '';
    details(latest);
  });
}
function details(snapshot) {
  const next = JSON.stringify(snapshot);
  if (next === fingerprint) return;
  fingerprint = next;
  const {preview, images: items} = snapshot;
  const item = items[0];
  layout.querySelectorAll('figcaption').forEach((caption, i) => {
    const entry = items[i];
    caption.textContent = [preview.overlay.showFilename && entry.filename,
      preview.overlay.showRating && (entry.rating ? entry.rating + '★' : 'unrated'),
      preview.overlay.showDecision && entry.decision].filter(Boolean).join(' | ');
    caption.hidden = !caption.textContent;
  });
  const parts = [];
  if (preview.overlay.showFilename) parts.push(text(item.filename));
  if (item.page) parts.push(item.page);
  if (preview.overlay.showRating) parts.push(item.rating ? `${item.rating}★` : 'unrated');
  if (preview.overlay.showDecision) parts.push(text(item.decision));
  overlay.textContent = parts.join('  |  ');
  overlay.style.display = parts.length ? 'flex' : 'none';
  const railVisible = preview.overlay.showMetadataRail || preview.overlay.showDimensions || preview.overlay.showFormat || preview.overlay.showSource || preview.overlay.showPrompt || preview.overlay.showTags || preview.overlay.showHistogram;
  if (railVisible) {
    rail.classList.add('visible');
    rail.dataset.side = preview.overlay.railSide || 'right';
    rail.dataset.width = preview.overlay.railWidth || 'medium';
    rail.dataset.text = preview.overlay.railTextSize || 'medium';
    const source = [item.source_label, item.provider, item.model].filter(Boolean).join(' / ');
    const rows = [];
    if (preview.overlay.showFilename) rows.push(`<div class="label">Filename</div><div class="value accent">${escapeHtml(item.filename)}</div>`);
    if (preview.overlay.showDecision) rows.push(`<div class="label">Status</div><div class="value">${escapeHtml(item.decision)}</div>`);
    if (preview.overlay.showRating) rows.push(`<div class="label">Rating</div><div class="value">${item.rating ? `${item.rating} star` : 'unrated'}</div>`);
    if (preview.overlay.showDimensions) rows.push(`<div class="label">Size</div><div class="value">${escapeHtml(item.points || (item.width ? item.width + ' × ' + item.height + ' px' : '—'))}</div>`);
    if (preview.overlay.showFormat) rows.push(`<div class="label">Format</div><div class="value">${escapeHtml(item.format)}</div>`);
    if (preview.overlay.showSource) rows.push(`<div class="label">Source</div><div class="value line-clamp">${escapeHtml(source)}</div>`);
    if (preview.overlay.showPrompt) rows.push(`<div class="label">Prompt</div><div class="value line-clamp">${escapeHtml(item.prompt)}</div>`);
    if (preview.overlay.showTags) rows.push(`<div class="label">Tags</div><div class="value line-clamp">${escapeHtml(item.tags.join(', '))}</div>`);
    if (preview.overlay.showHistogram && item.histogram) rows.push(`<div class="label">Histogram</div><div class="value">${item.histogram ? `${item.histogram.pixel_count} px / ${item.histogram.source}` : 'unavailable'}</div>`);
    rail.innerHTML = rows.join('');
  } else {
    rail.classList.remove('visible');
    rail.innerHTML = '';
  }
}
let retry = 300;
async function tick() {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 5000);
  try {
    const response = await fetch(`/state?token=${encodeURIComponent(token)}`, { cache:'no-store', signal:controller.signal });
    if (!response.ok) throw Error(String(response.status));
    render(await response.json());
    retry = 300;
  } catch {
    clearPresentation('Preview Display stream unavailable');
    retry = Math.min(3000, retry * 2);
  } finally {
    clearTimeout(timer);
    setTimeout(tick, retry);
  }
}
tick();
</script>
</body>
</html>"#
}

fn html_response(html: &'static str) -> Response<Full<Bytes>> {
    bytes_response(
        StatusCode::OK,
        "text/html; charset=utf-8",
        html.as_bytes().to_vec(),
    )
}

fn json_response<T: Serialize>(value: &T) -> Response<Full<Bytes>> {
    match serde_json::to_vec(value) {
        Ok(bytes) => bytes_response(StatusCode::OK, "application/json; charset=utf-8", bytes),
        Err(_) => text_response(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error"),
    }
}

fn text_response(status: StatusCode, text: &str) -> Response<Full<Bytes>> {
    bytes_response(
        status,
        "text/plain; charset=utf-8",
        text.as_bytes().to_vec(),
    )
}

fn bytes_response(
    status: StatusCode,
    content_type: &str,
    bytes: impl Into<Bytes>,
) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'",
        )
        .body(Full::new(bytes.into()))
        .unwrap_or_else(|_| {
            Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Full::new(Bytes::from_static(b"Internal Server Error")))
                .unwrap()
        })
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    #[test]
    fn presentation_scope_and_hidden_fields() {
        let mut state = PreviewState::default();
        assert_eq!(presented(&state, 0, Some(0)), None);
        state.image_ids.push("private-id".into());
        state.pdf_page_index = Some(8);
        state.version = 2;
        assert_eq!(presented(&state, 0, Some(2)), Some("private-id"));
        assert_eq!(presented(&state, 1, Some(2)), None);
        assert_eq!(presented(&state, 0, Some(1)), None);
        let image: ImageWithFile=serde_json::from_value(serde_json::json!({
            "path":"/private/test.pdf","source_label":"private-source",
            "image":{"id":"private-id","width":5,"height":3,"format":"pdf","file_size":42,"sha256_hash":"private-hash","created_at":"","imported_at":"","ai_prompt":"private-prompt"}
        })).unwrap();
        let token = PreviewWebStreamToken::for_test("abc");
        assert_eq!(
            public_fields(&state, 0, &token, &image),
            serde_json::json!({"url":"/image/0?token=abc&v=2"})
        );
        state.overlay.show_filename = true;
        assert_eq!(
            public_fields(&state, 0, &token, &image)["filename"],
            "test.pdf"
        );
        state.blanked = true;
        assert_eq!(presented(&state, 0, Some(2)), None);
        let json = serde_json::to_string(&public_presentation(&state)).unwrap();
        assert!(!json.contains("private") && !json.contains("pdf_page"));
    }
}

#[cfg(test)]
mod raster_tests {
    use super::*;
    #[tokio::test]
    async fn concurrent_viewers_share_one_page_and_stale_renders_are_discarded() {
        let cache = RasterCache::default();
        let key = |i| RasterKey("doc".into(), i, 2560);
        let (a, b) = tokio::join!(biased; cache.get(key(2),||true,||Ok(vec![3])), cache.get(key(2),||true,||panic!("duplicate render")));
        assert_eq!(a.unwrap().as_ref(), &[3]);
        assert_eq!(b.unwrap().as_ref(), &[3]);
        for page in 3..103 {
            let frame = cache
                .get(key(page), || true, move || Ok(vec![page as u8]))
                .await
                .unwrap();
            assert_eq!(frame[0], page as u8);
        }
        let valid = std::cell::Cell::new(true);
        assert!(cache
            .get(key(105), || valid.replace(false), || Ok(vec![1]))
            .await
            .is_none());
        assert_eq!(cache.0.lock().await.as_ref().unwrap().0, key(102));
    }
}
