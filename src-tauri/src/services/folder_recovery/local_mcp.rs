//! Only the local socket can issue recovery requests. One ephemeral plan per connection.
use super::*;
use crate::mcp::auth::AuthContext;
use rmcp::{
    model::{CallToolRequestParams, CallToolResponse, CallToolResult, Tool},
    ErrorData,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

const LIST: &str = "recovery_folders";
const PREVIEW: &str = "preview_folder_recovery";
const APPLY: &str = "apply_folder_recovery";
const UNDO: &str = "undo_folder_recovery";
pub(crate) fn handles(name: &str) -> bool {
    matches!(name, LIST | PREVIEW | APPLY | UNDO)
}

pub(crate) fn tools(auth: &AuthContext) -> Vec<Tool> {
    if !matches!(auth, AuthContext::Local) {
        return vec![];
    }
    let tool = |name: &'static str, desc: &'static str, props: Value, required: Value| {
        Tool::new(name,desc,json!({"type":"object","properties":props,"required":required,"additionalProperties":false}).as_object().unwrap().clone())
    };
    let s = json!({"type":"string"});
    vec![
        tool(LIST,"List catalog source IDs and relative folders. Only remembered folders are destinations. Empty string means root.",json!({}),json!([])),
        tool(PREVIEW,"Dry run. Supply source IDs from recovery_folders and relative folders. Reports file IDs. A new preview replaces the previous plan.",json!({"from":s,"folder":s,"to":s,"destination":s}),json!(["from","folder","to","destination"])),
        tool(APPLY,"After explicit confirmation, reconnect verified catalog links only. Single use within five minutes on this connection.",json!({"plan":s,"confirm":{"type":"boolean","const":true}}),json!(["plan","confirm"])),
        tool(UNDO,"After explicit confirmation undo only the matching latest recovery record. Never undo intervening actions.",json!({"record_id":s,"confirm":{"type":"boolean","const":true}}),json!(["record_id","confirm"]))
    ]
}

struct Pending {
    id: String,
    request: Request,
    token: String,
    created: Instant,
}
#[derive(Clone, Default)]
pub(crate) struct Session(Arc<parking_lot::Mutex<Option<Pending>>>);
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoverySession")
    }
}

fn enumerate(db: &Database) -> Result<Value, String> {
    let c = db.conn.lock();
    let mut stmt = c
        .prepare(
            "SELECT s.id,s.display_name,s.source_kind,s.offline_at IS NULL,r.relative_path
        FROM referenced_sources s LEFT JOIN referenced_files r ON s.id=r.source_id
        WHERE s.source_kind='folder' OR r.image_file_id IS NOT NULL ORDER BY s.id",
        )
        .map_err(err)?;
    let mut sources = std::collections::BTreeMap::new();
    let mut rows = stmt.query([]).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let id: String = row.get(0).map_err(err)?;
        let name: String = row.get(1).map_err(err)?;
        let kind: String = row.get(2).map_err(err)?;
        let online: bool = row.get(3).map_err(err)?;
        let (_, paths) = sources.entry(id).or_insert((
            json!({"name":name,"can_receive":online&&kind=="folder","online":online}),
            BTreeSet::from([String::new()]),
        ));
        if let Some(rel) = row.get::<_, Option<String>>(4).map_err(err)? {
            relative(&rel)?;
            for (i, _) in rel.match_indices('/') {
                paths.insert(rel[..i].to_owned());
            }
        }
    }
    Ok(
        json!({"sources":sources.into_iter().map(|(id,(mut s,folders))|{s["source_id"]=json!(id);s["folders"]=json!(folders);s}).collect::<Vec<_>>()}),
    )
}

