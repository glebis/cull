use crate::db_core::db::Database;
use crate::db_core::models::UndoRecord;
use crate::db_core::queries;
use crate::services::ServiceError;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use uuid::Uuid;

/// Marks an idempotent no-op: nothing changed, so no undo record exists.
fn no_op_result() -> ActionResult {
    ActionResult {
        undo_record_id: String::new(),
        label: "No shortlist change".to_string(),
        can_undo: false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoStatus {
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_label: Option<String>,
    pub redo_label: Option<String>,
    pub stack_depth: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UndoManyResult {
    pub requested: u32,
    pub completed: Vec<String>,
    pub failure: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db_core::models::Image;

    fn test_db() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("undo.db")).unwrap();
        db.insert_image(&Image {
            id: "img-1".to_string(),
            sha256_hash: "hash-1".to_string(),
            width: 100,
            height: 100,
            format: "jpg".to_string(),
            file_size: 10,
            created_at: "2026-07-10T12:00:00Z".to_string(),
            imported_at: "2026-07-10T12:00:00Z".to_string(),
            ai_prompt: None,
            raw_metadata: None,
        })
        .unwrap();
        (dir, db)
    }

    #[test]
    fn concurrent_connections_journal_a_continuous_chain() {
        let (dir, db) = test_db();
        let db2 = Database::open(&dir.path().join("undo.db")).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for (db, rating, decision) in [(&db, 2, "accept"), (&db2, 4, "reject")] {
                let barrier = &barrier;
                scope.spawn(move || {
                    let manager = ActionManager::new();
                    barrier.wait();
                    for _ in 0..30 {
                        manager
                            .execute(
                                db,
                                Action::SetRating {
                                    image_id: "img-1".into(),
                                    rating,
                                },
                            )
                            .unwrap();
                        manager
                            .execute(
                                db,
                                Action::SetDecision {
                                    image_id: "img-1".into(),
                                    decision: decision.into(),
                                },
                            )
                            .unwrap();
                    }
                });
            }
        });
        let manager = ActionManager::new();
        let mut records = manager.history(&db, 200);
        assert_eq!(records.len(), 120);
        records.reverse();
        let mut rating = serde_json::json!(0);
        let mut decision = serde_json::json!("undecided");
        for rec in records {
            let before: serde_json::Value = serde_json::from_str(&rec.before_json).unwrap();
            let after: serde_json::Value = serde_json::from_str(&rec.after_json).unwrap();
            if rec.action_type == "set_rating" {
                assert_eq!(before["rating"], rating);
                rating = after["rating"].clone();
            } else {
                assert_eq!(before["decision"], decision);
                decision = after["decision"].clone();
            }
        }
        let current = db.get_selection_for_image("img-1").unwrap().unwrap();
        assert_eq!(serde_json::json!(current.star_rating), rating);
        assert_eq!(serde_json::json!(current.decision), decision);
        // Replay with another manager and connection sees the same cursor.
        for _ in 0..120 {
            assert!(manager.undo(&db2).unwrap().is_some());
        }
        let current = db.get_selection_for_image("img-1").unwrap().unwrap();
        assert_eq!(current.star_rating, Some(0));
        assert_eq!(current.decision, "undecided");
        for _ in 0..120 {
            assert!(manager.redo(&db2).unwrap().is_some());
        }
        let current = db.get_selection_for_image("img-1").unwrap().unwrap();
        assert_eq!(serde_json::json!(current.star_rating), rating);
        assert_eq!(serde_json::json!(current.decision), decision);
    }

    #[test]
    fn failed_assignment_preserves_redo_and_repeated_assignment_truncates() {
        let (_dir, db) = test_db();
        let manager = ActionManager::new();
        for rating in [3, 5] {
            manager
                .execute(
                    &db,
                    Action::SetRating {
                        image_id: "img-1".into(),
                        rating,
                    },
                )
                .unwrap();
        }
        manager.undo(&db).unwrap();
        assert!(manager.status(&db).can_redo);
        assert!(manager
            .execute(
                &db,
                Action::SetDecision {
                    image_id: "img-1".into(),
                    decision: "invalid".into(),
                }
            )
            .is_err());
        assert!(manager.status(&db).can_redo);
        assert_eq!(manager.history(&db, 200).len(), 2);
        manager
            .execute(
                &db,
                Action::SetRating {
                    image_id: "img-1".into(),
                    rating: 3,
                },
            )
            .unwrap();
        assert!(!manager.status(&db).can_redo);
        assert_eq!(manager.history(&db, 200).len(), 2);
    }

    #[test]
    fn curation_depth_limit_and_journal_failure_roll_back() {
        let (_dir, db) = test_db();
        let manager = ActionManager::new();
        for i in 0..201 {
            manager
                .execute(
                    &db,
                    Action::SetRating {
                        image_id: "img-1".into(),
                        rating: (i % 6) as u8,
                    },
                )
                .unwrap();
        }
        assert_eq!(manager.history(&db, 250).len(), 200);
        let before = db.get_selection_for_image("img-1").unwrap().unwrap();
        db.conn
            .lock()
            .execute_batch(
                "CREATE TRIGGER reject_test_journal BEFORE INSERT ON undo_records
             BEGIN SELECT RAISE(ABORT, 'test journal failure'); END;",
            )
            .unwrap();
        assert!(manager
            .execute(
                &db,
                Action::SetRating {
                    image_id: "img-1".into(),
                    rating: 5,
                }
            )
            .is_err());
        assert_eq!(
            db.get_selection_for_image("img-1")
                .unwrap()
                .unwrap()
                .star_rating,
            before.star_rating
        );
        assert_eq!(manager.history(&db, 250).len(), 200);
    }

    #[test]
    fn undo_many_processes_newest_first_and_preserves_redo() {
        let (_dir, db) = test_db();
        let manager = ActionManager::new();
        for rating in [3, 4, 5] {
            manager
                .execute(
                    &db,
                    Action::SetRating {
                        image_id: "img-1".to_string(),
                        rating,
                    },
                )
                .unwrap();
        }

        let result = manager.undo_many(&db, 2).unwrap();

        assert_eq!(result.requested, 2);
        assert_eq!(result.completed, vec!["Set rating to 5", "Set rating to 4"]);
        assert!(result.failure.is_none());
        assert_eq!(
            db.get_selection_for_image("img-1")
                .unwrap()
                .unwrap()
                .star_rating,
            Some(3)
        );
        assert!(manager.status(&db).can_redo);
    }

    #[test]
    fn undo_many_rejects_zero_and_more_than_undoable_depth() {
        let (_dir, db) = test_db();
        let manager = ActionManager::new();
        manager
            .execute(
                &db,
                Action::SetRating {
                    image_id: "img-1".to_string(),
                    rating: 3,
                },
            )
            .unwrap();

        assert!(manager
            .undo_many(&db, 0)
            .unwrap_err()
            .contains("at least 1"));
        assert!(manager.undo_many(&db, 2).unwrap_err().contains("only 1"));
    }

    #[test]
    fn undo_many_reports_partial_failure_and_stops() {
        let (_dir, db) = test_db();
        let manager = ActionManager::new();
        manager
            .execute(
                &db,
                Action::SetRating {
                    image_id: "img-1".to_string(),
                    rating: 3,
                },
            )
            .unwrap();
        manager
            .record_action(
                &db,
                "set_rating",
                "Broken rating".to_string(),
                "not-json".to_string(),
                "not-json".to_string(),
                "img-1".to_string(),
                false,
            )
            .unwrap();

        let result = manager.undo_many(&db, 2).unwrap();

        assert!(result.completed.is_empty());
        assert!(result
            .failure
            .as_deref()
            .unwrap()
            .contains("Invalid undo state JSON"));
        assert_eq!(
            db.get_selection_for_image("img-1")
                .unwrap()
                .unwrap()
                .star_rating,
            Some(3)
        );
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub undo_record_id: String,
    pub label: String,
    pub can_undo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    SetRating {
        image_id: String,
        rating: u8,
    },
    SetDecision {
        image_id: String,
        decision: String,
    },
    /// Grouped Selection Mode shortlist membership change. Validation,
    /// mutation and the undo record happen in one transaction; a no-op
    /// (nothing effectively added/removed) writes no undo record. Actor
    /// provenance is logged by the service layer through session_events.
    ShortlistAdd {
        selection_id: String,
        image_ids: Vec<String>,
    },
    ShortlistRemove {
        selection_id: String,
        image_ids: Vec<String>,
    },
}

