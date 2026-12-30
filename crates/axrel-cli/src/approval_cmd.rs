//! CLI helpers for R3 approvals: request, status, list, verify.
//! Deliberately contains no approve/reject commands (human decisions require local
//! hardware presence via Touch ID in signed `Axrel.app`, never remote chat channels).

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use clap::Subcommand;
use serde_json::{Value, json};

use crate::sync_cmd::url_escape;
use crate::uds_client;

#[derive(Subcommand)]
pub enum ApprovalCommand {
    /// Submit an external R3 approval request (optionally wait for a decision)
    Request {
        #[arg(long = "business-key")]
        business_key: String,
        #[arg(long)]
        tool: String,
        #[arg(long)]
        summary: String,
        #[arg(long)]
        digest: String,
        #[arg(long)]
        env: Option<String>,
        #[arg(long)]
        nonce: Option<String>,
        #[arg(long)]
        ttl: Option<i64>,
        #[arg(long)]
        wait: bool,
    },
    /// Show one approval request
    Status { id: String },
    /// List pending approvals
    List,
    /// Verify a PresenceGrant against an approval id and digest
    Verify {
        id: String,
        #[arg(long)]
        grant: String,
        #[arg(long)]
        digest: String,
        #[arg(long)]
        nonce: Option<String>,
        #[arg(long)]
        consume: bool,
    },
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

async fn call(
    paths: &AxrelPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<(u16, String), AgentErrorEnvelope> {
    uds_client::send_json(&paths.agent_sock(), method, uri, body)
        .await
        .map_err(crate::uds_error_envelope)
}

fn error_from_response(default_code: &str, body: &str, next: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body)
        .unwrap_or_else(|_| envelope(default_code, body.to_owned(), next))
}

fn emit(body: &str, json_output: bool) -> Result<(), AgentErrorEnvelope> {
    if json_output {
        println!("{body}");
        return Ok(());
    }
    match serde_json::from_str::<Value>(body) {
        Ok(value) => {
            if let Some(items) = value
                .get("pending")
                .or_else(|| value.get("approvals"))
                .and_then(Value::as_array)
            {
                if items.is_empty() {
                    println!("No pending approvals.");
                } else {
                    for item in items {
                        println!(
                            "{}  [{}]  {}  {}",
                            item.get("id").and_then(Value::as_str).unwrap_or(""),
                            item.get("kind")
                                .or_else(|| item.get("status"))
                                .and_then(Value::as_str)
                                .unwrap_or("pending"),
                            item.get("tool").and_then(Value::as_str).unwrap_or(""),
                            item.get("summary").and_then(Value::as_str).unwrap_or("")
                        );
                    }
                }
            } else if let Some(valid) = value.get("valid").and_then(Value::as_bool) {
                println!(
                    "valid={valid}  reason={}",
                    value.get("reason").and_then(Value::as_str).unwrap_or("ok")
                );
            } else if let Some(id) = value.get("id").and_then(Value::as_str) {
                println!(
                    "{id}  status={}  tool={}  {}",
                    value.get("status").and_then(Value::as_str).unwrap_or(""),
                    value.get("tool").and_then(Value::as_str).unwrap_or(""),
                    value.get("summary").and_then(Value::as_str).unwrap_or("")
                );
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
            }
            Ok(())
        }
        Err(_) => {
            println!("{body}");
            Ok(())
        }
    }
}

pub async fn run_approval_cmd(
    action: ApprovalCommand,
    paths: &AxrelPaths,
    json_output: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        ApprovalCommand::Request {
            business_key,
            tool,
            summary,
            digest,
            env,
            nonce,
            ttl,
            wait,
        } => {
            let payload = json!({
                "kind": "external_r3",
                "actor": "external",
                "tool": tool,
                "env": env.unwrap_or_else(|| "default".to_owned()),
                "business_key": business_key,
                "summary": summary,
                "target_digest": digest,
                "nonce": nonce,
                "ttl_secs": ttl.unwrap_or(300),
            })
            .to_string();
            let (status, body) = call(paths, "POST", "/v1/approvals", Some(payload)).await?;
            if !(200..300).contains(&status) {
                return Err(error_from_response(
                    "approval_request_failed",
                    &body,
                    "Check the approval request fields",
                ));
            }
            if !wait {
                return emit(&body, json_output);
            }
            let id = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_owned))
                .ok_or_else(|| {
                    envelope(
                        "approval_id_missing",
                        "daemon response did not include an approval id".to_owned(),
                        "Retry the request",
                    )
                })?;
            let wait_secs = ttl.unwrap_or(300).clamp(1, 1800) as u64;
            let (wait_status, waited) = uds_client::send_json_with_timeout(
                &paths.agent_sock(),
                "GET",
                &format!(
                    "/v1/approvals/{}/wait?timeout_secs={wait_secs}",
                    url_escape(&id)
                ),
                None,
                &[],
                std::time::Duration::from_secs(wait_secs.saturating_add(15)),
            )
            .await
            .map_err(crate::uds_error_envelope)?;
            if !(200..300).contains(&wait_status) {
                return Err(error_from_response(
                    "approval_wait_failed",
                    &waited,
                    "Check approval status",
                ));
            }
            emit(&waited, json_output)
        }
        ApprovalCommand::Status { id } => {
            let (status, body) = call(
                paths,
                "GET",
                &format!("/v1/approvals/{}", url_escape(&id)),
                None,
            )
            .await?;
            if !(200..300).contains(&status) {
                return Err(error_from_response(
                    "approval_not_found",
                    &body,
                    "Check the approval id",
                ));
            }
            emit(&body, json_output)
        }
        ApprovalCommand::List => {
            let (status, body) = call(paths, "GET", "/v1/approvals", None).await?;
            if !(200..300).contains(&status) {
                return Err(error_from_response("approval_list_failed", &body, "Retry"));
            }
            emit(&body, json_output)
        }
        ApprovalCommand::Verify {
            id,
            grant,
            digest,
            nonce,
            consume,
        } => {
            let raw_grant = if grant == "-" {
                std::io::read_to_string(std::io::stdin()).map_err(|e| {
                    envelope(
                        "stdin_failed",
                        e.to_string(),
                        "Pass JSON on stdin or with --grant",
                    )
                })?
            } else {
                grant
            };
            let grant_value: Value = serde_json::from_str(&raw_grant).map_err(|e| {
                envelope(
                    "invalid_grant_json",
                    e.to_string(),
                    "Pass the PresenceGrant JSON returned by the approval",
                )
            })?;
            let payload = json!({
                "grant": grant_value,
                "target_digest": digest,
                "nonce": nonce,
                "consume": consume,
            })
            .to_string();
            let (status, body) = call(
                paths,
                "POST",
                &format!("/v1/approvals/{}/verify", url_escape(&id)),
                Some(payload),
            )
            .await?;
            if !(200..300).contains(&status) {
                return Err(error_from_response(
                    "approval_verify_failed",
                    &body,
                    "Retry",
                ));
            }
            emit(&body, json_output)
        }
    }
}
