use super::*;
use crate::commands::first_pass::{self as review, Scope, Update};
#[tool_router(router=first_pass_router)]
impl CullMcp {
    #[tool(
        description = "Local only. Inspect 1–100 explicit image IDs for first-pass focus or clipping warnings within existing similarity groups. Read-only. Returns per-frame protection, decision and preview token."
    )]
    fn preview_first_pass(&self, Parameters(scope): Parameters<Scope>) -> Result<String, String> {
        self.require_local_agent_snapshot_tool("preview_first_pass")?;
        let state = self.app_handle.state::<AppState>();
        let result =
            review::preview(&mut state.db.conn.lock(), scope).map_err(|e| e.to_string())?;
        serde_json::to_string(&result).map_err(|e| e.to_string())
    }
    #[tool(
        description = "Local only. Confirm reversible first-pass annotations against an exact preview. Pending clears a mark. Never changes ratings, reject decisions or originals."
    )]
    fn update_first_pass(&self, Parameters(input): Parameters<Update>) -> Result<String, String> {
        self.require_local_agent_snapshot_tool("update_first_pass")?;
        let state = self.app_handle.state::<AppState>();
        let result = review::update(&mut state.db.conn.lock(), input).map_err(|e| e.to_string())?;
        let _ = self.app_handle.emit("first-pass-changed", ());
        serde_json::to_string(&result).map_err(|e| e.to_string())
    }
}
pub(super) fn router() -> ToolRouter<CullMcp> {
    CullMcp::first_pass_router()
}
