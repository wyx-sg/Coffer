//! Local/read-focused `coffer sync` subcommand handlers.

use coffer_infra::CofferPaths;
use coffer_ipc::{AgentErrorEnvelope, SyncRunResponse};
use serde_json::json;

use crate::sync_cmd::{call, envelope, parse_duration_seconds, print_result, url_escape};

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn status(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let body = call(paths, "GET", "/v1/sync/status", None).await?;
    print_result(json, &body, |value| {
        println!(
            "state={} configured={} branch={} unsynced={} conflicts={} holds={}",
            value.get("state").and_then(|v| v.as_str()).unwrap_or(""),
            value
                .get("configured")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            value.get("branch").and_then(|v| v.as_str()).unwrap_or(""),
            value
                .get("unsynced_changes")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            value
                .get("conflicts_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            value
                .get("holds_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        );
        if let Some(remote) = value
            .get("remote")
            .and_then(|r| r.get("display_url"))
            .and_then(|v| v.as_str())
        {
            println!("remote={remote}");
        }
        for item in value
            .get("needs_you")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "needs-you [{}] {}: {}",
                item.get("severity").and_then(|v| v.as_str()).unwrap_or(""),
                item.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                item.get("detail").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn now(
    paths: &CofferPaths,
    json: bool,
    dry_run: bool,
) -> Result<i32, AgentErrorEnvelope> {
    let body = call(
        paths,
        "POST",
        "/v1/sync/run",
        Some(json!({"dry_run": dry_run, "actor": "cli", "trigger": "manual"})),
    )
    .await?;
    let parsed: SyncRunResponse = serde_json::from_str(&body)
        .map_err(|e| envelope("decode_failed", e.to_string(), "Retry sync"))?;
    if !json {
        print_result(false, &body, |value| {
            println!(
                "round {} status={} detail={}",
                value
                    .get("round")
                    .and_then(|r| r.get("id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                value
                    .get("round")
                    .and_then(|r| r.get("status"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                value
                    .get("round")
                    .and_then(|r| r.get("detail"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
            );
        });
    } else {
        println!("{body}");
    }
    if parsed.round.status == "error" {
        return Err(envelope(
            parsed.round.error_code.as_deref().unwrap_or("sync_failed"),
            parsed.round.detail,
            "Open Sync or run `coffer sync status --json`",
        ));
    }
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn pause(
    paths: &CofferPaths,
    json: bool,
    for_window: Option<String>,
) -> Result<i32, AgentErrorEnvelope> {
    let body = match for_window {
        Some(window) => json!({"for_seconds": parse_duration_seconds(&window)?}),
        None => json!({}),
    };
    let result = call(paths, "POST", "/v1/sync/pause", Some(body)).await?;
    print_result(json, &result, |_| println!("Auto sync paused"));
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn resume(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let result = call(paths, "POST", "/v1/sync/resume", Some(json!({}))).await?;
    print_result(json, &result, |_| println!("Auto sync resumed"));
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn history(
    paths: &CofferPaths,
    json: bool,
    path: Option<String>,
    limit: usize,
) -> Result<i32, AgentErrorEnvelope> {
    let mut uri = format!("/v1/sync/history?limit={limit}");
    if let Some(filter) = path.as_deref().filter(|v| !v.trim().is_empty()) {
        uri.push_str("&path=");
        uri.push_str(&url_escape(filter.trim()));
    }
    let body = call(paths, "GET", &uri, None).await?;
    print_result(json, &body, |value| {
        for entry in value
            .get("entries")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}  {}  {}  {} files  {}",
                entry
                    .get("short_sha")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                entry.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0),
                entry.get("subject").and_then(|v| v.as_str()).unwrap_or(""),
                entry
                    .get("files_changed")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                if entry
                    .get("exec_surface")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    "[exec surface]"
                } else {
                    ""
                }
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn show(
    paths: &CofferPaths,
    json: bool,
    sha: String,
) -> Result<i32, AgentErrorEnvelope> {
    let body = call(
        paths,
        "GET",
        &format!("/v1/sync/history/{}", url_escape(&sha)),
        None,
    )
    .await?;
    print_result(json, &body, |value| {
        if let Some(entry) = value.get("entry") {
            println!(
                "{}  {}",
                entry.get("sha").and_then(|v| v.as_str()).unwrap_or(""),
                entry.get("subject").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
        for file in value
            .get("files")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}  {}",
                file.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                file.get("path").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn conflicts(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let body = call(paths, "GET", "/v1/sync/conflicts", None).await?;
    print_result(json, &body, |value| {
        for conflict in value
            .get("conflicts")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}  {}  {}",
                conflict.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                conflict.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
                conflict.get("path").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn resolve(
    paths: &CofferPaths,
    json: bool,
    id: String,
    keep: bool,
    other: bool,
    edited: bool,
    delete: bool,
    undo: bool,
    expected_head: Option<String>,
) -> Result<i32, AgentErrorEnvelope> {
    let choices = [
        (keep, "keep"),
        (other, "other"),
        (edited, "edited"),
        (delete, "delete"),
        (undo, "undo"),
    ];
    let selected: Vec<&str> = choices
        .into_iter()
        .filter(|(flag, _)| *flag)
        .map(|(_, name)| name)
        .collect();
    if selected.len() != 1 {
        return Err(envelope(
            "invalid_arguments",
            "Pass exactly one of --keep, --other, --edited, --delete or --undo".to_owned(),
            "Example: `coffer sync resolve <id> --keep`",
        ));
    }
    let choice = selected.first().copied().unwrap_or("keep");
    let result = if choice == "undo" {
        call(
            paths,
            "POST",
            &format!("/v1/sync/conflicts/{}/undo", url_escape(&id)),
            Some(json!({})),
        )
        .await?
    } else {
        let body = json!({
            "choice": choice,
            "expected_head": expected_head,
        });
        call(
            paths,
            "POST",
            &format!("/v1/sync/conflicts/{}/resolve", url_escape(&id)),
            Some(body),
        )
        .await?
    };
    print_result(json, &result, |_| {
        if choice == "undo" {
            println!("Conflict {id} restored");
        } else {
            println!("Conflict {id} resolved");
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn holds(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let body = call(paths, "GET", "/v1/sync/holds", None).await?;
    print_result(json, &body, |value| {
        for hold in value
            .get("holds")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "{}  {}  {}",
                hold.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                hold.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
                hold.get("message").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    });
    Ok(0)
}

#[allow(clippy::cognitive_complexity)]
pub(crate) async fn hold(
    paths: &CofferPaths,
    json: bool,
    id: String,
    apply: bool,
    restore: bool,
    allow: bool,
) -> Result<i32, AgentErrorEnvelope> {
    let actions = [(apply, "apply"), (restore, "restore"), (allow, "allow")];
    let selected: Vec<&str> = actions
        .into_iter()
        .filter(|(flag, _)| *flag)
        .map(|(_, name)| name)
        .collect();
    if selected.len() != 1 {
        return Err(envelope(
            "invalid_arguments",
            "Pass exactly one of --apply, --restore or --allow".to_owned(),
            "Example: `coffer sync hold <id> --apply`",
        ));
    }
    let action = selected.first().copied().unwrap_or("apply");
    let body = call(
        paths,
        "POST",
        &format!("/v1/sync/holds/{}/{action}", url_escape(&id)),
        Some(json!({})),
    )
    .await?;
    print_result(json, &body, |_| {
        println!("Hold {id} handled with `{action}`")
    });
    Ok(0)
}
