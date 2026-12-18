//! Remote/history/restore `coffer sync` subcommand handlers.

use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;
use serde_json::{Value, json};

use crate::sync_cmd::{
    SyncMachineCommand, SyncRemoteCommand, call, envelope, print_result, url_escape,
};

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn restore(
    paths: &CofferPaths,
    json: bool,
    sha: String,
    restore_paths: Vec<String>,
    dry_run: bool,
) -> Result<i32, AgentErrorEnvelope> {
    let body = call(
        paths,
        "POST",
        "/v1/sync/restore",
        Some(json!({"sha": sha, "paths": restore_paths, "dry_run": dry_run})),
    )
    .await?;
    print_result(json, &body, |value| {
        println!(
            "{} {} modified, {} added, {} deleted{}",
            if dry_run { "Dry run:" } else { "Restored:" },
            value.get("modified").and_then(|v| v.as_u64()).unwrap_or(0),
            value.get("added").and_then(|v| v.as_u64()).unwrap_or(0),
            value.get("deleted").and_then(|v| v.as_u64()).unwrap_or(0),
            value
                .get("round")
                .and_then(|r| r.get("detail"))
                .and_then(|v| v.as_str())
                .map(|d| format!(" · {d}"))
                .unwrap_or_default()
        );
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn machines(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let body = call(paths, "GET", "/v1/sync/machines", None).await?;
    print_result(json, &body, |value| {
        for machine in value
            .get("machines")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}  {}{}  {}  {}",
                machine
                    .get("machine_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                machine.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                if machine
                    .get("is_self")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    " (this Mac)"
                } else {
                    ""
                },
                machine
                    .get("platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                machine
                    .get("coffer_version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn machine(
    paths: &CofferPaths,
    json: bool,
    action: SyncMachineCommand,
) -> Result<i32, AgentErrorEnvelope> {
    let body = match action {
        SyncMachineCommand::Rename { name } => {
            call(
                paths,
                "PATCH",
                "/v1/sync/machines/self",
                Some(json!({"name": name})),
            )
            .await?
        }
        SyncMachineCommand::Forget { id } => {
            call(
                paths,
                "POST",
                &format!("/v1/sync/machines/{}/forget", url_escape(&id)),
                Some(json!({})),
            )
            .await?
        }
    };
    print_result(json, &body, |_| println!("Machine list updated"));
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn remote(
    paths: &CofferPaths,
    json: bool,
    action: SyncRemoteCommand,
) -> Result<i32, AgentErrorEnvelope> {
    let (method, uri, body) = match action {
        SyncRemoteCommand::Check { url } => (
            "POST",
            "/v1/sync/remote/check".to_owned(),
            Some(json!({"url": url})),
        ),
        SyncRemoteCommand::Set { url } => (
            "PUT",
            "/v1/sync/remote".to_owned(),
            Some(json!({"url": url})),
        ),
        SyncRemoteCommand::Unset => ("DELETE", "/v1/sync/remote".to_owned(), Some(json!({}))),
    };
    let result = call(paths, method, &uri, body).await?;
    print_result(json, &result, |value| {
        if let Some(remote) = value.get("remote") {
            println!(
                "ok={} reachable={:?} auth={:?} kind={} branch={}",
                value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
                remote.get("reachable"),
                remote.get("auth_ok"),
                remote
                    .get("repo_kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                remote.get("branch").and_then(|v| v.as_str()).unwrap_or("")
            );
        } else {
            println!(
                "ok={} state={}",
                value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false),
                value
                    .get("status")
                    .and_then(|s| s.get("state"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn join(
    paths: &CofferPaths,
    json: bool,
    url: String,
    dry_run: bool,
    keep_local: bool,
    _use_synced: bool,
) -> Result<i32, AgentErrorEnvelope> {
    let preview = call(
        paths,
        "POST",
        "/v1/sync/join/preview",
        Some(json!({"url": url})),
    )
    .await?;
    if dry_run {
        print_result(json, &preview, |value| {
            println!(
                "preview: download {} upload {} differ {} key {} machines {}",
                value
                    .get("will_download")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                value
                    .get("will_upload")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                value.get("differ").and_then(|v| v.as_u64()).unwrap_or(0),
                value
                    .get("key_state")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                value
                    .get("machine_count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
            );
        });
        return Ok(0);
    }
    let preview_value: Value = serde_json::from_str(&preview)
        .map_err(|e| envelope("decode_failed", e.to_string(), "Retry join"))?;
    let plan_id = preview_value
        .get("plan_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let body = call(
        paths,
        "POST",
        "/v1/sync/join",
        Some(json!({
            "url": url,
            "plan_id": plan_id,
            "default_choice": if keep_local { "local" } else { "synced" },
            "overrides": {},
        })),
    )
    .await?;
    print_result(json, &body, |value| {
        println!(
            "joined: downloaded {} uploaded {} kept-local {} backup {}",
            value
                .get("downloaded")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            value.get("uploaded").and_then(|v| v.as_u64()).unwrap_or(0),
            value
                .get("differed_kept_local")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            value
                .get("backup_path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        );
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn scan(
    paths: &CofferPaths,
    json: bool,
    history: bool,
) -> Result<i32, AgentErrorEnvelope> {
    let body = call(
        paths,
        "POST",
        "/v1/sync/scan",
        Some(json!({"history": history})),
    )
    .await?;
    print_result(json, &body, |value| {
        for finding in value
            .get("findings")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}:{}  {}  ({})",
                finding.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                finding.get("line").and_then(|v| v.as_u64()).unwrap_or(0),
                finding.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
                finding.get("source").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
        println!(
            "scanned {} file(s)",
            value
                .get("scanned_files")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        );
    });
    Ok(0)
}
