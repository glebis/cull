//! Catalog-scoped desktop photography tools. The main editor owns the durable
//! localStorage recipe and compiles the same float transfer tables as the UI.
use super::*;
use crate::commands::{capture_export, capture_one, files, master};
use crate::db_core::import::{hash_file_cancellable, is_module_raw_enabled};
use rmcp::model::{CallToolResult, ContentBlock};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Asset {
    /// Exact Cull image ID, never a filename, selection or search term.
    image_id: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Change {
    image_id: String,
    /// Revision returned by get_develop_recipe.
    revision: String,
    /// false validates and previews without saving. true commits a reversible local edit.
    commit: bool,
    patch: DevelopPatch,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DevelopPatch {
    /// Absolute clockwise quarter turns, 0 through 3. Existing crop rotates with the image.
    turns: Option<u8>,
    /// Final straighten angle in degrees, -45 through +45.
    angle: Option<f64>,
    /// Absolute trim percentages after rotation. Left, top, right, bottom.
    crop: Option<[f64; 4]>,
    /// Positive locked width/height ratio, or 0 to unlock. Only with crop.
    crop_aspect: Option<f64>,
    /// Protected LibRaw highlights. RAF only.
    protect_highlights: Option<bool>,
    kelvin: Option<f64>,
    tint: Option<f64>,
    exposure_ev: Option<f64>,
    contrast: Option<f64>,
    brightness: Option<f64>,
    saturation: Option<f64>,
    highlights: Option<f64>,
    shadows: Option<f64>,
    whites: Option<f64>,
    blacks: Option<f64>,
    vignette: Option<f64>,
    circular: Option<bool>,
    levels: Option<Vec<Levels>>,
    curves: Option<Vec<Curve>>,
    /// A Cull interpretation ID from get_develop_recipe, as_shot or off. Replaces the current LUT.
    fuji_look: Option<String>,
    /// Inline user-supplied sRGB 3D .cube. No files or URLs. Replaces the look.
    cube: Option<Cube>,
    /// Look or LUT mix, 0 through 100. Simple legacy looks are fixed-strength.
    amount: Option<u8>,
    negative: Option<Negative>,
    retouch: Option<Manual>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Channel {
    Rgb,
    Red,
    Green,
    Blue,
    Luma,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Levels {
    /// RGB or an individual color. Luma applies to curves only.
    channel: Channel,
    black: u8,
    white: u8,
    /// -2 through +2
    mid: f64,
    output_black: u8,
    output_white: u8,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Curve {
    channel: Channel,
    /// 2 to 32 ordered pairs [input, output] spanning 0 through 255. Empty resets this channel.
    points: Vec<[u8; 2]>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Cube {
    label: String,
    text: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Film {
    Off,
    Mono,
    Colour,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Negative {
    mode: Film,
    /// Required only for colour. Measured linear RGB film-base sample between 0.001 and 0.995.
    base: Option<[f64; 3]>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Stroke {
    /// true paints or restores, false subtracts.
    add: bool,
    /// Radius in 1/10000 of the source short side, from 8 to 1000.
    radius: u16,
    /// Source coordinates before crop, [x,y] integers 0 through 65535.
    points: Vec<[u16; 2]>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Heal {
    /// Source and destination in the uncropped frame, coordinates 0 through 65535.
    from: [u16; 2],
    to: [u16; 2],
    radius: u16,
    mix: u8,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Manual {
    /// Local mask exposure between -2 and +2 EV.
    ev: Option<f64>,
    /// Replace only this stroke list. Empty clears exposure paint.
    strokes: Option<Vec<Stroke>>,
    /// Replace only the repair list. Empty clears Heal.
    heals: Option<Vec<Heal>>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Undo {
    image_id: String,
    revision: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SessionPath {
    path: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SessionConfirm {
    path: String,
    /// Return the scan token from preview_capture_one_session, unchanged.
    token: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Draft {
    collection_id: String,
    image_id: String,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SessionEdit {
    collection_id: String,
    image_id: String,
    revision: String,
    commit: bool,
    patch: DraftPatch,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DraftPatch {
    exposure_ev: Option<f64>,
    vignette: Option<f64>,
    protect_highlights: Option<bool>,
    crop: Option<[f64; 4]>,
    /// Input black and white, ordered 0 to 255.
    input: Option<[u8; 2]>,
    /// Composite tone curve. Empty clears it.
    curve: Option<Vec<[u8; 2]>>,
    /// Mix of an existing color match.
    color_mix: Option<u8>,
    retouch: Option<Manual>,
    layer: Option<LocalLayer>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LocalLayer {
    enabled: Option<bool>,
    /// Amounts are percentages. Only the associated imported masks can be edited.
    desaturate: Option<f64>,
    brighten: Option<f64>,
    texture: Option<u8>,
    evenness: Option<f64>,
    opacity: Option<f64>,
    /// Replacement exclusions against the imported mask. Empty resets it.
    cuts: Option<Vec<Stroke>>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Format {
    Tif,
    Jpg,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Renderer {
    Compat,
    Apple,
    Jpeg,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Size {
    Full,
    Portrait34,
    Portrait45,
    Square,
    Story,
    Linkedin,
    Youtube,
    A4,
    A3,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Placement {
    Fit,
    Fill,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Output {
    /// New file stem, no extension or directory.
    name: String,
    format: Format,
    /// Defaults to 95 for JPEG. TIFF is lossless.
    quality: Option<u8>,
    preset: Size,
    /// Landscape orientation for print sizes.
    landscape: Option<bool>,
    /// Default fit pads. Fill explicitly crops.
    placement: Option<Placement>,
    /// Horizontal and vertical alignment percentages.
    position: Option<[u8; 2]>,
    /// Default false. Opt in to enlargement.
    upscale: Option<bool>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Batch {
    image_id: String,
    revision: String,
    renderer: Renderer,
    /// Only supported for the Apple route.
    lens_correction: Option<bool>,
    /// One subfolder in the user's Downloads folder.
    folder: String,
    /// One to eight new outputs from the same saved recipe and asset.
    outputs: Vec<Output>,
}
#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DraftExport {
    collection_id: String,
    image_id: String,
    revision: String,
    /// New file stem in Downloads. No directories or extension.
    name: String,
    format: Format,
    quality: Option<u8>,
}

fn answer(result: Result<Value, String>) -> CallToolResult {
    match result {
        Ok(v) => CallToolResult::success(vec![ContentBlock::text(v.to_string())]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
    }
}

fn session_path(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.is_absolute()
        || p.is_symlink()
        || p.components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err("Supply the absolute path of a local Capture One Session or its folder".into());
    }
    if p.is_file()
        && p.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("cosessiondb"))
    {
        return Ok(());
    }
    if p.is_dir()
        && p.join("Capture").is_dir()
        && !p.join("Capture").is_symlink()
        && (p.join("Capture/CaptureOne").is_dir()
            || std::fs::read_dir(p).is_ok_and(|mut items| {
                items.any(|e| {
                    e.is_ok_and(|q| {
                        q.path()
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("cosessiondb"))
                    })
                })
            }))
    {
        return Ok(());
    }
    Err(
        "Select a .cosessiondb or a Session root with Capture. Catalogs and EIP are unsupported."
            .into(),
    )
}

fn leaf(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.trim() != name
        || name.len() > 140
        || name.starts_with('.')
        || name.ends_with('.')
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return Err("Expected a single visible file or folder name".into());
    }
    Ok(())
}

fn check_batch(root: &Path, b: &Batch) -> Result<(), String> {
    leaf(&b.folder)?;
    if root.is_symlink() || !root.is_dir() {
        return Err("Choose a real Downloads directory before exporting".into());
    }
    if !(1..=8).contains(&b.outputs.len()) {
        return Err("Select one to eight outputs".into());
    }
    let dir = root.join(&b.folder);
    if let Ok(info) = dir.symlink_metadata() {
        if !info.is_dir() {
            return Err("Use a real subfolder in Downloads".into());
        }
    }
    let mut names = HashSet::new();
    for output in &b.outputs {
        leaf(&output.name)?;
        let ext = match output.format {
            Format::Tif => "tif",
            Format::Jpg => "jpg",
        };
        let name = format!("{}.{ext}", output.name);
        if !names.insert(name.to_lowercase()) || dir.join(name).symlink_metadata().is_ok() {
            return Err("A destination is taken or repeated. No files written.".into());
        }
        if output
            .quality
            .is_some_and(|q| !(70..=100).contains(&q) || matches!(output.format, Format::Tif))
            || output.position.is_some_and(|p| p.iter().any(|&n| n > 100))
            || (output.landscape.is_some() && !matches!(output.preset, Size::A4 | Size::A3))
            || (matches!(output.preset, Size::Full)
                && (output.position.is_some()
                    || output.placement.is_some()
                    || output.upscale.is_some()))
        {
            return Err("Invalid placement, orientation or quality for the selected output".into());
        }
    }
    if b.lens_correction.is_some() && !matches!(b.renderer, Renderer::Apple) {
        return Err("Lens correction requires Apple rendering".into());
    }
    Ok(())
}

// Use the same original resolver as Develop. Verify the content-backed
// key before letting WebKit touch this recipe. Never choose a current photo.
fn source(db: &crate::db_core::db::Database, id: &str) -> Result<Value, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("An exact image ID is required".into());
    }
    let items = db.get_images_by_ids(&[id]).map_err(|e| e.to_string())?;
    let image = items
        .iter()
        .find(|row| row.image.id == id)
        .map(|row| &row.image)
        .ok_or("Image not found in this Cull library")?;
    let path = PathBuf::from(files::resolve_image_original_path_for_db(db, id)?);
    let md = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !md.is_file() || md.len() > 256 * 1024 * 1024 || md.len() != image.file_size {
        return Err("A verified, unchanged local original up to 256 MiB is required".into());
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        if md.st_flags() & 0x40000000 != 0 {
            return Err("Original is offline".into());
        }
    }
    let raf = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "raf" if is_module_raw_enabled(db) => true,
        "raf" => return Err("RAW support disabled".into()),
        "jpg" | "jpeg" => false,
        _ => return Err("Develop requires a RAF or JPEG".into()),
    };
    if image.sha256_hash.len() != 64
        || hash_file_cancellable(&path, &|| false)? != image.sha256_hash
    {
        return Err("Original changed or unverified. Reimport before editing.".into());
    }
    Ok(
        json!({"id":id,"hash":image.sha256_hash,"raf":raf,"width":image.width,"height":image.height}),
    )
}

fn omit_nulls(value: &mut Value) {
    match value {
        Value::Object(m) => {
            m.retain(|_, v| !v.is_null());
            for v in m.values_mut() {
                omit_nulls(v);
            }
        }
        Value::Array(a) => {
            for v in a {
                omit_nulls(v);
            }
        }
        _ => (),
    }
}

impl CullMcp {
    async fn develop_call(&self, op: &str, input: impl Serialize) -> Result<Value, String> {
        self.require_local_agent_snapshot_tool(op)?;
        let mut params = serde_json::to_value(input).map_err(|e| e.to_string())?;
        omit_nulls(&mut params);
        if params.to_string().len() > 2_400_000 {
            return Err("Develop request is too large".into());
        }
        let image_id = params
            .get("image_id")
            .and_then(|s| s.as_str())
            .ok_or("Missing image ID")?
            .to_owned();
        let db = self.app_handle.state::<AppState>().db.clone();
        let mut asset = tauri::async_runtime::spawn_blocking(move || source(&db, &image_id))
            .await
            .map_err(|e| e.to_string())??;
        if op.starts_with("capture_") && asset["raf"] != true {
            return Err("Session drafts require a RAF original".into());
        }
        if op == "capture_edit" {
            let [width, height] = capture_export::active_frame(
                self.app_handle.state::<AppState>().db.clone(),
                params["collection_id"]
                    .as_str()
                    .ok_or("Missing collection")?
                    .into(),
                params["image_id"].as_str().ok_or("Missing asset")?.into(),
            )
            .await?;
            asset["width"] = json!(width);
            asset["height"] = json!(height);
        }
        crate::mcp::develop::request(
            &self.app_handle,
            json!({"op":op,"asset":asset,"params":params}),
        )
        .await
    }
}

#[derive(Deserialize)]
struct Canvas {
    target: Option<[u32; 2]>,
    print: bool,
}

#[derive(Deserialize)]
struct Plan {
    image_id: String,
    revision: String,
    source_hash: String,
    job: Value,
    targets: Vec<Canvas>,
}

impl CullMcp {
    // No filesystem writes happen in the WebView. Capture one immutable
    // recipe and keep expensive rendering inside the native sensor queue.
    async fn render_batch(&self, q: Batch) -> Result<Value, String> {
        let plan: Plan = serde_json::from_value(self.develop_call("export", &q).await?)
            .map_err(|e| e.to_string())?;
        let lens = matches!(q.renderer, Renderer::Apple) && q.lens_correction.unwrap_or(true);
        if plan.image_id != q.image_id
            || plan.revision != q.revision
            || plan.targets.len() != q.outputs.len()
            || plan.job["route"] != json!(q.renderer)
            || plan.job["lens"] != lens
        {
            return Err("Export revision or route changed".into());
        }
        let mut completed = Vec::new();
        for (o, canvas) in q.outputs.iter().zip(&plan.targets) {
            let one = self.render_copy(&plan, &q, o, canvas).await;
            match one {
                Ok(result) => completed.push(result),
                Err(e) => {
                    return Err(format!(
                        "Export stopped at {} · {} · Completed {}",
                        o.name,
                        e,
                        json!(completed)
                    ))
                }
            }
        }
        Ok(
            json!({"image_id":q.image_id,"revision":q.revision,"renderer":q.renderer,"lens_correction_requested":lens,
            "protected_highlights":!plan.job["highlightEv"].is_null(),"outputs":completed}),
        )
    }

    async fn render_copy(
        &self,
        plan: &Plan,
        q: &Batch,
        o: &Output,
        canvas: &Canvas,
    ) -> Result<Value, String> {
        let db = self.app_handle.state::<AppState>().db.clone();
        let id = q.image_id.clone();
        let asset = tauri::async_runtime::spawn_blocking(move || source(&db, &id))
            .await
            .map_err(|e| e.to_string())??;
        if asset["hash"] != plan.source_hash {
            return Err("The source changed after planning".to_string());
        }
        if matches!(o.preset, Size::Full) != canvas.target.is_none()
            || matches!(o.preset, Size::A3 | Size::A4) != canvas.print
        {
            return Err("Invalid output canvas".to_string());
        }
        let mut value = plan.job.clone();
        value["format"] = json!(o.format);
        value["quality"] = json!(o.quality.unwrap_or(95));
        value["target"] = json!(canvas.target);
        value["print"] = json!(canvas.print);
        value["fill"] = json!(matches!(o.placement, Some(Placement::Fill)));
        value["position"] = json!(o.position.unwrap_or([50, 50]));
        value["upscale"] = json!(o.upscale.unwrap_or(false));
        let job: master::Job = serde_json::from_value(value).map_err(|e| e.to_string())?;
        let receipt = master::develop_master(
            self.app_handle.clone(),
            self.app_handle.state(),
            q.image_id.clone(),
            o.name.clone(),
            "Downloads".into(),
            Some(q.folder.clone()),
            job,
        )
        .await?;
        let (path, dimensions) = receipt
            .rsplit_once(" · ")
            .ok_or_else(|| format!("Check written file {receipt}"))?;
        let (w, h) = dimensions
            .split_once(" × ")
            .ok_or_else(|| format!("Check written file {receipt}"))?;
        let width = w.parse::<u32>().map_err(|e| e.to_string())?;
        let height = h.parse::<u32>().map_err(|e| e.to_string())?;
        if canvas.target.is_some_and(|t| t != [width, height]) {
            return Err(format!("Output size mismatch. Check {receipt}"));
        }
        Ok(
            json!({"name":o.name,"format":o.format,"preset":o.preset,"width":width,"height":height,"path":path}),
        )
    }

    async fn render_draft(&self, q: DraftExport) -> Result<Value, String> {
        let plan = self.develop_call("capture_export", &q).await?;
        if plan["image_id"] != q.image_id
            || plan["collection_id"] != q.collection_id
            || plan["revision"] != q.revision
        {
            return Err("Draft revision changed".into());
        }
        let live = crate::commands::capture_versions::capture_versions(
            self.app_handle.state(),
            q.collection_id.clone(),
            q.image_id.clone(),
        )
        .await?;
        let text = live["saved"].as_str().ok_or("No saved draft")?;
        if plan["saved_recipe"] != text {
            return Err("Another draft was saved. Read the current revision.".into());
        }
        let output: capture_export::Output = serde_json::from_value(json!({
            "destination":"downloads","name":q.name,"format":q.format,"quality":q.quality.unwrap_or(95)
        })).map_err(|e|e.to_string())?;
        let receipt = capture_export::export_capture_draft(
            self.app_handle.clone(),
            self.app_handle.state(),
            q.collection_id.clone(),
            q.image_id.clone(),
            text.into(),
            output,
        )
        .await?
        .ok_or("No file written")?;
        Ok(
            json!({"image_id":q.image_id,"collection_id":q.collection_id,"revision":q.revision,"output":receipt}),
        )
    }
}

#[tool_router(router=develop_router)]
impl CullMcp {
    #[tool(
        description = "Read one verified RAF or JPEG Develop recipe and revision in the desktop editor. Includes available look IDs and size presets. Local only."
    )]
    async fn get_develop_recipe(&self, Parameters(q): Parameters<Asset>) -> CallToolResult {
        answer(self.develop_call("get", q).await)
    }
    #[tool(
        description = "Preview or commit a typed patch to one Develop recipe. Requires get_develop_recipe revision. commit=false is a dry run. No changes to the original, XMP or Session draft."
    )]
    async fn apply_develop_edits(&self, Parameters(q): Parameters<Change>) -> CallToolResult {
        answer(self.develop_call("edit", q).await)
    }
    #[tool(
        description = "Undo or redo the last local tool edit to a Develop recipe, if the saved revision is still current."
    )]
    async fn undo_develop_edit(&self, Parameters(q): Parameters<Undo>) -> CallToolResult {
        answer(self.develop_call("undo", q).await)
    }
    #[tool(
        description = "Render a verified Develop revision through the native full-size renderer to new RGB16 TIFF or JPEG files with sRGB ICC. Up to eight sizes under Downloads. Existing names are refused. Check completed outputs before retrying any partial failure."
    )]
    async fn export_develop_batch(&self, Parameters(q): Parameters<Batch>) -> CallToolResult {
        let ready = self
            .require_local_agent_snapshot_tool("export_develop_batch")
            .and_then(|_| {
                self.app_handle
                    .path()
                    .download_dir()
                    .map_err(|e| e.to_string())
            })
            .and_then(|dir| check_batch(&dir, &q));
        if let Err(e) = ready {
            return answer(Err(e));
        }
        answer(self.render_batch(q).await)
    }
    #[tool(
        description = "Read-only scan of a local Capture One .cosessiondb or Session folder. Returns counts, warnings and a confirmation token. Originals stay in place. No catalogs or EIP."
    )]
    async fn preview_capture_one_session(
        &self,
        Parameters(q): Parameters<SessionPath>,
    ) -> CallToolResult {
        answer(
            async {
                self.require_local_agent_snapshot_tool("preview_capture_one_session")?;
                session_path(&q.path)?;
                let preview = capture_one::preview_capture_one(q.path).await?;
                serde_json::to_value(preview).map_err(|e| e.to_string())
            }
            .await,
        )
    }
    #[tool(
        description = "Import references into this Cull library from the unchanged Session preview. Pass the same path and exact token. Skips Trash, keeps existing ratings and does not modify source files."
    )]
    async fn import_capture_one_session(
        &self,
        Parameters(q): Parameters<SessionConfirm>,
    ) -> CallToolResult {
        answer(
            async {
                self.require_local_agent_snapshot_tool("import_capture_one_session")?;
                session_path(&q.path)?;
                let channel = tauri::ipc::Channel::new(|_| Ok(()));
                let result = capture_one::import_capture_one(
                    self.app_handle.state::<AppState>(),
                    q.path,
                    q.token,
                    channel,
                )
                .await?;
                // Refresh the new collection in place without navigating away
                // from a photographer's current frame or modal.
                let _ = self.app_handle.emit("capture-one:catalog-changed", ());
                serde_json::to_value(result).map_err(|e| e.to_string())
            }
            .await,
        )
    }
    #[tool(
        description = "Read current Capture One comparison draft, linked JPEG names, supported masks, warnings and revision by exact Session collection and RAF IDs. Separate from standalone Develop."
    )]
    async fn get_capture_one_draft(&self, Parameters(q): Parameters<Draft>) -> CallToolResult {
        answer(self.develop_call("capture_get", q).await)
    }
    #[tool(
        description = "Preview or save a validated Session draft including masks, texture, light brush and Heal. Use get_capture_one_draft first. Does not reconstruct or write proprietary adjustments."
    )]
    async fn apply_capture_one_edits(
        &self,
        Parameters(q): Parameters<SessionEdit>,
    ) -> CallToolResult {
        answer(self.develop_call("capture_edit", q).await)
    }
    #[tool(
        description = "Export this exact saved Cull Session draft to one new sRGB TIFF16 or JPEG in Downloads. Requires the current get_capture_one_draft revision. No overwrite or source writes."
    )]
    async fn export_saved_capture_one_draft(
        &self,
        Parameters(q): Parameters<DraftExport>,
    ) -> CallToolResult {
        if let Err(e) = leaf(&q.name) {
            return answer(Err(e));
        }
        if q.quality
            .is_some_and(|v| !(70..=100).contains(&v) || matches!(q.format, Format::Tif))
        {
            return answer(Err("Only JPEG accepts quality, 70 through 100".into()));
        }
        answer(self.render_draft(q).await)
    }
}

