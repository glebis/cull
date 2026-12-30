use super::*;
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Preset {
    Balanced,
    Rated,
    Motion,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Criteria {
    /// Exactly "library" or a manual collection ID from list_collections.
    scope: String,
    /// balanced uses stored focus and exposure, rated uses stars only, motion ignores focus by default.
    preset: Preset,
    /// Minimum Laplacian variance (not a probability). Defaults to 100 for balanced.
    min_focus: Option<f64>,
    /// Minimum exposure score (0 to 1). Defaults to 0.5 for balanced and motion.
    min_exposure: Option<f64>,
    /// Minimum global stars, 0 to 5. Defaults to 4 for rated, otherwise 0.
    min_stars: Option<u8>,
    /// Keep the highest ranked match per existing similarity group. No new analysis.
    one_per_group: Option<bool>,
    /// Number of proposed picks, 1 to 100. Defaults to 20.
    limit: Option<u8>,
}
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Apply {
    criteria: Criteria,
    preview_token: String,
    /// New manual collection name. Existing, different collections are never overwritten.
    name: String,
    /// Must be true only after the user approves this exact preview and name.
    confirm: bool,
}
#[derive(Serialize, Debug)]
struct Candidate {
    image_id: String,
    stars: u8,
    focus: Option<f64>,
    exposure: Option<f64>,
    groups: Vec<String>,
}
impl Criteria {
    fn rank(&self, db: &Connection) -> Result<(Value, Vec<String>, String)> {
        let f = self
            .min_focus
            .or(matches!(self.preset, Preset::Balanced).then_some(100.));
        let e = self
            .min_exposure
            .or((!matches!(self.preset, Preset::Rated)).then_some(0.5));
        let s = self
            .min_stars
            .unwrap_or(if matches!(self.preset, Preset::Rated) {
                4
            } else {
                0
            });
        let cap = self.limit.unwrap_or(20);
        ensure!(
            (1..=100).contains(&cap)
                && s <= 5
                && f.is_none_or(|v| v.is_finite() && v >= 0.)
                && e.is_none_or(|v| (0.0..=1.).contains(&v)),
            "Invalid threshold or limit"
        );
        ensure!(self.scope=="library"||db.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 AND coalesce(collection_type,'manual')='manual')",[&self.scope],|r|r.get::<_,bool>(0))?,"Unknown manual collection");
        let mut query=db.prepare("SELECT i.id,coalesce(s.star_rating,0),q.focus_score,q.exposure_score,
 (SELECT json_group_array(group_id) FROM (SELECT group_id FROM image_similarity_group_items WHERE image_id=i.id ORDER BY group_id)),i.sha256_hash,s.decision,(SELECT value FROM app_settings WHERE key='first-pass.v1.'||i.id)
 FROM images i LEFT JOIN selections s ON s.image_id=i.id AND s.project_id='__global__'
 LEFT JOIN image_quality_metrics q ON q.image_id=i.id AND q.analyzer_version=?2
 WHERE (?1='library' OR EXISTS(SELECT 1 FROM collection_items c WHERE c.collection_id=?1 AND c.image_id=i.id))
 AND EXISTS(SELECT 1 FROM image_files f WHERE f.image_id=i.id AND f.missing_at IS NULL AND (f.library_member=1 OR ?1<>'library'))
 AND lower(i.format) NOT IN ('pdf','mp4','mov','webm','m4v')
 ORDER BY i.id LIMIT 50001")?;
        let mut rows = query.query(params![
            self.scope,
            crate::db_core::quality::QUALITY_ANALYZER_VERSION
        ])?;
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(self)?);
        let mut eligible = Vec::new();
        let mut deferred = 0;
        let (mut total, mut missing, mut rejected, mut below, mut duplicates) = (0, 0, 0, 0, 0);
        while let Some(r) = rows.next()? {
            total += 1;
            ensure!(
                total <= 50000,
                "Use a smaller collection (maximum 50000 assets)"
            );
            let c = Candidate {
                image_id: r.get(0)?,
                stars: r.get(1)?,
                focus: r.get(2)?,
                exposure: r.get(3)?,
                groups: serde_json::from_str(&r.get::<_, String>(4)?)?,
            };
            let decision = r.get::<_, Option<String>>(6)?;
            let first_pass = r.get::<_, Option<String>>(7)?;
            digest.update(serde_json::to_vec(&(
                &first_pass,
                &c,
                r.get::<_, String>(5)?,
                &decision,
            ))?);
            if first_pass.as_deref() == Some("deferred") {
                deferred += 1;
                continue;
            }
            if decision.as_deref() == Some("reject") {
                rejected += 1;
                continue;
            }
            if (f.is_some() && c.focus.is_none()) || (e.is_some() && c.exposure.is_none()) {
                missing += 1;
                continue;
            }
            if c.stars < s
                || f.zip(c.focus).is_some_and(|(a, b)| b < a)
                || e.zip(c.exposure).is_some_and(|(a, b)| b < a)
            {
                below += 1;
                continue;
            }
            eligible.push(c);
        }
        eligible.sort_by(|a, b| {
            b.stars
                .cmp(&a.stars)
                .then_with(|| {
                    if f.is_some() {
                        b.focus
                            .partial_cmp(&a.focus)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| {
                    if e.is_some() {
                        b.exposure
                            .partial_cmp(&a.exposure)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| a.image_id.cmp(&b.image_id))
        });
        let mut seen = HashSet::new();
        let mut picks = Vec::new();
        let mut ids = Vec::new();
        for c in eligible {
            if self.one_per_group == Some(true) {
                if c.groups.iter().any(|g| seen.contains(g)) {
                    duplicates += 1;
                    continue;
                }
                seen.extend(c.groups.iter().cloned());
            }
            if ids.len() >= cap as usize {
                continue;
            }
            ids.push(c.image_id.clone());
            let mut reasons = vec![format!("{} stars (minimum {})", c.stars, s)];
            if let Some(v) = f {
                reasons.push(format!("focus {} >= {}", c.focus.unwrap(), v))
            }
            if let Some(v) = e {
                reasons.push(format!("exposure {} >= {}", c.exposure.unwrap(), v))
            }
            picks.push(
                json!({"rank":ids.len(),"image_id":c.image_id,"reasons":reasons,"groups":c.groups}),
            );
        }
        digest.update(serde_json::to_vec(&ids)?);
        let token = hex::encode(digest.finalize());
        Ok((
            json!({"criteria":self,"thresholds":{"min_focus":f,"min_exposure":e,"min_stars":s,"limit":cap},"scanned":total,"first_pass_deferred":deferred,"already_rejected":rejected,"missing_required_measurements":missing,"below_threshold":below,"grouped_out":duplicates,"picks":picks,"preview_token":token,
 "order":"Global stars, then enabled focus and exposure descending, then stable ID ascending.",
 "uncertainty":"Stored quality-v1 scores are estimates. Motion and creative exposure can be intentional. Missing required scores are left for review. Groups use existing similarity analysis only. No ratings or files changed."}),
            ids,
            token,
        ))
    }
}
fn apply(db: &mut Connection, p: Apply) -> Result<Value> {
    let name = p.name.trim();
    ensure!(
        p.confirm && !name.is_empty() && name.len() <= 120 && !name.chars().any(char::is_control),
        "Explicit confirmation and a valid new name required"
    );
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let (_, ids, token) = p.criteria.rank(&tx)?;
    ensure!(
        token == p.preview_token,
        "Stale preview. Preview the same criteria again."
    );
    ensure!(!ids.is_empty(), "No qualifying images");
    let id = format!(
        "shortlist-{}",
        hex::encode(Sha256::digest(serde_json::to_vec(&(&token, name))?))
    );
    let existing = tx
        .query_row(
            "SELECT id FROM projects WHERE name=?1 COLLATE NOCASE OR id=?2 ORDER BY id=?2 LIMIT 1",
            params![name, id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if let Some(old) = existing {
        ensure!(
            old == id
                && tx.query_row(
                    "SELECT name=?2 AND collection_type='manual' FROM projects WHERE id=?1",
                    params![id, name],
                    |r| r.get::<_, bool>(0)
                )?,
            "Name already in use or result renamed"
        );
        let actual = tx
            .prepare(
                "SELECT image_id FROM collection_items WHERE collection_id=?1 ORDER BY position",
            )?
            .query_map([&id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ensure!(ids == actual, "Collection changed. Choose a new name.");
        return Ok(json!({"collection_id":id,"created":false,"image_ids":ids}));
    }
    tx.execute(
        "INSERT INTO projects(id,name,created_at,collection_type) VALUES(?1,?2,?3,'manual')",
        params![id, name, chrono::Utc::now().to_rfc3339()],
    )?;
    for (pos, image) in ids.iter().enumerate() {
        tx.execute(
            "INSERT INTO collection_items(collection_id,image_id,position) VALUES(?1,?2,?3)",
            params![id, image, pos as i64],
        )?;
    }
    tx.commit()?;
    Ok(json!({"collection_id":id,"created":true,"image_ids":ids}))
}
#[tool_router(router=shortlist_router)]
impl CullMcp {
    #[tool(
        description = "Local only. Preview a ranked shortlist from stored catalog measurements. No writes or downloads. Use motion for deliberate blur or rated for stars alone. Review before apply_photo_selection."
    )]
    fn preview_photo_selection(
        &self,
        Parameters(p): Parameters<Criteria>,
    ) -> Result<String, String> {
        let state = self.app_handle.state::<AppState>();
        let db = state.db.conn.lock();
        p.rank(&db)
            .map(|(v, _, _)| v.to_string())
            .map_err(|e| e.to_string())
    }
    #[tool(
        description = "Local only. After explicit user approval, repeat the preview criteria and token to create a new manual collection. Safe retry. Never overwrites collections, ratings or files."
    )]
    fn apply_photo_selection(&self, Parameters(p): Parameters<Apply>) -> Result<String, String> {
        let state = self.app_handle.state::<AppState>();
        let mut db = state.db.conn.lock();
        let result = apply(&mut db, p).map_err(|e| e.to_string())?;
        drop(db);
        let _ = self.app_handle.emit("collections-changed", ());
        Ok(result.to_string())
    }
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::shortlist_router()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn criteria(preset: &str) -> Criteria {
        serde_json::from_value(json!({"scope":"library","preset":preset})).unwrap()
    }
    #[test]
    fn deterministic_selection_and_safe_replay() {
        let d = crate::db_core::db::Database::open(std::path::Path::new(":memory:")).unwrap();
        let mut db = d.conn.lock();
        for id in ["blur", "b", "a", "unknown", "rejected"] {
            db.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at) VALUES(?1,?1,10,10,'jpg',100,'now','now')",[id]).unwrap();
            db.execute(
                "INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES(?1,?1,?1,'now')",
                [id],
            )
            .unwrap();
            db.execute(
                "INSERT INTO selections(image_id,star_rating,decision) VALUES(?1,4,?2)",
                params![
                    id,
                    if id == "rejected" {
                        "reject"
                    } else {
                        "undecided"
                    }
                ],
            )
            .unwrap();
            if id != "unknown" {
                db.execute("INSERT INTO image_quality_metrics VALUES(?1,'quality-v1',?2,0,0.8,0,0,0,0,'now')",params![id,if id=="blur"{3}else{120}]).unwrap();
            }
        }
        let mut c = criteria("balanced");
        let (v, ids, t) = c.rank(&db).unwrap();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(v["missing_required_measurements"], 1);
        assert_eq!(v["already_rejected"], 1);
        assert_eq!(criteria("motion").rank(&db).unwrap().1, ["a", "b", "blur"]);
        assert_eq!(
            criteria("rated").rank(&db).unwrap().1,
            ["a", "b", "blur", "unknown"]
        );
        let request = |confirm| Apply {
            criteria: c.clone(),
            preview_token: t.clone(),
            name: "Motion study 2026".into(),
            confirm,
        };
        assert!(apply(&mut db, request(false)).is_err());
        let result = apply(&mut db, request(true)).unwrap();
        assert_eq!(result["created"], true);
        assert_eq!(apply(&mut db, request(true)).unwrap()["created"], false);
        let mut scoped = c.clone();
        scoped.scope = result["collection_id"].as_str().unwrap().into();
        assert_eq!(scoped.rank(&db).unwrap().1, ids);
        db.execute("UPDATE selections SET star_rating=5 WHERE image_id='b'", [])
            .unwrap();
        assert!(apply(&mut db, request(true)).is_err());
        db.execute("INSERT INTO image_similarity_groups VALUES('g','test',0.9,'fixture','b',2,'now','now')",[]).unwrap();
        db.execute(
            "INSERT INTO image_similarity_group_items VALUES('g','a',0.9,1),('g','b',1,0)",
            [],
        )
        .unwrap();
        c.one_per_group = Some(true);
        assert_eq!(c.rank(&db).unwrap().1, ["b"]);
        c.limit = Some(0);
        assert!(c.rank(&db).is_err());
        assert_eq!(
            db.query_row("SELECT count(*) FROM collection_items", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
}
