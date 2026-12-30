//! Single-use handoff to the desktop editor. The tool router sends an opaque
//! nonce only. A forged event cannot carry edits, paths, code or RPC names.
use parking_lot::Mutex;
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock, time::Duration};
use tauri::{AppHandle, Emitter, WebviewWindow};
use tokio::sync::oneshot;

struct Pending {
    request: Option<Value>,
    reply: oneshot::Sender<Result<Value, String>>,
}

static CALLS: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);

struct Ticket(String);
impl Drop for Ticket {
    fn drop(&mut self) {
        CALLS.lock().remove(&self.0);
    }
}

fn desktop(label: &str) -> Result<(), String> {
    if label == "main" {
        Ok(())
    } else {
        Err("Only the main editor can handle this request".into())
    }
}

#[tauri::command]
pub fn claim_develop_request(window: WebviewWindow, request_id: String) -> Result<Value, String> {
    desktop(window.label())?;
    CALLS
        .lock()
        .get_mut(&request_id)
        .and_then(|p| p.request.take())
        .ok_or_else(|| "Unknown, expired or already claimed Develop request".into())
}

#[tauri::command]
pub fn finish_develop_request(
    window: WebviewWindow,
    request_id: String,
    result: Option<Value>,
    error: Option<String>,
) -> Result<(), String> {
    desktop(window.label())?;
    let mut calls = CALLS.lock();
    if calls.get(&request_id).is_none_or(|p| p.request.is_some()) {
        return Err("Unclaimed Develop request".into());
    }
    let answer = match (result, error) {
        (Some(v), None) if v.is_object() => Ok(v),
        (None, Some(e)) => Err(e),
        _ => return Err("Invalid Develop reply".into()),
    };
    let job = calls.remove(&request_id).ok_or("Expired Develop request")?;
    job.reply
        .send(answer)
        .map_err(|_| "Develop client disconnected".into())
}

pub(super) async fn request(app: &AppHandle, payload: Value) -> Result<Value, String> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let (reply, mut rx) = oneshot::channel();
    {
        let mut calls = CALLS.lock();
        if !calls.is_empty() {
            return Err(
                "The desktop editor is serving another local tool. Retry when it finishes.".into(),
            );
        }
        calls.insert(
            id.clone(),
            Pending {
                request: Some(payload),
                reply,
            },
        );
    }
    let _pending = Ticket(id.clone());
    // --mcp-stdio can start the tray server before Svelte mounts. Retry only
    // the opaque nonce until claimed. A slow edit is never dispatched twice.
    let answer = async {
        let mut retry = tokio::time::interval(Duration::from_millis(250));
        loop {
            tokio::select! {
                result=&mut rx=>return result.map_err(|_|"The desktop editor stopped".to_string())?,
                _=retry.tick()=>{
                    if CALLS.lock().get(&id).is_some_and(|pending| pending.request.is_some()) {
                        app.emit_to("main","develop:local-request",&id).map_err(|e|e.to_string())?;
                    }
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(25), answer)
        .await
        .map_err(|_| {
            "Desktop editor timed out. Read the saved revision before retrying.".to_string()
        })?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_only_and_cancelled_requests_are_removed() {
        desktop("main").unwrap();
        assert!(desktop("preview").is_err());
        assert!(desktop("plugin").is_err());
        let key = String::from("test-slot");
        let (reply, mut rx) = oneshot::channel();
        CALLS.lock().insert(
            key.clone(),
            Pending {
                request: Some(Value::Bool(false)),
                reply,
            },
        );
        drop(Ticket(key.clone()));
        assert!(!CALLS.lock().contains_key(&key));
        assert!(rx.try_recv().is_err());
    }
}