pub(super) fn router() -> super::ToolRouter<super::CullMcp> {
    super::CullMcp::develop_router()
}

pub(super) fn private_arguments(name: &str) -> bool {
    crate::services::tokens::tool_capability(name) == "desktop:develop"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_schemas_and_desktop_only_policy_are_complete() {
        let tools = router().list_all();
        assert_eq!(tools.len(), 9);
        for tool in tools {
            assert!(private_arguments(&tool.name));
            assert!(tool.input_schema.contains_key("properties"));
        }
        assert!(!private_arguments("list_images"));
        assert!(!crate::services::tokens::has_capability(
            "admin",
            "desktop:develop"
        ));
        let bad = json!({"image_id":"x","revision":"r","commit":true,"patch":{"turns":1,"path":"/tmp/x"}});
        assert!(serde_json::from_value::<Change>(bad).is_err());
        let mut ok = serde_json::to_value(
            serde_json::from_value::<Change>(
                json!({"image_id":"x","revision":"r","commit":false,"patch":{"turns":1}}),
            )
            .unwrap(),
        )
        .unwrap();
        omit_nulls(&mut ok);
        assert_eq!(ok["patch"], json!({"turns":1}));
    }

    #[test]
    fn batch_validates_all_names_and_existing_files_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let opts = json!({"image_id":"x","revision":"r","folder":"Proof","renderer":"compat",
            "outputs":[{"name":"Full","format":"tif","preset":"full"},{"name":"Feed","format":"jpg","preset":"portrait34","quality":96}]});
        let mut batch: Batch = serde_json::from_value(opts).unwrap();
        check_batch(dir.path(), &batch).unwrap();
        for bad in [
            ".",
            "../here",
            "nested/path",
            "a:b",
            " x",
            "",
            "x\ny",
            "x\\y",
        ] {
            batch.outputs[1].name = bad.to_string();
            assert!(check_batch(dir.path(), &batch).is_err());
        }
        batch.outputs[1].name = "full".into();
        batch.outputs[1].format = Format::Tif;
        batch.outputs[1].quality = None;
        assert!(check_batch(dir.path(), &batch).is_err());
        batch.outputs[1].name = "Feed".into();
        std::fs::create_dir(dir.path().join("Proof")).unwrap();
        std::fs::write(dir.path().join("Proof/Feed.tif"), b"sentinel").unwrap();
        assert!(check_batch(dir.path(), &batch).is_err());
        assert!(!dir.path().join("Proof/Full.tif").exists());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("Proof"), dir.path().join("linked"))
                .unwrap();
            batch.folder = "linked".into();
            batch.outputs.pop();
            assert!(check_batch(dir.path(), &batch).is_err());
        }
    }

    #[test]
    fn session_requires_an_explicit_local_session() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["random", "Photos.cocatalog", "x.eip"] {
            let p = dir.path().join(name);
            std::fs::write(&p, b"stand-in").unwrap();
            assert!(session_path(p.to_str().unwrap()).is_err());
        }
        assert!(session_path(dir.path().to_str().unwrap()).is_err());
        let db = dir.path().join("Shoot.cosessiondb");
        std::fs::write(&db, b"").unwrap();
        std::fs::create_dir(dir.path().join("Capture")).unwrap();
        session_path(dir.path().to_str().unwrap()).unwrap();
        session_path(db.to_str().unwrap()).unwrap();
    }
}
