use serde_json::Value;

use crate::services::curation::{self as curation_service, SetRatingParams};

use super::HeadlessContext;

pub fn set_rating(ctx: &HeadlessContext, params: Value) -> Result<Value, String> {
    let parsed: SetRatingParams =
        serde_json::from_value(params).map_err(|e| format!("Invalid set_rating params: {}", e))?;
    let result = curation_service::set_rating_in_database_with_source(&ctx.db, &parsed, "cli")
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "status": "ok",
        "image_id": result.image_id(),
        "rating": result.rating(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db_core::db::Database;
    use tempfile::tempdir;

    fn context() -> (HeadlessContext, tempfile::TempDir) {
        let tmp = tempdir().unwrap();
        let db = Database::open(&tmp.path().join("cull.db")).unwrap();
        let ctx = HeadlessContext {
            db,
            app_data_dir: tmp.path().to_path_buf(),
        };
        (ctx, tmp)
    }

    fn insert_image(db: &Database, id: &str) {
        db.conn.lock().execute(
            "INSERT INTO images (id, sha256_hash, width, height, format, file_size, created_at, imported_at)
             VALUES (?1, ?2, 100, 100, 'png', 1000, '2026-01-01', '2026-01-01')",
            rusqlite::params![id, format!("hash-{id}")],
        ).unwrap();
    }

    #[test]
    fn set_rating_updates_the_global_selection() {
        let (ctx, _tmp) = context();
        insert_image(&ctx.db, "img1");

        let result =
            set_rating(&ctx, serde_json::json!({ "image_id": "img1", "rating": 4 })).unwrap();

        assert_eq!(result["image_id"], "img1");
        assert_eq!(result["rating"], 4);
        assert_eq!(
            ctx.db
                .get_selection_for_image("img1")
                .unwrap()
                .unwrap()
                .star_rating,
            Some(4)
        );
    }

    #[test]
    fn cli_rating_and_gui_decision_share_history_and_cursor() {
        use crate::services::undo::{Action, ActionManager};
        let (ctx, tmp) = context();
        insert_image(&ctx.db, "img1");
        set_rating(
            &ctx,
            serde_json::json!({ "image_id": " img1 ", "rating": 4 }),
        )
        .unwrap();
        let gui_db = Database::open(&tmp.path().join("cull.db")).unwrap();
        let manager = ActionManager::new();
        manager
            .execute(
                &gui_db,
                Action::SetDecision {
                    image_id: "img1".into(),
                    decision: "accept".into(),
                },
            )
            .unwrap();
        let history = manager.history(&gui_db, 10);
        assert_eq!(history.len(), 2);
        let event: (String, String, String, String) = ctx
            .db
            .conn
            .lock()
            .query_row(
                "SELECT event_type, actor_type, actor_id, payload_json FROM session_events",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            (&event.0[..], &event.1[..], &event.2[..]),
            ("rating_set", "agent", "cli")
        );
        let payload: serde_json::Value = serde_json::from_str(&event.3).unwrap();
        assert_eq!(payload["undo_record_id"], history[1].id);
        manager.undo(&gui_db).unwrap();
        manager.undo(&gui_db).unwrap();
        let current = ctx.db.get_selection_for_image("img1").unwrap().unwrap();
        assert_eq!(current.star_rating, Some(0));
        assert_eq!(current.decision, "undecided");
        manager.redo(&gui_db).unwrap();
        manager.redo(&gui_db).unwrap();
        let current = ctx.db.get_selection_for_image("img1").unwrap().unwrap();
        assert_eq!(current.star_rating, Some(4));
        assert_eq!(current.decision, "accept");
    }

    #[test]
    fn set_rating_reports_the_canonical_image_id() {
        let (ctx, _tmp) = context();
        insert_image(&ctx.db, "img1");

        let result = set_rating(
            &ctx,
            serde_json::json!({ "image_id": " img1 ", "rating": 3 }),
        )
        .unwrap();

        assert_eq!(result["image_id"], "img1");
        assert_eq!(
            ctx.db
                .get_selection_for_image("img1")
                .unwrap()
                .unwrap()
                .star_rating,
            Some(3)
        );
    }

    #[test]
    fn set_rating_rejects_missing_image() {
        let (ctx, _tmp) = context();
        let error = set_rating(
            &ctx,
            serde_json::json!({ "image_id": "missing", "rating": 5 }),
        )
        .unwrap_err();
        assert!(error.contains("Image 'missing'"), "{error}");
    }

    #[test]
    fn set_rating_rejects_invalid_input_without_writes() {
        let (ctx, _tmp) = context();
        insert_image(&ctx.db, "img1");

        assert!(
            set_rating(&ctx, serde_json::json!({ "image_id": "img1", "rating": 6 }),)
                .unwrap_err()
                .contains("between 0 and 5")
        );
        assert!(
            set_rating(&ctx, serde_json::json!({ "image_id": "", "rating": 3 }),)
                .unwrap_err()
                .contains("valid image ID")
        );
        assert!(ctx.db.get_selection_for_image("img1").unwrap().is_none());
        assert_eq!(ctx.db.count_undo_records().unwrap(), 0);
    }
}
