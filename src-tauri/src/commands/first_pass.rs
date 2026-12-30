// First-pass decisions are reversible annotations, independent of global selection.
use crate::AppState;
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use tauri::{Emitter, State};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[schemars(length(min = 1, max = 100))]
    pub image_ids: Vec<String>,
}
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Pending,
    Keeper,
    Deferred,
    Restored,
    Undo,
}
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub scope: Scope,
    pub preview_token: String,
    /// Map a subset of the preview IDs to keeper, deferred, restored pending (clear), or undo (one level).
    pub changes: BTreeMap<String, Choice>,
    pub confirm: bool,
}
#[derive(Serialize)]
pub struct Frame {
    id: String,
    group: Option<String>,
    focus: Option<f64>,
    brightness: Option<f64>,
    clipping: Option<f64>,
    protected: Option<&'static str>,
    warning: Option<&'static str>,
    sharpest: Option<String>,
    choice: Choice,
}
#[derive(Serialize)]
pub struct Review {
    frames: Vec<Frame>,
    preview_token: String,
}
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    (values[mid] + values[(values.len() - 1) / 2]) / 2.
}
fn classify(rows: &mut [Frame]) {
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (i, f) in rows.iter_mut().enumerate() {
        if let Some(g) = &f.group {
            groups.entry(g.clone()).or_default().push(i)
        } else {
            f.protected.get_or_insert("Ungrouped or multiple groups");
        }
    }
    for members in groups.values() {
        let valid: Vec<_> = members
            .iter()
            .copied()
            .filter(|&i| {
                rows[i].focus.is_some()
                    && rows[i].brightness.is_some()
                    && rows[i].clipping.is_some()
                    && !matches!(rows[i].protected, Some("Unavailable" | "Rejected"))
            })
            .collect();
        if valid.len() < 2 {
            for &i in members {
                rows[i].protected.get_or_insert("No measured peer");
            }
            continue;
        }
        let med = |get: fn(&Frame) -> Option<f64>| {
            median(valid.iter().filter_map(|&i| get(&rows[i])).collect())
        };
        let focus = med(|f| f.focus);
        let clipping = med(|f| f.clipping);
        let dark = med(|f| f.brightness) < 0.18;
        let best = *valid
            .iter()
            .min_by(|&&a, &&b| {
                rows[b]
                    .focus
                    .partial_cmp(&rows[a].focus)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(rows[a].id.cmp(&rows[b].id))
            })
            .unwrap();
        let sharpest = rows[best].id.clone();
        for &i in &valid {
            let f = &mut rows[i];
            f.sharpest = Some(sharpest.clone());
            if dark {
                f.protected.get_or_insert("Dark scene");
            }
            if i == best {
                f.protected.get_or_insert("Sharpest");
            }
            if f.protected.is_some() {
                continue;
            }
            if f.clipping.is_some_and(|v| v > 0.55 && v - clipping > 0.35) {
                f.warning = Some("Clipping")
            } else if f.focus.is_some_and(|v| v < focus * 0.12) {
                f.warning = Some("Soft focus")
            }
        }
    }
}
fn read(db: &Connection, scope: &Scope) -> Result<Review> {
    let ids = &scope.image_ids;
    ensure!(
        (1..=100).contains(&ids.len())
            && ids.iter().all(|i| !i.trim().is_empty() && i.len() <= 128)
            && ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
        "Choose 1–100 different images"
    );
    let mut query=db.prepare("SELECT (SELECT CASE WHEN count(*)=1 THEN min(group_id) END FROM image_similarity_group_items WHERE image_id=i.id),
 q.focus_score,q.mean_luma,q.clipped_highlight_pct+q.clipped_shadow_pct,s.decision,s.star_rating,a.value,
 EXISTS(SELECT 1 FROM image_files f WHERE f.image_id=i.id AND f.missing_at IS NULL AND f.library_member=1)
 FROM images i LEFT JOIN image_quality_metrics q ON q.image_id=i.id AND q.analyzer_version='quality-v1'
 LEFT JOIN selections s ON s.image_id=i.id AND s.project_id='__global__'
 LEFT JOIN app_settings a ON a.key='first-pass.v1.'||i.id WHERE i.id=?1")?;
    let mut frames = Vec::new();
    for id in ids {
        let f = query
            .query_row([id], |r| {
                let focus: Option<f64> = r.get(1)?;
                let decision: Option<String> = r.get(4)?;
                let protected = if !r.get::<_, bool>(7)? {
                    Some("Unavailable")
                } else if decision.as_deref() == Some("reject") {
                    Some("Rejected")
                } else if decision.as_deref() == Some("accept")
                    || r.get::<_, Option<i64>>(5)? == Some(5)
                {
                    Some("Keeper")
                } else if focus.is_none() {
                    Some("Needs analysis")
                } else {
                    None
                };
                let choice = match r.get::<_, Option<String>>(6)?.as_deref() {
                    Some("keeper") => Choice::Keeper,
                    Some("deferred") => Choice::Deferred,
                    Some("restored") => Choice::Restored,
                    _ => Choice::Pending,
                };
                Ok(Frame {
                    id: id.clone(),
                    group: r.get(0)?,
                    focus,
                    brightness: r.get(2)?,
                    clipping: r.get(3)?,
                    protected,
                    warning: None,
                    sharpest: None,
                    choice,
                })
            })
            .optional()?
            .ok_or_else(|| anyhow::anyhow!("Image no longer in library. Refresh the grid."))?;
        frames.push(f);
    }
    classify(&mut frames);
    let preview_token = hex::encode(Sha256::digest(serde_json::to_vec(&frames)?));
    Ok(Review {
        frames,
        preview_token,
    })
}
pub(crate) fn preview(db: &mut Connection, scope: Scope) -> Result<Review> {
    let tx = db.transaction()?;
    let review = read(&tx, &scope)?;
    tx.commit()?;
    Ok(review)
}
pub(crate) fn update(db: &mut Connection, input: Update) -> Result<Review> {
    ensure!(
        input.confirm && !input.changes.is_empty() && input.changes.len() <= 100,
        "Confirm the first-pass changes"
    );
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let review = read(&tx, &input.scope)?;
    ensure!(
        review.preview_token == input.preview_token,
        "Review changed. Refresh before deciding."
    );
    for (id, choice) in input.changes {
        let f = review
            .frames
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| anyhow::anyhow!("Outside review scope"))?;
        let key = format!("first-pass.v1.{id}");
        let undo_key = format!("first-pass.undo.v1.{id}");
        let choice = if choice == Choice::Undo {
            let previous: String = tx
                .query_row(
                    "SELECT value FROM app_settings WHERE key=?1",
                    [&undo_key],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| anyhow::anyhow!("No previous first-pass decision"))?;
            tx.execute("DELETE FROM app_settings WHERE key=?1", [undo_key])?;
            let old: Choice = serde_json::from_str(&previous)?;
            ensure!(
                old != Choice::Undo && (old != Choice::Deferred || f.warning.is_some()),
                "Previous warning no longer valid"
            );
            old
        } else {
            if choice == Choice::Deferred {
                ensure!(
                    f.warning.is_some() && f.choice == Choice::Pending,
                    "Cannot defer a protected frame"
                )
            }
            if choice == Choice::Restored {
                ensure!(f.choice == Choice::Deferred, "Frame is not deferred")
            }
            tx.execute("INSERT INTO app_settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![undo_key,serde_json::to_string(&f.choice)?])?;
            choice
        };
        if choice == Choice::Pending {
            tx.execute("DELETE FROM app_settings WHERE key=?1", [key])?;
            continue;
        }
        let value = serde_json::to_value(choice)?;
        tx.execute("INSERT INTO app_settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value.as_str()])?;
    }
    let result = read(&tx, &input.scope)?;
    tx.commit()?;
    Ok(result)
}
#[tauri::command]
pub async fn preview_first_pass(
    state: State<'_, AppState>,
    scope: Scope,
) -> Result<Review, String> {
    preview(&mut state.db.conn.lock(), scope).map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn update_first_pass(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    input: Update,
) -> Result<Review, String> {
    let result = update(&mut state.db.conn.lock(), input).map_err(|e| e.to_string())?;
    let _ = app.emit("first-pass-changed", ());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope() -> Scope {
        Scope {
            image_ids: ["a", "b", "c", "d", "e", "f", "g", "h", "i"]
                .map(String::from)
                .to_vec(),
        }
    }
    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../db_core/schema.sql"))
            .unwrap();
        for g in ["day", "night"] {
            db.execute("INSERT INTO image_similarity_groups(id,model_name,threshold,method,created_at,updated_at) VALUES(?1,'clip',0.9,'cosine','t','t')",[g]).unwrap();
        }
        for (i, id) in scope().image_ids.iter().enumerate() {
            db.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at) VALUES(?1,?1,10,10,'png',8,'t','t')",[id]).unwrap();
            db.execute(
                "INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES(?1,?1,?1,'t')",
                [id],
            )
            .unwrap();
            if i != 8 {
                db.execute(
                    "INSERT INTO image_similarity_group_items VALUES(?1,?2,.99,?3)",
                    params![if i < 5 { "day" } else { "night" }, id, i as i64],
                )
                .unwrap();
            }
            db.execute(
                "INSERT INTO image_quality_metrics VALUES(?1,'quality-v1',?2,.1,.8,0,?3,?4,.4,'t')",
                params![
                    id,
                    if [1, 3, 6, 8].contains(&i) { 1 } else { 120 },
                    if i == 2 { 0.95 } else { 0.0 },
                    if i >= 5 { 0.1 } else { 0.5 }
                ],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO selections(image_id,star_rating,decision) VALUES('d',4,'accept')",
            [],
        )
        .unwrap();
        db
    }
    fn change(review: &Review, id: &str, choice: Choice) -> Update {
        Update {
            scope: scope(),
            preview_token: review.preview_token.clone(),
            changes: BTreeMap::from([(id.into(), choice)]),
            confirm: true,
        }
    }
    #[test]
    fn protections_and_stale_undo() {
        let mut db = fixture();
        let before = db.total_changes();
        let view = preview(&mut db, scope()).unwrap();
        assert_eq!(before, db.total_changes());
        assert_eq!(
            view.frames
                .iter()
                .filter_map(|f| f.warning)
                .collect::<Vec<_>>(),
            ["Soft focus", "Clipping"]
        );
        assert_eq!(view.frames[1].sharpest.as_deref(), Some("a"));
        let mut invalid = change(&view, "b", Choice::Deferred);
        invalid.changes.insert("d".into(), Choice::Deferred);
        assert!(update(&mut db, invalid).is_err());
        let next = update(&mut db, change(&view, "b", Choice::Deferred)).unwrap();
        assert!(update(&mut db, change(&view, "c", Choice::Deferred)).is_err());
        let kept = update(&mut db, change(&next, "b", Choice::Keeper)).unwrap();
        let undone = update(&mut db, change(&kept, "b", Choice::Undo)).unwrap();
        assert_eq!(undone.frames[1].choice, Choice::Deferred);
        assert!(update(&mut db, change(&undone, "b", Choice::Undo)).is_err());
        let restored = update(&mut db, change(&undone, "b", Choice::Restored)).unwrap();
        assert!(update(&mut db, change(&restored, "b", Choice::Deferred)).is_err());
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM selections WHERE decision='accept'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}
