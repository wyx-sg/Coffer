//! Daemon-generated secret destination binding approvals.

use std::sync::Arc;

use coffer_domain::{ApprovalKind, HttpEnvConfig, canonical_call_digest};
use coffer_infra::binding_targets::{
    canonical_origin, http_tool_target, mcp_target, secret_names_in,
};
use coffer_infra::http_tools::LoadedHttpTool;
use coffer_infra::mcp_config::{McpServerConfig, McpTransportConfig};

use crate::DaemonState;
use crate::approvals::NewApproval;

/// Ensure `secret_name` is bound to canonical `target`.
///
/// Returns `Ok(())` when already bound, or `Err(approval_id)` after queueing a
/// daemon-generated `SecretDestinationBinding` approval.
pub async fn ensure_binding(
    state: &Arc<DaemonState>,
    secret_name: &str,
    target: &str,
    summary: &str,
) -> Result<(), String> {
    if state.bindings.is_bound(secret_name, target) {
        return Ok(());
    }
    let digest = canonical_call_digest(
        "secret_destination_binding",
        target,
        &serde_json::json!({ "secret": secret_name }),
    );
    let business_key = format!("binding:{secret_name}:{target}");
    match state
        .approvals
        .enqueue(NewApproval {
            kind: ApprovalKind::SecretDestinationBinding,
            business_key: Some(business_key),
            actor: "daemon".to_owned(),
            tool: target.to_owned(),
            env: secret_name.to_owned(),
            summary: summary.to_owned(),
            target_digest: digest,
            nonce: None,
            ttl_secs: 1800,
        })
        .await
    {
        Ok((row, _)) => Err(row.id),
        Err(err) => Err(format!("binding_approval_failed: {err}")),
    }
}

/// Ensure every `(secret, target, summary)` entry is bound.
/// Returns the ids of pending approvals that block the operation.
pub async fn ensure_bindings(
    state: &Arc<DaemonState>,
    requests: &[(String, String, String)],
) -> Vec<String> {
    let mut ids = Vec::new();
    for (secret, target, summary) in requests {
        if let Err(id) = ensure_binding(state, secret, target, summary).await {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn push_unique(list: &mut Vec<String>, name: String) {
    if !name.is_empty() && !list.contains(&name) {
        list.push(name);
    }
}

/// Build binding requests for an MCP server's configured secrets.
#[must_use]
pub fn mcp_binding_requests(cfg: &McpServerConfig) -> Vec<(String, String, String)> {
    let target = mcp_target(&cfg.name, &cfg.transport);
    let mut secrets = Vec::new();
    let kind = match &cfg.transport {
        McpTransportConfig::Stdio { env, .. } => {
            for value in env.values() {
                if let Some(name) = value.strip_prefix("secret://") {
                    push_unique(&mut secrets, name.to_owned());
                }
            }
            "stdio"
        }
        McpTransportConfig::Http { headers, .. } => {
            for value in headers.values() {
                for name in secret_names_in(value) {
                    push_unique(&mut secrets, name);
                }
            }
            "http"
        }
    };
    secrets
        .into_iter()
        .map(|secret| {
            let summary = format!(
                "Allow secret://{secret} to be used by MCP server '{}' ({kind})",
                cfg.name
            );
            (secret, target.clone(), summary)
        })
        .collect()
}

/// Build binding requests for an HTTP tool environment's auth and secret headers.
#[must_use]
pub fn http_binding_requests(
    tool: &LoadedHttpTool,
    env_name: &str,
    env_cfg: &HttpEnvConfig,
) -> Vec<(String, String, String)> {
    let target = http_tool_target(&tool.group.group.name, env_name, &env_cfg.base_url);
    let mut secrets = Vec::new();
    if let Some(auth) = &env_cfg.auth
        && let Ok(secret_ref) = auth.secret_ref()
    {
        push_unique(&mut secrets, secret_ref.name().to_owned());
    }
    for raw in env_cfg.secret_headers.values() {
        if let Ok(secret_ref) = coffer_domain::SecretRef::parse(raw) {
            push_unique(&mut secrets, secret_ref.name().to_owned());
        }
    }
    let origin = canonical_origin(&env_cfg.base_url);
    secrets
        .into_iter()
        .map(|secret| {
            let summary = format!(
                "Allow secret://{secret} to be sent to HTTP tool group '{}' ({env_name}) at {origin}",
                tool.group.group.name
            );
            (secret, target.clone(), summary)
        })
        .collect()
}