/// Undo/redo replay semantics stored inside the before/after JSON of
/// shortlist undo records: each state captures the full ordered membership.
/// Replay derives the membership delta from both states, preserving intervening
/// edits to other members and dropping deleted images from the delta.
fn shortlist_state_json(selection_id: &str, membership: &[String]) -> String {
    serde_json::json!({
        "selection_id": selection_id,
        "membership": membership,
    })
    .to_string()
}

fn dedupe_preserving_order(image_ids: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    image_ids
        .iter()
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect()
}

pub struct ActionManager {
    pub(super) operation: Mutex<()>,
    max_depth: usize,
}

// The cursor is the first undone sequence, or NULL at the top. Always
// read it from SQLite, including after a restart or another manager's write.
pub(super) fn position(conn: &Connection) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT next_redo FROM undo_position WHERE singleton=1",
        [],
        |row| row.get(0),
    )
    .map_err(|e| e.to_string())
}

pub(super) fn move_to(conn: &Connection, next: Option<i64>) -> Result<(), String> {
    if conn
        .execute(
            "UPDATE undo_position SET next_redo=?1 WHERE singleton=1",
            [next],
        )
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("Missing undo position".into());
    }
    Ok(())
}

pub(super) fn truncate_redo(conn: &Connection) -> Result<(), String> {
    if let Some(seq) = position(conn)? {
        move_to(conn, None)?;
        conn.execute("DELETE FROM undo_records WHERE seq >= ?1", [seq])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn is_curation(record: &UndoRecord) -> bool {
    matches!(record.action_type.as_str(), "set_rating" | "set_decision")
}

fn replay_curation_conn(conn: &Connection, record: &UndoRecord, redo: bool) -> Result<(), String> {
    let json = if redo {
        &record.after_json
    } else {
        &record.before_json
    };
    let val: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| format!("Invalid undo state JSON: {}", error))?;
    let image_id = val["image_id"].as_str().ok_or("Missing image_id")?;
    match record.action_type.as_str() {
        "set_rating" => {
            let rating = val["rating"].as_u64().ok_or("Missing rating")?;
            if rating > 5 {
                return Err("Invalid undo rating".into());
            }
            conn.execute(
                "INSERT INTO selections (image_id, project_id, star_rating, decision)
                 VALUES (?1, '__global__', ?2, 'undecided')
                 ON CONFLICT(image_id, project_id)
                 DO UPDATE SET star_rating = ?2, decision = COALESCE(decision, 'undecided')",
                rusqlite::params![image_id, rating as u8],
            )
            .map_err(|e| e.to_string())?;
        }
        "set_decision" => {
            let decision = val["decision"].as_str().ok_or("Missing decision")?;
            conn.execute(
                "INSERT INTO selections (image_id, project_id, decision)
                 VALUES (?1, '__global__', ?2)
                 ON CONFLICT(image_id, project_id)
                 DO UPDATE SET decision = ?2",
                rusqlite::params![image_id, decision],
            )
            .map_err(|e| e.to_string())?;
        }
        _ => return Err("Not a curation action".to_string()),
    }
    Ok(())
}

impl ActionManager {
    pub fn new() -> Self {
        Self {
            operation: Mutex::new(()),
            max_depth: 200,
        }
    }

    pub fn execute(&self, db: &Database, action: Action) -> Result<ActionResult, String> {
        match &action {
            Action::ShortlistAdd { .. } | Action::ShortlistRemove { .. } => {
                return self.execute_shortlist_transactional(db, action, |_, _| Ok(()));
            }
            Action::SetRating { .. } | Action::SetDecision { .. } => {}
        }
        self.execute_curation(db, action)
            .map_err(|error| error.to_string())
    }

    /// The SQLite writer lock is acquired before reading before-state or cursor,
    /// including when another process has its own Database and ActionManager.
    pub(crate) fn execute_curation(
        &self,
        db: &Database,
        action: Action,
    ) -> Result<ActionResult, ServiceError> {
        self.execute_curation_with_source(db, action, None)
    }

    pub(crate) fn execute_curation_with_source(
        &self,
        db: &Database,
        action: Action,
        source: Option<&str>,
    ) -> Result<ActionResult, ServiceError> {
        let _operation = self.operation.lock().unwrap();
        let mut conn = db.conn.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (action_type, label, before_json, after_json, affected_ids) = match &action {
            Action::SetRating { image_id, rating } => {
                if !tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM images WHERE id = ?1)",
                    [image_id],
                    |row| row.get::<_, bool>(0),
                )? {
                    return Err(ServiceError::NotFound(format!("Image '{}'", image_id)));
                }
                let before_rating = tx.query_row(
                    "SELECT star_rating FROM selections WHERE image_id = ?1 AND project_id = '__global__'",
                    [image_id],
                    |row| row.get::<_, Option<u8>>(0),
                ).optional()?.flatten().unwrap_or(0);
                (
                    "set_rating",
                    format!("Set rating to {}", rating),
                    serde_json::json!({"image_id": image_id, "rating": before_rating}).to_string(),
                    serde_json::json!({"image_id": image_id, "rating": rating}).to_string(),
                    image_id.clone(),
                )
            }
            Action::SetDecision { image_id, decision } => {
                let before_decision = tx.query_row(
                    "SELECT decision FROM selections WHERE image_id = ?1 AND project_id = '__global__'",
                    [image_id],
                    |row| row.get::<_, Option<String>>(0),
                ).optional()?.flatten().unwrap_or_else(|| "undecided".to_string());
                (
                    "set_decision",
                    format!("Set decision to {}", decision),
                    serde_json::json!({"image_id": image_id, "decision": before_decision})
                        .to_string(),
                    serde_json::json!({"image_id": image_id, "decision": decision}).to_string(),
                    image_id.clone(),
                )
            }
            _ => {
                return Err(ServiceError::InvalidInput(
                    "Not a curation action".to_string(),
                ))
            }
        };

        // Preserve the existing GUI policy: repeated assignments still record
        // an action and discard the redo branch. The external tools now agree.
        // Clear redo branch if cursor is pointing to an undone record
        truncate_redo(&tx).map_err(ServiceError::Engine)?;

        // Perform the actual mutation
        match &action {
            Action::SetRating { image_id, rating } => {
                tx.execute(
                    "INSERT INTO selections (image_id, project_id, star_rating, decision)
                     VALUES (?1, '__global__', ?2, 'undecided')
                     ON CONFLICT(image_id, project_id)
                     DO UPDATE SET star_rating = ?2, decision = COALESCE(decision, 'undecided')",
                    rusqlite::params![image_id, rating],
                )?;
            }
            Action::SetDecision { image_id, decision } => {
                tx.execute(
                    "INSERT INTO selections (image_id, project_id, decision)
                     VALUES (?1, '__global__', ?2)
                     ON CONFLICT(image_id, project_id)
                     DO UPDATE SET decision = ?2",
                    rusqlite::params![image_id, decision],
                )?;
            }
            // Dispatched by execute_shortlist before this match runs.
            Action::ShortlistAdd { .. } | Action::ShortlistRemove { .. } => {
                unreachable!("shortlist actions are handled by execute_shortlist")
            }
        }

        // Insert undo record
        let record_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO undo_records (id, action_type, label, before_json, after_json, affected_image_ids, has_file_backup, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            rusqlite::params![record_id, action_type, label, before_json, after_json, affected_ids, now],
        )
        ?;

        // External tool provenance is local-only and part of the same commit.
        // GUI callers retain their existing session-context event behavior.
        if let Some(source) = source {
            let (event_type, mut payload) = match &action {
                Action::SetRating { image_id, rating } => (
                    "rating_set",
                    serde_json::json!({"image_id": image_id, "rating": rating}),
                ),
                Action::SetDecision { image_id, decision } => (
                    "decision_set",
                    serde_json::json!({"image_id": image_id, "decision": decision}),
                ),
                _ => unreachable!("not a curation action"),
            };
            payload["undo_record_id"] = serde_json::json!(record_id);
            crate::db_core::activity::log_session_event_conn(
                &tx,
                &crate::db_core::models::NewSessionEvent {
                    session_id: None,
                    event_type: event_type.to_string(),
                    actor_type: "agent".to_string(),
                    actor_id: Some(source.to_string()),
                    subject_type: Some("image".to_string()),
                    subject_id: Some(affected_ids.clone()),
                    payload_json: payload.to_string(),
                },
            )?;
        }

        tx.execute(
            "DELETE FROM undo_records WHERE seq NOT IN (
                SELECT seq FROM undo_records ORDER BY seq DESC LIMIT ?1
            )",
            [self.max_depth as i64],
        )?;
        tx.commit()?;

        Ok(ActionResult {
            undo_record_id: record_id,
            label: label.clone(),
            can_undo: true,
        })
    }

    /// Grouped shortlist mutation: validation, membership change and undo
    /// record all happen inside one savepoint so a failed group leaves zero
    /// writes and zero history, and a committed change always has history.
    /// Idempotent no-ops change nothing and write no record (and preserve the
    /// redo branch).
    /// Transaction-aware grouped shortlist mutation. Validation, membership
    /// change, the undo record insert and the `extra` callback all run inside
    /// one transaction: if `extra` fails (e.g. the caller cannot record the
    /// proposal consumption), the membership change and undo record roll back
    /// with it, so a committed change always has history and vice versa.
    /// Cursor bookkeeping happens only after a successful commit. Idempotent
    /// no-ops still run `extra` (a reviewed proposal may be consumed with no
    /// membership change) but write no undo record.
    /// Only shortlist actions are supported here; other actions error.
    pub fn execute_shortlist_transactional(
        &self,
        db: &Database,
        action: Action,
        extra: impl FnOnce(&Connection, usize) -> Result<(), String>,
    ) -> Result<ActionResult, String> {
        let (selection_id, requested, add) = match &action {
            Action::ShortlistAdd {
                selection_id,
                image_ids,
            } => (selection_id.clone(), image_ids.clone(), true),
            Action::ShortlistRemove {
                selection_id,
                image_ids,
            } => (selection_id.clone(), image_ids.clone(), false),
            _ => return Err("Only shortlist actions support transactional execution".to_string()),
        };
        if requested.is_empty() {
            return Err("No images provided for the shortlist change".to_string());
        }
        let requested = dedupe_preserving_order(&requested);

        let _operation = self.operation.lock().unwrap();
        let mut conn = db.conn.lock();
        let tx = conn.savepoint().map_err(|e| e.to_string())?;

        // Lifecycle guard: membership may only change while active.
        let status: Option<String> = tx
            .query_row(
                "SELECT status FROM selection_runs WHERE id = ?1",
                rusqlite::params![selection_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match status.as_deref() {
            None => return Err(format!("Selection run '{selection_id}' was not found",)),
            Some("active") => {}
            Some(other) => {
                return Err(format!(
                    "Selection run is {other}; reopen or restore it before changing its shortlist"
                ))
            }
        }

        let (action_type, label, before_json, after_json, affected, changed_count) = if add {
            // Validate the whole group against the captured source before
            // writing anything.
            let in_source =
                queries::selection_runs::filter_ids_in_source_conn(&tx, &selection_id, &requested)
                    .map_err(|e| e.to_string())?;
            let outside: Vec<String> = requested
                .iter()
                .filter(|id| !in_source.contains(id))
                .cloned()
                .collect();
            if !outside.is_empty() {
                return Err(format!(
                    "Cannot add images outside the captured selection source: {}",
                    outside.join(", ")
                ));
            }
            let before_order =
                queries::selection_runs::shortlist_ordered_ids_conn(&tx, &selection_id)
                    .map_err(|e| e.to_string())?;
            let current = queries::selection_runs::filter_ids_in_membership_conn(
                &tx,
                &selection_id,
                &requested,
            )
            .map_err(|e| e.to_string())?;
            let new_ids: Vec<String> = requested
                .iter()
                .filter(|id| !current.contains(id))
                .cloned()
                .collect();
            if new_ids.is_empty() {
                // Idempotent no-op: still give the caller its transactional
                // hook (a reviewed proposal may be consumed) with no undo
                // record and no redo-branch disturbance.
                extra(&tx, 0)?;
                tx.commit().map_err(|e| e.to_string())?;
                return Ok(no_op_result());
            }
            queries::selection_runs::shortlist_append_conn(&tx, &selection_id, &new_ids)
                .map_err(|e| e.to_string())?;
            let after_order =
                queries::selection_runs::shortlist_ordered_ids_conn(&tx, &selection_id)
                    .map_err(|e| e.to_string())?;
            (
                "shortlist_add",
                format!("Add {} to shortlist", new_ids.len()),
                shortlist_state_json(&selection_id, &before_order),
                shortlist_state_json(&selection_id, &after_order),
                new_ids.join(","),
                new_ids.len(),
            )
        } else {
            let before_order =
                queries::selection_runs::shortlist_ordered_ids_conn(&tx, &selection_id)
                    .map_err(|e| e.to_string())?;
            let removable = queries::selection_runs::filter_ids_in_membership_conn(
                &tx,
                &selection_id,
                &requested,
            )
            .map_err(|e| e.to_string())?;
            if removable.is_empty() {
                extra(&tx, 0)?;
                tx.commit().map_err(|e| e.to_string())?;
                return Ok(no_op_result());
            }
            queries::selection_runs::shortlist_delete_conn(&tx, &selection_id, &removable)
                .map_err(|e| e.to_string())?;
            let after_order =
                queries::selection_runs::shortlist_ordered_ids_conn(&tx, &selection_id)
                    .map_err(|e| e.to_string())?;
            (
                "shortlist_remove",
                format!("Remove {} from shortlist", removable.len()),
                shortlist_state_json(&selection_id, &before_order),
                shortlist_state_json(&selection_id, &after_order),
                removable.join(","),
                removable.len(),
            )
        };

        // Clear redo branch only now that we know the group is effective.
        truncate_redo(&tx)?;

        let record_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO undo_records (id, action_type, label, before_json, after_json, affected_image_ids, has_file_backup, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
            rusqlite::params![record_id, action_type, label, before_json, after_json, affected, now],
        )
        .map_err(|e| e.to_string())?;

        // Caller-completion hook (e.g. consuming a reviewed proposal) runs
        // inside the same transaction: a failure here rolls back the
        // membership change and the undo record together.
        extra(&tx, changed_count)?;

        tx.commit().map_err(|e| e.to_string())?;

        drop(conn);
        let _ = db.prune_oldest_undo_records(self.max_depth);

        Ok(ActionResult {
            undo_record_id: record_id,
            label,
            can_undo: true,
        })
    }

    pub fn undo(&self, db: &Database) -> Result<Option<String>, String> {
        Ok(self.undo_record(db)?.map(|record| record.label))
    }

    /// Like `undo`, but returns the full undone record so callers can react
    /// (for example emitting `selection-run:updated` for shortlist actions).
    pub fn undo_record(&self, db: &Database) -> Result<Option<UndoRecord>, String> {
        let _operation = self.operation.lock().unwrap();

        let mut conn = db.conn.lock();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let cursor = position(&tx)?;
        let target_seq: Option<i64> = tx
            .query_row(
                "SELECT MAX(seq) FROM undo_records WHERE ?1 IS NULL OR seq < ?1",
                [cursor],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        let Some(target_seq) = target_seq else {
            return Ok(None);
        };
        let Some(record) =
            Database::get_undo_record_by_seq_conn(&tx, target_seq).map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        if is_curation(&record) {
            replay_curation_conn(&tx, &record, false)?;
            move_to(&tx, Some(target_seq))?;
            tx.commit().map_err(|e| e.to_string())?;
        } else {
            // Filesystem-backed and shortlist replay retain their existing policy.
            drop(tx);
            drop(conn);
            self.replay(db, &record, cursor, Some(target_seq), false)?;
        }
        Ok(Some(record))
    }

    pub fn undoable_count(&self, db: &Database) -> Result<u32, String> {
        let _operation = self.operation.lock().unwrap();
        let cursor = position(&db.conn.lock())?;
        let conn = db.conn.lock();
        let count: i64 = match cursor {
            None => conn.query_row("SELECT COUNT(*) FROM undo_records", [], |row| row.get(0)),
            Some(seq) => conn.query_row(
                "SELECT COUNT(*) FROM undo_records WHERE seq < ?1",
                rusqlite::params![seq],
                |row| row.get(0),
            ),
        }
        .map_err(|error| error.to_string())?;
        u32::try_from(count).map_err(|_| "Undo history is too large".to_string())
    }

    pub fn undo_many(&self, db: &Database, count: u32) -> Result<UndoManyResult, String> {
        if count == 0 {
            return Err("Undo count must be at least 1".to_string());
        }
        let available = self.undoable_count(db)?;
        if count > available {
            return Err(format!(
                "Cannot undo {count} actions; only {available} currently undoable"
            ));
        }

        let mut completed = Vec::with_capacity(count as usize);
        let mut failure = None;
        for _ in 0..count {
            match self.undo(db) {
                Ok(Some(label)) => completed.push(label),
                Ok(None) => {
                    failure = Some("Undo history ended unexpectedly".to_string());
                    break;
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }

        Ok(UndoManyResult {
            requested: count,
            completed,
            failure,
        })
    }

    pub fn redo(&self, db: &Database) -> Result<Option<String>, String> {
        Ok(self.redo_record(db)?.map(|record| record.label))
    }

    /// Like `redo`, but returns the full redone record for event emission.
    pub fn redo_record(&self, db: &Database) -> Result<Option<UndoRecord>, String> {
        let _operation = self.operation.lock().unwrap();

        let mut conn = db.conn.lock();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let cursor = position(&tx)?;
        let Some(cur_seq) = cursor else {
            return Ok(None);
        };
        let Some(record) =
            Database::get_undo_record_by_seq_conn(&tx, cur_seq).map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let next_seq: Option<i64> = tx
            .query_row(
                "SELECT MIN(seq) FROM undo_records WHERE seq > ?1",
                [cur_seq],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if is_curation(&record) {
            replay_curation_conn(&tx, &record, true)?;
            move_to(&tx, next_seq)?;
            tx.commit().map_err(|e| e.to_string())?;
        } else {
            drop(tx);
            drop(conn);
            self.replay(db, &record, cursor, next_seq, true)?;
        }
        Ok(Some(record))
    }

    fn replay(
        &self,
        db: &Database,
        record: &UndoRecord,
        cursor: Option<i64>,
        next: Option<i64>,
        redo: bool,
    ) -> Result<(), String> {
        if record.action_type == "locate_folder" {
            return super::folder_recovery::replay(db, record, cursor, next, redo);
        }
        let (target, expected) = if redo {
            (&record.after_json, &record.before_json)
        } else {
            (&record.before_json, &record.after_json)
        };
        self.apply_state(db, &record.action_type, target, expected)?;
        move_to(&db.conn.lock(), next)
    }

    pub(super) fn depth_limit(&self) -> usize {
        self.max_depth
    }

    pub fn status(&self, db: &Database) -> UndoStatus {
        let _operation = self.operation.lock().unwrap();
        let cursor = position(&db.conn.lock()).unwrap_or(None);
        let total = db.count_undo_records().unwrap_or(0);
        let max_seq = db.get_max_undo_seq().ok().flatten();

        let (can_undo, undo_label) = match cursor {
            None => {
                // At top — can undo if there are records
                if let Some(ms) = max_seq {
                    let label = db
                        .get_undo_record_by_seq(ms)
                        .ok()
                        .flatten()
                        .map(|r| r.label);
                    (true, label)
                } else {
                    (false, None)
                }
            }
            Some(cur) => {
                // Can undo if there's a record below cursor
                let conn = db.conn.lock();
                let below: Option<i64> = conn
                    .query_row(
                        "SELECT MAX(seq) FROM undo_records WHERE seq < ?1",
                        rusqlite::params![cur],
                        |row| row.get(0),
                    )
                    .unwrap_or(None);
                drop(conn);
                if let Some(bs) = below {
                    let label = db
                        .get_undo_record_by_seq(bs)
                        .ok()
                        .flatten()
                        .map(|r| r.label);
                    (true, label)
                } else {
                    (false, None)
                }
            }
        };

        let (can_redo, redo_label) = match cursor {
            None => (false, None),
            Some(cur) => {
                let label = db
                    .get_undo_record_by_seq(cur)
                    .ok()
                    .flatten()
                    .map(|r| r.label);
                (true, label)
            }
        };

        UndoStatus {
            can_undo,
            can_redo,
            undo_label,
            redo_label,
            stack_depth: total,
        }
    }

    pub fn record_action(
        &self,
        db: &Database,
        action_type: &str,
        label: String,
        before_json: String,
        after_json: String,
        affected_ids: String,
        has_file_backup: bool,
    ) -> Result<ActionResult, String> {
        let _operation = self.operation.lock().unwrap();
        let mut conn = db.conn.lock();
        let tx = conn.savepoint().map_err(|e| e.to_string())?;

        truncate_redo(&tx)?;

        let record_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let backup_flag: i32 = if has_file_backup { 1 } else { 0 };
        tx.execute(
            "INSERT INTO undo_records (id, action_type, label, before_json, after_json, affected_image_ids, has_file_backup, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![record_id, action_type, label, before_json, after_json, affected_ids, backup_flag, now],
        )
        .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;

        drop(conn);

        let _ = db.prune_oldest_undo_records(self.max_depth);

        Ok(ActionResult {
            undo_record_id: record_id,
            label: label.clone(),
            can_undo: true,
        })
    }

    pub fn history(&self, db: &Database, limit: u32) -> Vec<UndoRecord> {
        db.list_undo_records(limit).unwrap_or_default()
    }

    fn apply_state(
        &self,
        db: &Database,
        action_type: &str,
        state_json: &str,
        expected_json: &str,
    ) -> Result<(), String> {
        if action_type == "trash_image" {
            if let Ok(state) =
                serde_json::from_str::<crate::services::trash::TrashActionState>(state_json)
            {
                let record = crate::services::trash::TrashRecord {
                    original_path: state.original_path.clone(),
                    trashed_path: state.trashed_path,
                };
                let original_path = state.original_path.to_string_lossy();
                if state.trashed {
                    crate::services::trash::retrash_exact(&record)?;
                    db.mark_file_missing(&original_path)
                        .map_err(|error| error.to_string())?;
                } else {
                    crate::services::trash::restore_from_trash(&record)?;
                    db.restore_file(&original_path)
                        .map_err(|error| error.to_string())?;
                }
                return Ok(());
            }
        }
        let val: serde_json::Value = serde_json::from_str(state_json)
            .map_err(|e| format!("Invalid undo state JSON: {}", e))?;
        match action_type {
            "trash_image" => {
                let path = val
                    .get("original_path")
                    .and_then(|value| value.as_str())
                    .or_else(|| val.get("path").and_then(|value| value.as_str()))
                    .ok_or("Missing original path")?;
                let trashed = val
                    .get("trashed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if trashed {
                    // Redo: re-trash the file
                    #[cfg(target_os = "macos")]
                    {
                        std::process::Command::new("osascript")
                            .args([
                                "-e",
                                &format!(
                                    "tell application \"Finder\" to delete POSIX file \"{}\"",
                                    path.replace('"', "\\\"")
                                ),
                            ])
                            .output()
                            .map_err(|e| format!("Failed to re-trash: {}", e))?;
                    }
                    Ok(())
                } else {
                    // Undo: restore from Trash to original path
                    let file_path = std::path::Path::new(path);
                    let filename = file_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .ok_or("Invalid filename in path")?;
                    let trash_path = dirs::home_dir()
                        .ok_or("Cannot find home directory")?
                        .join(".Trash")
                        .join(filename);
                    if trash_path.exists() {
                        std::fs::rename(&trash_path, path)
                            .map_err(|e| format!("Failed to restore from Trash: {}", e))?;
                    } else {
                        return Err(format!("File not found in Trash: {}", filename));
                    }
                    Ok(())
                }
            }
            "shortlist_add" | "shortlist_remove" => {
                let selection_id = val["selection_id"].as_str().ok_or("Missing selection_id")?;
                let membership: Vec<String> = val["membership"]
                    .as_array()
                    .ok_or("Missing membership")?
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                let expected: serde_json::Value =
                    serde_json::from_str(expected_json).map_err(|e| e.to_string())?;
                let expected_membership: Vec<String> =
                    serde_json::from_value(expected["membership"].clone())
                        .map_err(|e| e.to_string())?;
                db.shortlist_restore(selection_id, &expected_membership, &membership)
                    .map_err(|e| e.to_string())
            }
            _ => Err(format!("Unknown action type for undo: {}", action_type)),
        }
    }
}
