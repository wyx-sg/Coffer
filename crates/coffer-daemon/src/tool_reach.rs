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

pub(crate) fn policy_block_response(
    policy: &PolicyDocument,
    uid: &str,
    agent: Option<&str>,
) -> Option<axum::response::Response> {
    if policy.disabled_tools.contains(uid) {
        return Some(crate::tools::tool_error(
            axum::http::StatusCode::FORBIDDEN,
            "tool_disabled",
            format!("tool '{uid}' is disabled in Coffer"),
            coffer_domain::RequestState::NotSent,
            "Enable the tool in Coffer Tools before calling it",
        ));
    }
    if !allowed(policy, uid, agent) {
        return Some(crate::tools::tool_error(
            axum::http::StatusCode::FORBIDDEN,
            "tool_not_allowed_for_agent",
            format!(
                "tool '{uid}' is not allowed for agent '{}'",
                agent.unwrap_or_default()
            ),
            coffer_domain::RequestState::NotSent,
            "Update the tool's agent reach in Coffer Tools",
        ));
    }
    None
}
