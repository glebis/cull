use super::*;
use crate::commands::{
    eyes::{measure_original, Measurement},
    files::resolve_image_original_path_for_db,
};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Burst {
    /// Two to twelve distinct catalog frames in capture order. Ties preserve this order.
    frames: Vec<Frame>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Frame {
    image_id: String,
    /// Optional pair of [x,y] centers, normalized from the upright top left. Manual positions cannot establish eyelid openness.
    points: Option<[[f64; 2]; 2]>,
    /// Optional explicit photographer correction, for this request only.
    blink: Option<Override>,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Override {
    Open,
    Closed,
}

impl Burst {
    fn validate(&self) -> Result<(), ErrorData> {
        let mut ids = std::collections::HashSet::new();
        if !(2..=12).contains(&self.frames.len()) {
            return Err(ErrorData::invalid_params("Provide 2 to 12 frames", None));
        }
        for f in &self.frames {
            let id = &f.image_id;
            if id.is_empty()
                || id.len() > 128
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                || !ids.insert(id)
            {
                return Err(ErrorData::invalid_params(
                    "Expected distinct catalog IDs",
                    None,
                ));
            }
            if let Some(pair) = f.points {
                if pair[0] == pair[1] || !pair.iter().flatten().all(|v| (0.0..=1.0).contains(v)) {
                    return Err(ErrorData::invalid_params(
                        "Provide two distinct normalized eye centers",
                        None,
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
struct Evidence {
    image_id: String,
    manual_points: bool,
    eyes: Option<[Measurement; 2]>,
    status: String,
    score: Option<f64>,
    eligible: bool,
}

fn evidence(frame: Frame, measured: Result<[Measurement; 2], String>) -> Evidence {
    let mut row = Evidence {
        image_id: frame.image_id,
        manual_points: frame.points.is_some(),
        eyes: None,
        status: String::new(),
        score: None,
        eligible: false,
    };
    match measured {
        Err(note) => row.status = note,
        Ok(pair) => {
            let score = (pair[0].sharpness.min(pair[1].sharpness) * 100.).round() / 100.;
            let (status, comparable) = match frame.blink {
                Some(Override::Open) => ("Open · manual", true),
                Some(Override::Closed) => ("Blink · manual", false),
                None if pair.iter().any(|e| e.openness.is_some_and(|r| r < 0.16)) => {
                    ("Possible blink", false)
                }
                None if pair.iter().any(|e| e.openness.is_none()) => ("Blink unknown", false),
                None => ("No blink flagged", true),
            };
            row.status = status.into();
            row.eligible = comparable && score > 0.;
            row.score = Some(score);
            row.eyes = Some(pair);
        }
    }
    row
}

fn rank(mut rows: Vec<Evidence>) -> String {
    rows.sort_by(|a, b| {
        b.eligible
            .cmp(&a.eligible)
            .then_with(|| b.score.unwrap_or(-1.).total_cmp(&a.score.unwrap_or(-1.)))
    });
    let count = rows.iter().filter(|r| r.eligible).count();
    let (suggestion, reason) = if count < 2 {
        (None, "Fewer than two comparable frames")
    } else if rows[0].score.unwrap_or_default() > rows[1].score.unwrap_or_default() * 1.05 {
        (
            Some(&rows[0].image_id),
            "The softer eye scored over 5% higher than the runner-up among comparable frames",
        )
    } else {
        (None, "Too close to call")
    };
    serde_json::json!({"ranked":rows,"comparable":count,"suggestion":suggestion,"reason":reason,
        "method":"Lower of two eye detail scores. Possible blinks (openness below 0.16), unknown blink state and missing or zero detail are excluded. Check expression and focus at 100%."}).to_string()
}

fn compare(db: &crate::db_core::db::Database, burst: Burst) -> String {
    rank(
        burst
            .frames
            .into_iter()
            .map(|frame| {
                let measured = resolve_image_original_path_for_db(db, &frame.image_id)
                    .map_err(|_| "Original unavailable".to_string())
                    .and_then(|path| measure_original(std::path::Path::new(&path), frame.points));
                evidence(frame, measured)
            })
            .collect(),
    )
}

#[tool_router(router = burst_eyes_router)]
impl CullMcp {
    #[tool(
        description = "Local only. Compare 2–12 catalog originals by weaker-eye detail and possible blinks. Optional manual positions and blink corrections are transient. No selections are changed. Returns numeric evidence and an advisory ranking only."
    )]
    async fn inspect_burst_eyes(
        &self,
        Parameters(burst): Parameters<Burst>,
    ) -> Result<String, ErrorData> {
        if !matches!(self.auth, AuthContext::Local) {
            return Err(ErrorData::invalid_request("Local only", None));
        }
        burst.validate()?;
        // Never decode several full-size bursts concurrently.
        static BUSY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let permit = BUSY
            .try_acquire()
            .map_err(|_| ErrorData::internal_error("Inspection busy. Retry later.", None))?;
        let app = self.app_handle.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _permit = permit;
            compare(&app.state::<AppState>().db, burst)
        })
        .await
        .map_err(|_| ErrorData::internal_error("Inspection interrupted", None))
    }
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::burst_eyes_router()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn row(id: &str, sharp: f64, ratio: Option<f64>) -> Evidence {
        let pair = [(0.3, sharp + 10.), (0.7, sharp)].map(|(x, sharpness)| Measurement {
            x,
            y: 0.5,
            sharpness,
            openness: ratio,
        });
        evidence(
            Frame {
                image_id: id.into(),
                points: None,
                blink: None,
            },
            Ok(pair),
        )
    }

    #[test]
    fn registered_once_with_a_strict_input_schema() {
        let shared = CullMcp::compose_tool_router();
        let local = CullMcp::desktop_tools();
        for entry in local.list_all() {
            assert!(!shared.list_all().iter().any(|t| t.name == entry.name));
        }
        let tools = (shared + local).list_all();
        let matches = tools
            .iter()
            .filter(|t| t.name == "inspect_burst_eyes")
            .collect::<Vec<_>>();
        assert_eq!(matches.len(), 1);
        let schema = serde_json::to_value(&matches[0].input_schema).unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(["frames"]));
    }

    #[test]
    fn excludes_uncertain_frames_and_requires_a_clear_margin() {
        let result = |s| {
            serde_json::from_str::<Value>(&rank(vec![
                row("blink", 42., Some(0.15)),
                row("unknown", 40., None),
                row("a", 10., Some(0.16)),
                row("b", s, Some(0.2)),
            ]))
            .unwrap()
        };
        let tied = result(10.);
        assert_eq!(tied["ranked"][0]["image_id"], "a");
        assert_eq!(tied["ranked"][2]["status"], "Possible blink");
        assert_eq!(tied["comparable"], 2);
        assert!(tied["suggestion"].is_null());
        assert!(result(10.5)["suggestion"].is_null());
        assert_eq!(result(10.51)["suggestion"], "b");
    }

    #[test]
    fn rejects_paths_duplicates_invalid_points_and_oversize() {
        let a = json!({"image_id":"a"});
        for b in [
            a.clone(),
            json!({"image_id":"../bad"}),
            json!({"image_id":"b","points":[[0,0],[0,0]]}),
            json!({"image_id":"b","points":[[0,0],[1.2,0]]}),
        ] {
            assert!(serde_json::from_value::<Burst>(json!({"frames":[a,b]}))
                .unwrap()
                .validate()
                .is_err());
        }
        assert!(
            serde_json::from_value::<Burst>(json!({"frames":[a,{"image_id":"b","path":"x"}]}))
                .is_err()
        );
        for n in [0, 1, 13] {
            let frames = (0..n)
                .map(|id| json!({"image_id":id.to_string()}))
                .collect::<Vec<_>>();
            assert!(serde_json::from_value::<Burst>(json!({"frames":frames}))
                .unwrap()
                .validate()
                .is_err());
        }
    }

    #[test]
    fn compares_originals_without_editing_catalog_or_returning_pixels() {
        use crate::db_core::db::Database;
        let db = Database::open(std::path::Path::new(":memory:")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for id in ["a", "b", "blank", "bad", "offline", "manual"] {
            let file = dir.path().join(format!("{id}.png"));
            match id {
                "offline" => {}
                "bad" => std::fs::write(&file, b"invalid").unwrap(),
                "blank" => image::GrayImage::new(240, 160).save(&file).unwrap(),
                _ => image::GrayImage::from_fn(240, 160, |x, _| {
                    image::Luma([if x % 8 < 4 { 255 } else { 0 }])
                })
                .save(&file)
                .unwrap(),
            }
            let c = db.conn.lock();
            c.execute("INSERT INTO images(id,sha256_hash,width,height,format,file_size,created_at,imported_at) VALUES(?1,?1,240,160,'png',100,datetime('now'),datetime('now'))",[id]).unwrap();
            c.execute("INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES(?1,?1,?2,datetime('now'))",rusqlite::params![id,file.to_str().unwrap()]).unwrap();
        }
        let before = db.conn.lock().total_changes();
        let points = json!([[0.3, 0.5], [0.7, 0.5]]);
        let burst: Burst=serde_json::from_value(json!({"frames":[
        {"image_id":"a","points":points,"blink":"open"},{"image_id":"b","points":points,"blink":"open"},
        {"image_id":"blank"},{"image_id":"offline"},{"image_id":"bad"},{"image_id":"manual","points":points}
    ]})).unwrap();
        burst.validate().unwrap();
        let raw = compare(&db, burst);
        assert_eq!(before, db.conn.lock().total_changes());
        for forbidden in [
            "crop",
            "preview\"",
            "path",
            "base64",
            dir.path().to_str().unwrap(),
        ] {
            assert!(!raw.contains(forbidden));
        }
        let response: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(response["comparable"], 2, "{raw}");
        assert!(response["suggestion"].is_null());
        let rows = &response["ranked"];
        assert_eq!(rows[2]["status"], "Blink unknown");
        assert_eq!(rows[4]["status"], "Original unavailable");
        assert!(rows[5]["status"]
            .as_str()
            .unwrap()
            .starts_with("Unsupported"));
        for i in 3..6 {
            assert!(rows[i]["score"].is_null());
        }
    }
}
