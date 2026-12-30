use super::*;
use crate::commands::media;
use crate::preview::window::PREVIEW_DISPLAY_LABEL;
use base64::Engine as _;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{
    ipc::{InvokeResponseBody, IpcResponse},
    Listener,
};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Pdf {
    image_id: String,
    /// Omit to get page count only. Page numbers start at 1.
    page: Option<u32>,
    /// Maximum PNG edge, 1 to 2048. Defaults to 1024.
    edge: Option<u32>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Navigation {
    State,
    Select,
    Next,
    Previous,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Loupe {
    action: Navigation,
    /// Optional guard against changing a different document.
    image_id: Option<String>,
    /// One-based, required only for select.
    page: Option<u32>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Mode {
    ImageOnly,
    ClientReview,
    MetadataReview,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Display {
    mode: Option<Mode>,
    frozen: Option<bool>,
    blanked: Option<bool>,
    /// Repaint the published state in the existing window. Never opens a window or stream.
    refresh: Option<bool>,
}

fn response(result: Result<Vec<ContentBlock>, String>) -> CallToolResult {
    match result {
        Ok(content) => CallToolResult::success(content),
        Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
    }
}

impl CullMcp {
    async fn document_page(&self, p: Pdf) -> Result<Vec<ContentBlock>, String> {
        if p.edge.is_some() && p.page.is_none() {
            return Err("edge requires page".into());
        }
        let edge = p.edge.unwrap_or(1024);
        if !(1..=2048).contains(&edge) {
            return Err("edge must be 1..2048".into());
        }
        let state = self.app_handle.state::<AppState>();
        let asset = media::get_media_asset_for_image(state.clone(), p.image_id)
            .await?
            .filter(|a| a.media_type == "pdf")
            .ok_or("Unknown PDF image")?;
        let pages = media::list_pdf_pages(state.clone(), asset.id.clone()).await?;
        if pages.is_empty() {
            return Err("No PDF pages available".into());
        }
        let mut content = vec![ContentBlock::text(
            json!({"page_count":pages.len(),"page":p.page}).to_string(),
        )];
        if let Some(page) = p.page {
            let index = page.checked_sub(1).ok_or("Pages start at 1")?;
            if !pages.iter().any(|item| item.page_index == index) {
                return Err("Page out of range".into());
            }
            let data = media::render_pdf_page(state, asset.id, index, edge).await?;
            let InvokeResponseBody::Raw(bytes) = data.body().map_err(|e| e.to_string())? else {
                return Err("Expected PNG".into());
            };
            content.push(ContentBlock::image(
                base64::engine::general_purpose::STANDARD.encode(bytes),
                "image/png",
            ));
        }
        Ok(content)
    }

    // Wait for the owning webview to acknowledge the change after its reactive
    // work settles. A timed-out or cancelled request must not leak a listener.
    pub(super) async fn presentation_request(
        &self,
        target: &str,
        request: Value,
    ) -> Result<Value, String> {
        let app = &self.app_handle;
        if app.get_webview_window(target).is_none() {
            return Err("Window is closed".into());
        }
        let timeout = if request.get("workflow").is_some() {
            240
        } else {
            6
        };
        let reply = format!("presentation-reply-{}", uuid::Uuid::new_v4());
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id = app.once(reply.clone(), move |event| {
            let _ = tx.send(event.payload().to_owned());
        });
        struct Pending<'a>(&'a tauri::AppHandle, tauri::EventId);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                self.0.unlisten(self.1);
            }
        }
        let _pending = Pending(app, id);
        app.emit_to(
            target,
            if target == "main" {
                "presentation:operator"
            } else {
                "presentation:refresh"
            },
            json!({"reply":reply,"request":request,
            "expires":chrono::Utc::now().timestamp_millis()+5000}),
        )
        .map_err(|e| e.to_string())?;
        let raw = tokio::time::timeout(std::time::Duration::from_secs(timeout), rx)
            .await
            .map_err(|_| "Presentation acknowledgment timed out. Check state before retrying.")?
            .map_err(|_| "Presentation request closed")?;
        let result: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        if let Some(error) = result["error"].as_str() {
            return Err(error.to_owned());
        }
        Ok(result)
    }

    async fn display_command(&self, p: Display) -> Result<Vec<ContentBlock>, String> {
        if p.mode.is_some() || p.frozen.is_some() || p.blanked.is_some() {
            self.presentation_request("main", json!({"display":p}))
                .await?;
        }
        if p.refresh == Some(true) {
            self.presentation_request(PREVIEW_DISPLAY_LABEL, json!({"refresh":true}))
                .await?;
        }
        let state = self.app_handle.state::<AppState>().preview_state.get();
        Ok(vec![ContentBlock::text(json!({"open":self.app_handle.get_webview_window(PREVIEW_DISPLAY_LABEL).is_some(),
            "mode":state.display_mode,"layout":state.layout,"frozen":state.frozen,"blanked":state.blanked,
            "version":state.version,"image_id":state.image_id,"page":state.pdf_page_index.map(|i|u64::from(i)+1)}).to_string())])
    }
}

#[tool_router(router=presentation_router)]
impl CullMcp {
    #[tool(
        description = "Read a catalog PDF page count by image_id. Supply a 1-based page to also return a PNG without changing Loupe."
    )]
    async fn pdf_page(&self, Parameters(p): Parameters<Pdf>) -> CallToolResult {
        response(self.document_page(p).await)
    }

    #[tool(
        description = "Read or navigate the currently open Loupe PDF. Select uses 1-based pages. Next and previous stop at the document boundaries."
    )]
    async fn loupe_pdf_page(&self, Parameters(p): Parameters<Loupe>) -> CallToolResult {
        if matches!(p.action, Navigation::Select) != p.page.is_some() || p.page == Some(0) {
            return response(Err("Only select requires a positive page".into()));
        }
        response(
            self.presentation_request("main", json!({"loupe":p}))
                .await
                .map(|v| vec![ContentBlock::text(v.to_string())]),
        )
    }

    #[tool(
        description = "Read published Preview Display state with {} or set mode, frozen or blanked. Refresh repaints only the existing window. No network or window is opened."
    )]
    async fn preview_display(&self, Parameters(p): Parameters<Display>) -> CallToolResult {
        response(self.display_command(p).await)
    }
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::presentation_router()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_is_absent_from_the_shared_router() {
        let shared = CullMcp::compose_tool_router().list_all();
        let local = router().list_all();
        assert_eq!(local.len(), 3);
        for tool in local {
            assert!(!shared.iter().any(|other| other.name == tool.name));
        }
    }

    #[test]
    fn reject_unknown_display_fields_and_invalid_navigation() {
        assert!(serde_json::from_value::<Display>(json!({"remote_access":true})).is_err());
        assert!(serde_json::from_value::<Display>(json!({"mode":"bad"})).is_err());
        assert!(serde_json::from_value::<Loupe>(json!({"action":"select","page":-1})).is_err());
        assert!(serde_json::from_value::<Pdf>(json!({"image_id":"x","path":"/tmp/x"})).is_err());
    }
}