fn authorized_plan(db: &Database, q: &Request) -> Result<Plan, String> {
    // Auto-discovered disks alone do not authorize probing a destination.
    let cat = catalog(&db.conn.lock(), q)?;
    if cat.to.kind != "folder" || cat.to.offline.is_some() || cat.files.is_empty() {
        return Err(STALE.into());
    }
    // Use this same authorized snapshot during hashing. Commit re-reads it.
    plan_for_catalog(db, q, cat)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    plan: String,
    confirm: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UndoArgs {
    record_id: String,
    confirm: bool,
}

// Keep post-commit work on the same worker as the transaction. Dropping
// the async waiter on disconnect must not suppress a committed refresh.
pub(crate) async fn dispatch(
    request: CallToolRequestParams,
    execute: impl FnOnce(CallToolRequestParams) -> Result<CallToolResponse, ErrorData> + Send + 'static,
    notify: impl FnOnce() -> Result<(), ()> + Send + 'static,
) -> Result<CallToolResponse, ErrorData> {
    tauri::async_runtime::spawn_blocking(move || {
        let mutation = matches!(request.name.as_ref(), APPLY | UNDO);
        let response = execute(request)?;
        if mutation && notify().is_err() {
            crate::safe_eprintln!(
                "Recovery committed but the desktop refresh event could not be delivered"
            );
        }
        Ok(response)
    })
    .await
    .map_err(|_| ErrorData::internal_error("Recovery task failed", None))?
}

impl Session {
    pub(crate) fn call(
        &self,
        auth: &AuthContext,
        db: &Database,
        manager: &ActionManager,
        req: CallToolRequestParams,
    ) -> Result<CallToolResponse, ErrorData> {
        if !matches!(auth, AuthContext::Local) {
            return Err(ErrorData::invalid_request("Local recovery only", None));
        }
        let args = Value::Object(req.arguments.unwrap_or_default());
        self.run(db, manager, &req.name, args)
            .map(|v| CallToolResponse::Complete(CallToolResult::structured(v)))
            .map_err(|_| {
                ErrorData::invalid_params(
                    "Invalid, unconfirmed, stale or unsafe recovery request. Preview again.",
                    None,
                )
            })
    }
    fn run(
        &self,
        db: &Database,
        manager: &ActionManager,
        name: &str,
        args: Value,
    ) -> Result<Value, String> {
        match name {
            LIST if args == json!({}) => enumerate(db),
            PREVIEW => {
                let mut slot = self.0.lock();
                *slot = None;
                if args.as_object().map(|v| v.len()) != Some(4) {
                    return Err(STALE.into());
                }
                let q: Request = serde_json::from_value(args).map_err(err)?;
                let p = authorized_plan(db, &q)?;
                let files: HashMap<_, _> = p
                    .catalog
                    .files
                    .iter()
                    .map(|l| (&l.relative, &l.file))
                    .collect();
                let ids =
                    |paths: &[String]| paths.iter().map(|path| files[path]).collect::<Vec<_>>();
                let id = (!p.after.links.is_empty()).then(|| uuid::Uuid::new_v4().to_string());
                let report = json!({"verified":ids(&p.preview.matched),"conflict":ids(&p.preview.conflicts),"missing":ids(&p.preview.missing),"plan":id});
                *slot = id.map(|id| Pending {
                    id,
                    request: q,
                    token: p.preview.token,
                    created: Instant::now(),
                });
                Ok(report)
            }
            APPLY => {
                let a: ApplyArgs = serde_json::from_value(args).map_err(err)?;
                if !a.confirm {
                    return Err(STALE.into());
                }
                let pending = self.0.lock().take_if(|p| p.id == a.plan).ok_or(STALE)?;
                if pending.created.elapsed() > Duration::from_secs(300) {
                    return Err(STALE.into());
                }
                let p = authorized_plan(db, &pending.request)?;
                if p.preview.token != pending.token || p.after.links.is_empty() {
                    return Err(STALE.into());
                }
                let (count, id) = commit_plan(db, manager, &pending.request, p)?;
                Ok(json!({"reconnected":count,"record_id":id}))
            }
            UNDO => {
                let a: UndoArgs = serde_json::from_value(args).map_err(err)?;
                if !a.confirm {
                    return Err(STALE.into());
                }
                let _guard = manager.operation.lock().unwrap();
                let cursor = undo::position(&db.conn.lock())?;
                let seq: Option<i64> = db
                    .conn
                    .lock()
                    .query_row(
                        "SELECT MAX(seq) FROM undo_records WHERE ?1 IS NULL OR seq<?1",
                        [cursor],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                let record = db
                    .get_undo_record_by_seq(seq.ok_or(STALE)?)
                    .map_err(err)?
                    .ok_or(STALE)?;
                if record.id != a.record_id || record.action_type != "locate_folder" {
                    return Err(STALE.into());
                }
                let applied: State = serde_json::from_str(&record.after_json).map_err(err)?;
                if applied.source.kind != "folder" {
                    return Err(STALE.into());
                }
                replay(db, &record, cursor, seq, false)?;
                Ok(json!({"undone":record.id}))
            }
            _ => Err(STALE.into()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    use rmcp::{
        model::{ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig},
        service::RequestContext,
        RoleServer, ServerHandler, ServiceExt,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixStream,
    };

    // This adapter exercises the production descriptors and call gate without a desktop
    // or remote endpoint. Each fixture uses a private Unix socket pair.
    struct Harness {
        db: Arc<Database>,
        manager: Arc<ActionManager>,
        auth: AuthContext,
        session: Session,
        events: Arc<AtomicUsize>,
    }
    impl ServerHandler for Harness {
        fn get_info(&self) -> ServerConfig {
            ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        }
        async fn list_tools(
            &self,
            _: Option<PaginatedRequestParams>,
            _: RequestContext<RoleServer>,
        ) -> Result<ListToolsResult, ErrorData> {
            Ok(ListToolsResult {
                tools: tools(&self.auth),
                ..Default::default()
            })
        }
        async fn call_tool(
            &self,
            request: CallToolRequestParams,
            _: RequestContext<RoleServer>,
        ) -> Result<CallToolResponse, ErrorData> {
            let session = self.session.clone();
            let auth = self.auth.clone();
            let db = self.db.clone();
            let manager = self.manager.clone();
            let events = self.events.clone();
            dispatch(
                request,
                move |req| session.call(&auth, &db, &manager, req),
                move || {
                    events.fetch_add(1, Ordering::SeqCst);
                    // Failed delivery must never turn a committed action into a failure.
                    Err(())
                },
            )
            .await
        }
    }
    struct Client {
        io: BufReader<UnixStream>,
        events: Arc<AtomicUsize>,
        id: u32,
        task: tokio::task::JoinHandle<()>,
    }
    impl Client {
        async fn start(db: Arc<Database>, auth: AuthContext) -> Self {
            let (a, b) = UnixStream::pair().unwrap();
            let events = Arc::new(AtomicUsize::new(0));
            let emitted = events.clone();
            let task = tokio::spawn(async move {
                let h = Harness {
                    db,
                    auth,
                    manager: Arc::new(ActionManager::new()),
                    session: Session::default(),
                    events: emitted,
                };
                let server = h.serve(tokio::io::split(a)).await.unwrap();
                let _ = server.waiting().await;
            });
            let mut c = Self {
                io: BufReader::new(b),
                events,
                id: 0,
                task,
            };
            let hello=c.rpc("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}})).await;
            assert!(
                hello["result"]["capabilities"]["tools"].is_object(),
                "{hello}"
            );
            c.io.get_mut()
                .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
                .await
                .unwrap();
            c
        }
        async fn stop(mut self) {
            self.io.get_mut().shutdown().await.unwrap();
            self.task.await.unwrap();
        }
        async fn rpc(&mut self, method: &str, params: Value) -> Value {
            self.id += 1;
            let msg = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
            self.io
                .get_mut()
                .write_all(format!("{msg}\n").as_bytes())
                .await
                .unwrap();
            let mut line = String::new();
            tokio::time::timeout(Duration::from_secs(8), self.io.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
            let v: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(v["id"], self.id);
            v
        }
        async fn call(&mut self, name: &str, args: Value) -> Value {
            let v = self
                .rpc("tools/call", json!({"name":name,"arguments":args}))
                .await;
            if v["error"].is_object() {
                assert_eq!(v["error"]["code"], -32602, "{v}");
                return Value::Null;
            }
            assert!(v["result"]["structuredContent"].is_object(), "{v}");
            v["result"]["structuredContent"].clone()
        }
    }
    fn apply_args(v: &Value) -> Value {
        json!({"plan":v["plan"],"confirm":true})
    }
    #[tokio::test]
    async fn cancelled_waiter_still_refreshes_committed_apply_and_undo() {
        let (dir, db, q, _) = fixture(1);
        let db = Arc::new(db);
        let session = Session::default();
        let manager = Arc::new(ActionManager::new());
        let preview = session.run(&db, &manager, PREVIEW, json!(q)).unwrap();
        let mut args = apply_args(&preview);
        for (name, expected_source) in [(APPLY, "new"), (UNDO, "old")] {
            let request = serde_json::from_value(json!({"name":name, "arguments":args})).unwrap();
            let (entered, ready) = tokio::sync::oneshot::channel();
            let (start, wait) = tokio::sync::oneshot::channel();
            let (sent, received) = tokio::sync::oneshot::channel();
            let worker_db = db.clone();
            let session = session.clone();
            let manager = manager.clone();
            let path = dir.path().join("test.db");
            let waiter = tokio::spawn(dispatch(
                request,
                move |req| {
                    entered.send(()).unwrap();
                    wait.blocking_recv().unwrap();
                    session.call(&AuthContext::Local, &worker_db, &manager, req)
                },
                move || {
                    // Check visibility at notification time on an independent connection.
                    let reader = Connection::open_with_flags(
                        path,
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )
                    .unwrap();
                    let source: String = reader
                        .query_row(
                            "SELECT source_id FROM referenced_files WHERE image_file_id='file0'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap();
                    let record: String = reader
                        .query_row("SELECT id FROM undo_records", [], |r| r.get(0))
                        .unwrap();
                    sent.send((source, record)).map_err(|_| ())
                },
            ));
            tokio::time::timeout(Duration::from_secs(8), ready)
                .await
                .unwrap()
                .unwrap();
            waiter.abort();
            assert!(waiter.await.unwrap_err().is_cancelled());
            start.send(()).unwrap();
            let (source, record) = tokio::time::timeout(Duration::from_secs(8), received)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(source, expected_source);
            args = json!({"record_id":record,"confirm":true});
        }
    }

    #[tokio::test]
    async fn list_preview_confirm_restart_undo() {
        let (dir, db, q, target) = fixture(6);
        let original = catalog(&db.conn.lock(), &q).unwrap().files;
        fs::write(target.join(".4.jpg"), b"diff").unwrap();
        fs::rename(target.join(".5.jpg"), target.join("elsewhere")).unwrap();
        let db = Arc::new(db);
        let mut c = Client::start(db.clone(), AuthContext::Local).await;
        let list = c.rpc("tools/list", json!({})).await;
        let names: Vec<_> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, [LIST, PREVIEW, APPLY, UNDO]);
        let f = c.call(LIST, json!({})).await;
        assert_eq!(
            f["sources"][1]["folders"],
            json!(["", "shoot_%", "shoot_%/nested"])
        );
        assert!(!f.to_string().contains(dir.path().to_str().unwrap()));
        let p = c.call(PREVIEW, json!(q)).await;
        assert_eq!(p["verified"], json!(["file0", "file1", "file2", "file3"]));
        assert_eq!(p["missing"], json!(["file5"]));
        assert_eq!(p["conflict"], json!(["file4"]));
        assert!(p["plan"].is_string());
        assert!(c
            .call(APPLY, json!({"plan":p["plan"],"confirm":false}))
            .await
            .is_null());
        assert!(c
            .call(APPLY, json!({"plan":p["plan"],"confirm":true,"to":"other"}))
            .await
            .is_null());
        let mut other = Client::start(db.clone(), AuthContext::Local).await;
        assert!(other.call(APPLY, apply_args(&p)).await.is_null());
        assert_eq!(other.events.load(Ordering::SeqCst), 0);
        other.stop().await;
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files, original);
        assert_eq!(db.get_max_undo_seq().unwrap(), None);
        assert_eq!(c.events.load(Ordering::SeqCst), 0);
        let a = c.call(APPLY, apply_args(&p)).await;
        assert_eq!(c.events.load(Ordering::SeqCst), 1);
        assert_eq!(a["reconnected"], 4);
        assert!(c.call(APPLY, apply_args(&p)).await.is_null());
        assert_eq!(c.events.load(Ordering::SeqCst), 1);
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files, original[4..]);
        c.stop().await;
        drop(db);
        let db = Arc::new(Database::open(&dir.path().join("test.db")).unwrap());
        let mut c = Client::start(db.clone(), AuthContext::Local).await;
        let undo = json!({"record_id":a["record_id"],"confirm":true});
        assert!(c
            .call(UNDO, json!({"record_id":"unknown","confirm":true}))
            .await
            .is_null());
        assert_eq!(c.call(UNDO, undo.clone()).await["undone"], a["record_id"]);
        assert!(c.call(UNDO, undo).await.is_null());
        assert_eq!(c.events.load(Ordering::SeqCst), 1);
        assert_eq!(catalog(&db.conn.lock(), &q).unwrap().files, original);
        assert_eq!(fs::read(target.join(".4.jpg")).unwrap(), b"diff");
        assert_eq!(fs::read(target.join("elsewhere")).unwrap(), b"same");
        c.stop().await;
    }
    #[tokio::test]
    async fn rejects_unsafe_sources_duplicate_targets_stale_and_intervening_actions() {
        let (_dir, db, q, target) = fixture(2);
        let db = Arc::new(db);
        let mut c = Client::start(db.clone(), AuthContext::Local).await;
        for (field, val) in [
            ("destination", "../escape"),
            ("destination", "/tmp"),
            ("from", "unknown"),
            ("to", "unknown"),
            ("folder", "../"),
        ] {
            let mut v = json!(q);
            v[field] = json!(val);
            assert!(c.call(PREVIEW, v).await.is_null())
        }
        db.conn
            .lock()
            .execute(
                "UPDATE referenced_sources SET source_kind='mounted_volume' WHERE id='new'",
                [],
            )
            .unwrap();
        assert!(c.call(PREVIEW, json!(q)).await.is_null());
        db.conn
            .lock()
            .execute(
                "UPDATE referenced_sources SET source_kind='folder' WHERE id='new'",
                [],
            )
            .unwrap();
        let p = c.call(PREVIEW, json!(q)).await;
        assert!(p["plan"].is_string());
        db.conn
            .lock()
            .execute(
                "UPDATE referenced_sources SET offline_at='lost' WHERE id='new'",
                [],
            )
            .unwrap();
        assert!(c.call(APPLY, apply_args(&p)).await.is_null());
        db.conn
            .lock()
            .execute(
                "UPDATE referenced_sources SET offline_at=NULL WHERE id='new'",
                [],
            )
            .unwrap();
        assert!(c.call(APPLY, apply_args(&p)).await.is_null());
        let p = c.call(PREVIEW, json!(q)).await;
        let fresh = c.call(PREVIEW, json!(q)).await;
        assert!(c.call(APPLY, apply_args(&p)).await.is_null());
        fs::write(target.join(".0.jpg"), b"diff").unwrap();
        assert!(c.call(APPLY, apply_args(&fresh)).await.is_null());
        fs::write(target.join(".0.jpg"), b"same").unwrap();
        let p = c.call(PREVIEW, json!(q)).await;
        db.conn.lock().execute("INSERT INTO image_files(id,image_id,path,last_seen_at) VALUES('occupied','image',?1,'now')",[target.join(".0.jpg").to_str()]).unwrap();
        assert!(c.call(APPLY, apply_args(&p)).await.is_null());
        db.conn
            .lock()
            .execute(
                "UPDATE image_files SET path='elsewhere' WHERE id='occupied'",
                [],
            )
            .unwrap();
        fs::rename(target.join(".1.jpg"), target.join("saved")).unwrap();
        fs::hard_link(target.join(".0.jpg"), target.join(".1.jpg")).unwrap();
        assert!(c.call(PREVIEW, json!(q)).await.is_null());
        fs::rename(target.join(".1.jpg"), target.join("later")).unwrap();
        fs::rename(target.join("saved"), target.join(".1.jpg")).unwrap();
        assert_eq!(db.get_max_undo_seq().unwrap(), None);
        let p = c.call(PREVIEW, json!(q)).await;
        assert_eq!(c.events.load(Ordering::SeqCst), 0);
        let a = c.call(APPLY, apply_args(&p)).await;
        assert_eq!(c.events.load(Ordering::SeqCst), 1);
        assert_eq!(a["reconnected"], 2);
        let m = ActionManager::new();
        m.execute(
            &db,
            undo::Action::SetRating {
                image_id: "image".into(),
                rating: 5,
            },
        )
        .unwrap();
        let seq = db.get_max_undo_seq().unwrap().unwrap();
        let rating = db.get_undo_record_by_seq(seq).unwrap().unwrap();
        for id in [a["record_id"].clone(), json!(rating.id)] {
            assert!(c
                .call(UNDO, json!({"record_id":id,"confirm":true}))
                .await
                .is_null());
        }
        assert_eq!(c.events.load(Ordering::SeqCst), 1);
        assert!(undo::position(&db.conn.lock()).unwrap().is_none());
        assert_eq!(db.conn.lock().query_row("SELECT star_rating FROM selections WHERE image_id='image' AND project_id='__global__'",[],|r|r.get::<_,i64>(0)).unwrap(),5);
        c.stop().await;
    }
    #[tokio::test]
    async fn no_remote_or_plugin_access() {
        let (_dir, db, _, _) = fixture(1);
        let db = Arc::new(db);
        let token = crate::db_core::models::McpToken {
            id: "test".into(),
            name: "test".into(),
            role: "admin".into(),
            scope_json: None,
            created_at: "now".into(),
            expires_at: None,
            last_used_at: None,
            revoked: false,
        };
        for auth in [
            AuthContext::Authenticated(token),
            AuthContext::for_plugin("test", vec!["admin".into()]),
        ] {
            let mut c = Client::start(db.clone(), auth).await;
            assert_eq!(
                c.rpc("tools/list", json!({})).await["result"]["tools"],
                json!([])
            );
            for name in [LIST, PREVIEW, APPLY, UNDO] {
                let r = c
                    .rpc("tools/call", json!({"name":name,"arguments":{}}))
                    .await;
                assert_eq!(r["error"]["code"], -32600, "{r}");
            }
            assert_eq!(c.events.load(Ordering::SeqCst), 0);
            c.stop().await;
        }
    }
}
