//! Desktop socket only. State-changing calls are scoped to a verified asset or preview.
use super::*;
use crate::commands::{capture_export, capture_one, capture_versions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Session {
    /// Absolute path of an approved local .cosessiondb file or Session folder.
    path: String,
    /// Omit for read-only preview. Repeat its exact token with confirm=true to import.
    token: Option<String>,
    confirm: Option<bool>,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Version {
    collection: String,
    image_id: String,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Draft {
    collection: String,
    image_id: String,
    /// Saved Cull draft, as returned by capture_one_versions. Must match exactly.
    recipe: String,
    /// Basename without extension. Only a new file under Downloads is allowed.
    name: String,
    /// jpg or tif
    format: String,
    confirm: bool,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Edit {
    Open,
    State,
    Apply,
    Export,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Develop {
    /// open from the active Loupe, state, apply or export from the active Develop editor.
    action: Edit,
    image_id: String,
    /// Required for apply/export. Use the revision returned by state.
    revision: Option<String>,
    /// Full updated Recipe JSON from state. Crop = L,T,R,B percentages; angle in degrees. Includes curves, LUT, film negative, retouch and highlights. Only for apply.
    recipe: Option<String>,
    /// Optional RAW renderer on apply: compat (LibRaw) or apple.
    renderer: Option<String>,
    /// Only for export: jpg or tif (16-bit), original cropped size, Downloads.
    format: Option<String>,
    /// Only for export: unused basename without extension.
    name: Option<String>,
    confirm: Option<bool>,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Track {
    State,
    Load,
    Remove,
    Show,
    Hide,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Captions {
    action: Track,
    /// Current player token from state. Changes when switching clips or replacing captions.
    revision: Option<String>,
    /// Inline WebVTT for load. No file paths. Preview only.
    vtt: Option<String>,
    confirm: Option<bool>,
}
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pair {
    /// Both current stable IDs required to change the active pane. Omit all for state.
    left: Option<String>,
    right: Option<String>,
    active: Option<String>,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    /// Literal text matched against a filename (case insensitive for ASCII).
    filename: String,
    /// Manual collection ID or "library".
    scope: String,
    limit: Option<u32>,
}

fn approved(confirm: Option<bool>) -> Result<(), String> {
    if confirm == Some(true) {
        Ok(())
    } else {
        Err("Explicit user confirmation required".into())
    }
}
#[tool_router(router=workflow_router)]
impl CullMcp {
    #[tool(
        description = "Search photo filenames in the local library or one manual collection. Returns stable IDs, global rating and decision. No file access."
    )]
    fn search_library_filenames(
        &self,
        Parameters(p): Parameters<Search>,
    ) -> Result<String, String> {
        let limit = p.limit.unwrap_or(50);
        if !(1..=200).contains(&limit)
            || p.filename.trim().is_empty()
            || p.filename.len() > 256
            || p.filename.contains(['/', '\0'])
        {
            return Err("Use a filename fragment and limit 1..200".into());
        }
        let state = self.app_handle.state::<AppState>();
        let db = state.db.conn.lock();
        if p.scope!="library"&&!db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND collection_type='manual')",[&p.scope],|r|r.get::<_,bool>(0)).map_err(|e|e.to_string())?{return Err("Unknown collection".into())}
        let mut q=db.prepare("SELECT i.id,f.path,s.star_rating,s.decision FROM image_files f JOIN images i ON f.image_id=i.id LEFT JOIN selections s ON s.image_id=i.id AND s.project_id='__global__' WHERE f.missing_at IS NULL AND instr(lower(f.path),lower(?1))>0 AND ((?2='library' AND f.library_member=1) OR EXISTS(SELECT 1 FROM collection_items c WHERE c.image_id=i.id AND c.collection_id=?2)) ORDER BY i.id,f.path").map_err(|e|e.to_string())?;
        let mut rows = q
            .query(rusqlite::params![p.filename, p.scope])
            .map_err(|e| e.to_string())?;
        let mut result = Vec::new();
        let mut seen = std::collections::HashSet::new();
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            let path: String = row.get(1).map_err(|e| e.to_string())?;
            let name = path.rsplit('/').next().unwrap_or("");
            if !name
                .to_ascii_lowercase()
                .contains(&p.filename.to_ascii_lowercase())
            {
                continue;
            }
            let id: String = row.get(0).map_err(|e| e.to_string())?;
            if seen.insert(id.clone()) {
                result.push(json!({"image_id":id,"filename":name,"stars":row.get::<_,Option<i64>>(2).map_err(|e|e.to_string())?,"decision":row.get::<_,Option<String>>(3).map_err(|e|e.to_string())?}));
            }
            if result.len() == limit as usize {
                break;
            }
        }
        Ok(json!(result).to_string())
    }

    #[tool(
        description = "Preview an approved local Capture One Session. To import, repeat path and returned token only after approval with confirm=true. Reads the Session without launching Capture One."
    )]
    async fn capture_one_session(
        &self,
        Parameters(p): Parameters<Session>,
    ) -> Result<String, String> {
        if !std::path::Path::new(&p.path).is_absolute() {
            return Err("Absolute path required".into());
        }
        if p.token.is_none() && p.confirm != Some(true) {
            return Ok(json!(capture_one::preview_capture_one(p.path).await?).to_string());
        }
        approved(p.confirm)?;
        let token = p.token.ok_or("Preview first")?;
        let receipt = capture_one::import_capture_one(
            self.app_handle.state(),
            p.path,
            token,
            tauri::ipc::Channel::new(|_| Ok(())),
        )
        .await?;
        let _ = self.app_handle.emit("capture-one:catalog-changed", ());
        Ok(json!(receipt).to_string())
    }
    #[tool(
        description = "Read saved Cull draft, paired JPEG references and supported masks for a Session collection and image ID."
    )]
    async fn capture_one_versions(
        &self,
        Parameters(p): Parameters<Version>,
    ) -> Result<String, String> {
        Ok(
            capture_versions::capture_versions(self.app_handle.state(), p.collection, p.image_id)
                .await?
                .to_string(),
        )
    }
    #[tool(
        description = "Export a confirmed existing Session draft as a new JPG or 16-bit TIFF in Downloads. Requires matching collection, image and exact saved draft."
    )]
    async fn export_capture_one_draft(
        &self,
        Parameters(p): Parameters<Draft>,
    ) -> Result<String, String> {
        approved(Some(p.confirm))?;
        let v = capture_versions::capture_versions(
            self.app_handle.state(),
            p.collection.clone(),
            p.image_id.clone(),
        )
        .await?;
        if v["saved"].as_str() != Some(p.recipe.as_str()) {
            return Err("Missing or stale draft".into());
        }
        let output = serde_json::from_value(
            json!({"name":p.name,"format":p.format,"quality":94,"destination":"downloads"}),
        )
        .map_err(|e| e.to_string())?;
        let result = capture_export::export_capture_draft(
            self.app_handle.clone(),
            self.app_handle.state(),
            p.collection,
            p.image_id,
            p.recipe,
            output,
        )
        .await?;
        Ok(result.ok_or("Export cancelled")?.to_string())
    }
    #[tool(
        description = "Read or edit the active Develop recipe with history, or export a new full-size copy. First show_image in Loupe then open, then state. Apply/export require explicit approval and matching state revision."
    )]
    async fn develop_photo(&self, Parameters(p): Parameters<Develop>) -> Result<String, String> {
        if matches!(p.action, Edit::Apply | Edit::Export) {
            approved(p.confirm)?;
        }
        if p.recipe.as_ref().is_some_and(|s| s.len() > 3_000_000) {
            return Err("Recipe too large".into());
        }
        self.workflow(json!({"develop":p})).await
    }
    #[tool(
        description = "Inspect one active Today player or load, remove, show or hide preview captions. Changes require its current revision and confirmation. Never writes sidecars."
    )]
    async fn video_captions(&self, Parameters(p): Parameters<Captions>) -> Result<String, String> {
        if !matches!(p.action, Track::State) {
            approved(p.confirm)?;
        }
        if matches!(p.action, Track::Load) != p.vtt.is_some()
            || p.vtt.as_ref().is_some_and(|s| {
                s.len() > 256_000 || !s.starts_with("WEBVTT") || !s.contains("-->")
            })
        {
            return Err("Use inline WebVTT only with load (maximum 256 KB)".into());
        }
        self.workflow(json!({"captions":p})).await
    }
    #[tool(
        description = "Read the visible Compare pair or activate one pane by stable ID with both expected pane IDs. Never changes ratings."
    )]
    async fn compare_panes(&self, Parameters(p): Parameters<Pair>) -> Result<String, String> {
        self.workflow(json!({"compare":p})).await
    }
}
impl CullMcp {
    async fn workflow(&self, request: Value) -> Result<String, String> {
        static ACTIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = ACTIVE
            .try_lock()
            .map_err(|_| "Another workflow is in progress")?;
        self.presentation_request("main", json!({"workflow":request}))
            .await
            .map(|v| v.to_string())
    }
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::workflow_router()
}
