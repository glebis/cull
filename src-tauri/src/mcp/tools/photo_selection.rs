// Copyright (c) 2026-present Gleb Kalinin. Implementation assisted by AI.
// Local manual-collection pilot. No file decoding, ratings or decision writes.
use super::{tool, tool_router, AuthContext, CullMcp, Parameters, ToolRouter};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use tauri::{Emitter, Manager};

pub(super) fn visible(auth: &AuthContext, name: &str) -> bool {
    !matches!(name, "preview_event_selection" | "save_event_selection")
        || matches!(auth, AuthContext::Local)
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::photo_selection_router()
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    /// Use event-v1. Rank by stars, then exposure, then focus, then ascending ID.
    preset: String,
    /// Unique explicit library IDs. No implicit whole-catalog selection.
    #[schemars(length(min = 1, max = 100))]
    image_ids: Vec<String>,
    /// Existing ordinary local manual collection, bound to this preview.
    collection_id: String,
    #[schemars(range(max = 5))]
    min_stars: u8,
    #[schemars(range(min = 0.0, max = 1.0))]
    min_exposure: f64,
    #[schemars(range(min = 0.0))]
    min_focus: f64,
    #[schemars(range(min = 1, max = 10))]
    group_cap: u8,
    /// Protect these images from automatic selection or exclusion. They require human review.
    #[serde(default)]
    #[schemars(length(max = 100))]
    intentional_blur_ids: Vec<String>,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Save {
    request: Request,
    preview_token: String,
    /// Must be true. Append only the selected IDs to the previewed collection.
    confirm: bool,
}

#[derive(Serialize)]
struct Evidence {
    id: String,
    hash: String,
    available: bool,
    stars: Option<i64>,
    decision: Option<String>,
    focus: Option<f64>,
    exposure: Option<f64>,
    version: Option<String>,
    analyzed: Option<String>,
    first_pass: Option<String>,
    groups: Vec<(String, String, String)>,
}
fn evidence(db: &Connection, id: &str) -> rusqlite::Result<Option<Evidence>> {
    let mut item = db
        .query_row(
            "SELECT i.sha256_hash, EXISTS(
             SELECT 1 FROM image_files f
             WHERE f.image_id=i.id AND f.missing_at IS NULL AND f.library_member=1
         ), s.star_rating, s.decision, q.focus_score, q.exposure_score,
         q.analyzer_version, q.analyzed_at, (SELECT value FROM app_settings WHERE key='first-pass.v1.'||i.id)
         FROM images i
         LEFT JOIN selections s ON s.image_id=i.id AND s.project_id='__global__'
         LEFT JOIN image_quality_metrics q ON q.image_id=i.id WHERE i.id=?1",
            [id],
            |r| {
                Ok(Evidence {
                    id: id.into(),
                    hash: r.get(0)?,
                    available: r.get(1)?,
                    stars: r.get(2)?,
                    decision: r.get(3)?,
                    focus: r.get(4)?,
                    exposure: r.get(5)?,
                    version: r.get(6)?,
                    analyzed: r.get(7)?,
                    first_pass: r.get(8)?,
                    groups: vec![],
                })
            },
        )
        .optional()?;
    if let Some(v) = &mut item {
        // Two memberships already make the group ambiguous.
        let mut stmt = db.prepare(
            "SELECT g.id,g.model_name,g.updated_at FROM image_similarity_group_items m
             JOIN image_similarity_groups g ON g.id=m.group_id
             WHERE m.image_id=?1 ORDER BY g.id LIMIT 2",
        )?;
        v.groups = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(item)
}
fn sql_error(_: rusqlite::Error) -> String {
    "Catalog operation failed. No changes committed.".into()
}
fn run(db: &mut Connection, mut req: Request, token: Option<String>) -> Result<String, String> {
    let save = token.is_some();
    req.image_ids.sort();
    req.intentional_blur_ids.sort();
    let ids: BTreeSet<_> = req.image_ids.iter().collect();
    if req.preset != "event-v1"
        || !(1..=100).contains(&req.image_ids.len())
        || ids.len() != req.image_ids.len()
        || req
            .image_ids
            .iter()
            .chain([&req.collection_id])
            .any(|id| id.trim().is_empty() || id.len() > 128)
        || req.intentional_blur_ids.len() > 100
        || req.intentional_blur_ids.iter().any(|id| !ids.contains(id))
        || !(1..=10).contains(&req.group_cap)
        || req.min_stars > 5
        || !(0.0..=1.0).contains(&req.min_exposure)
        || !req.min_focus.is_finite()
        || req.min_focus < 0.0
    {
        return Err("Invalid event-v1 thresholds, scope or IDs".into());
    }
    let tx = db
        .transaction_with_behavior(if save {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        })
        .map_err(sql_error)?;
    let destination = tx
        .query_row(
            "SELECT name,created_at FROM projects WHERE id=?1 AND id!='__global__'
         AND collection_type='manual' AND COALESCE(is_preset,0)=0
         AND owning_session_id IS NULL AND folder_path IS NULL AND filter_json IS NULL
         AND NOT EXISTS(SELECT 1 FROM selection_runs WHERE id=?1)",
            [&req.collection_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(sql_error)?
        .ok_or("Existing local manual collection required")?;
    let rows = req
        .image_ids
        .iter()
        .map(|id| evidence(&tx, id))
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql_error)?;
    // Process-bound receipt. Compare the full input snapshot under the same lock as append.
    static SALT: std::sync::OnceLock<uuid::Uuid> = std::sync::OnceLock::new();
    let mut digest = Sha256::new();
    digest.update(SALT.get_or_init(uuid::Uuid::new_v4).as_bytes());
    digest
        .update(serde_json::to_vec(&(&req, &destination, &rows)).map_err(|_| "Invalid evidence")?);
    let receipt = hex::encode(digest.finalize());
    if token.is_some_and(|t| t != receipt) {
        return Err("Preview stale or mismatched. Preview again.".into());
    }
    let mut items = BTreeMap::new();
    let mut ranked = Vec::new();
    for (id, row) in req.image_ids.iter().zip(&rows) {
        let mut reasons = Vec::new();
        let mut item = json!({"id":id,"status":"review","uncertainty":"missing or protected"});
        if req.intentional_blur_ids.contains(id) {
            reasons.push("intentional_blur")
        }
        if let Some(v) = row {
            item["metrics"] =
                json!({"stars":v.stars,"focus":v.focus,"exposure":v.exposure,"analyzer":v.version});
            match v.first_pass.as_deref() {
                Some("keeper") => reasons.push("first_pass_keeper"),
                Some("deferred") => reasons.push("first_pass_deferred"),
                _ => {}
            }
            if !v.available {
                reasons.push("unavailable")
            }
            match v.decision.as_deref() {
                Some("accept") => reasons.push("keeper"),
                Some("reject") => reasons.push("existing_reject"),
                Some("undecided") => (),
                _ => reasons.push("missing_decision"),
            }
            if v.stars == Some(5) {
                reasons.push("five_star_keeper")
            }
            if v.groups.len() != 1 {
                reasons.push("missing_or_ambiguous_group")
            }
            if v.version.as_deref() != Some("quality-v1") {
                reasons.push("missing_or_unsupported_analyzer")
            }
            if let (Some(stars), Some(focus), Some(exposure)) = (v.stars, v.focus, v.exposure) {
                if !(0..=5).contains(&stars)
                    || !focus.is_finite()
                    || focus < 0.0
                    || !(0.0..=1.0).contains(&exposure)
                {
                    reasons.push("invalid_metrics")
                }
                if reasons.is_empty() {
                    item["group_id"] = json!(v.groups[0].0);
                    item["uncertainty"] = json!("global focus may reflect background detail");
                    if stars < i64::from(req.min_stars) {
                        reasons.push("below_stars")
                    }
                    if focus < req.min_focus {
                        reasons.push("below_focus")
                    }
                    if exposure < req.min_exposure {
                        reasons.push("below_exposure")
                    }
                    if reasons.is_empty() {
                        ranked.push((stars, exposure, focus, id, &v.groups[0].0))
                    } else {
                        item["status"] = json!("below_threshold")
                    }
                }
            } else {
                reasons.push("missing_rating_or_quality")
            }
        } else {
            reasons.push("unknown_image")
        }
        item["reasons"] = json!(reasons);
        items.insert(id, item);
    }
    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.total_cmp(&a.1))
            .then(b.2.total_cmp(&a.2))
            .then(a.3.cmp(b.3))
    });
    let mut counts = BTreeMap::new();
    let mut selected = vec![];
    let mut ranked_ids = vec![];
    for (_, _, _, id, group) in ranked {
        ranked_ids.push(id);
        let count = counts.entry(group).or_insert(0u8);
        let item = items.get_mut(id).ok_or("Unexpected rank")?;
        item["rank"] = json!(ranked_ids.len());
        if *count < req.group_cap {
            *count += 1;
            selected.push(id);
            item["status"] = json!("selected");
            item["reasons"] = json!(["meets_thresholds", "within_group_cap"]);
        } else {
            item["status"] = json!("alternate");
            item["reasons"] = json!(["group_cap"]);
        }
    }
    let mut added = 0;
    if save {
        for id in &selected {
            added += tx
                .execute(
                    "INSERT INTO collection_items(collection_id,image_id,position)
                 SELECT ?1,?2,COALESCE(MAX(position),-1)+1 FROM collection_items
                 WHERE collection_id=?1 ON CONFLICT(collection_id,image_id) DO NOTHING",
                    rusqlite::params![req.collection_id, id],
                )
                .map_err(sql_error)?;
        }
    }
    let result = json!({
        "request": req, "preview_token": receipt, "ranked_ids": ranked_ids,
        "selected_ids":selected, "items":items, "saved":save, "added":added
    });
    tx.commit().map_err(sql_error)?;
    Ok(result.to_string())
}
#[tauri::command]
pub(crate) async fn preview_event_selection(
    state: tauri::State<'_, crate::AppState>,
    request: Request,
) -> Result<String, String> {
    run(&mut state.db.conn.lock(), request, None)
}
#[tauri::command]
pub(crate) async fn save_event_selection(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::AppState>,
    save: Save,
) -> Result<String, String> {
    if !save.confirm {
        return Err("Explicit confirmation required".into());
    }
    let result = run(
        &mut state.db.conn.lock(),
        save.request,
        Some(save.preview_token),
    )?;
    let _ = app.emit("collections-changed", ());
    Ok(result)
}
#[tool_router(router = photo_selection_router)]
impl CullMcp {
    #[tool(
        description = "Local only. Preview event-v1 selection over explicit IDs using stored metrics. No writes. Missing data, keepers and intentional blur require review."
    )]
    fn preview_event_selection(
        &self,
        Parameters(req): Parameters<Request>,
    ) -> Result<String, String> {
        if !visible(&self.auth, "preview_event_selection") {
            return Err("Local access required".into());
        }
        let state = self.app_handle.state::<crate::AppState>();
        let mut db = state.db.conn.lock();
        run(&mut db, req, None)
    }
    #[tool(
        description = "Local only. Confirm a matching event-v1 preview and append its selected IDs to the same manual collection. No rating or file changes."
    )]
    fn save_event_selection(&self, Parameters(save): Parameters<Save>) -> Result<String, String> {
        if !visible(&self.auth, "save_event_selection") || !save.confirm {
            return Err("Local access and explicit confirmation required".into());
        }
        let state = self.app_handle.state::<crate::AppState>();
        let mut db = state.db.conn.lock();
        let result = run(&mut db, save.request, Some(save.preview_token))?;
        drop(db);
        let _ = self.app_handle.emit("collections-changed", ());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_evidence_preview_and_conditional_append() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../db_core/schema.sql"))
            .unwrap();
        db.execute_batch("
            INSERT INTO projects(id,name,created_at) VALUES('target','Review','now');
            INSERT INTO image_similarity_groups(id,model_name,threshold,method,created_at,updated_at)
            VALUES('g','clip',0.9,'cosine','t','t');").unwrap();
        for id in ["a", "b", "keep", "blur", "missing"] {
            db.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at)
                        VALUES(?1,?1,2,2,'png',8,'t','t')",[id]).unwrap();
            db.execute(
                "INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES(?1,?1,?1,'t')",
                [id],
            )
            .unwrap();
            db.execute(
                "INSERT INTO selections(image_id,star_rating,decision)
                        VALUES(?1,3,CASE WHEN ?1='keep' THEN 'accept' ELSE 'undecided' END)",
                [id],
            )
            .unwrap();
            db.execute(
                "INSERT INTO image_similarity_group_items VALUES('g',?1,0.98,1)",
                [id],
            )
            .unwrap();
            if id != "missing" {
                db.execute("INSERT INTO image_quality_metrics VALUES(?1,'quality-v1',90,.1,.8,0,0,.4,.4,'t')",[id]).unwrap();
            }
        }
        let request = || Request {
            preset: "event-v1".into(),
            image_ids: ["b", "a", "keep", "blur", "missing"]
                .map(String::from)
                .to_vec(),
            intentional_blur_ids: vec!["blur".into()],
            collection_id: "target".into(),
            min_stars: 2,
            min_focus: 30.,
            min_exposure: 0.4,
            group_cap: 1,
        };
        let changes = db.total_changes();
        let preview: serde_json::Value =
            serde_json::from_str(&run(&mut db, request(), None).unwrap()).unwrap();
        assert_eq!(db.total_changes(), changes);
        assert_eq!(preview["selected_ids"], json!(["a"]));
        for id in ["blur", "keep", "missing"] {
            assert_eq!(preview["items"][id]["status"], "review");
        }
        let token = || Some(preview["preview_token"].as_str().unwrap().to_owned());
        for added in [1, 0] {
            let result: serde_json::Value =
                serde_json::from_str(&run(&mut db, request(), token()).unwrap()).unwrap();
            assert_eq!(result["added"], added);
        }
        assert_eq!(db.total_changes(), changes + 1);
        db.execute("UPDATE selections SET star_rating=4 WHERE image_id='b'", [])
            .unwrap();
        assert!(run(&mut db, request(), token())
            .unwrap_err()
            .contains("stale"));
    }
}
