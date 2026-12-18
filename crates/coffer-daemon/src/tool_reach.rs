//! Per-tool agent reach checks shared by search and execution handlers.

use axum::http::HeaderMap;
use coffer_domain::PolicyDocument;

#[must_use]
pub fn caller_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-coffer-agent")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
}

#[must_use]
pub fn allowed(policy: &PolicyDocument, tool_uid: &str, agent: Option<&str>) -> bool {
    coffer_app::tool_policy::allowed_for_agent(policy, tool_uid, agent)
}
