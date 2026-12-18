//! CLI handlers for `coffer sync` (Git transport + Coffer policy via daemon APIs).

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;
use serde_json::Value;

use crate::uds_client;

#[derive(Subcommand)]
pub enum SyncCommand {
    /// Show sync status, needs-you items and not-synced files
    Status,
    /// Run one sync round now
    Now {
        #[arg(long)]
        dry_run: bool,
    },
    /// Pause automatic sync (indefinitely or with --for 1h)
    Pause {
        #[arg(long = "for")]
        for_window: Option<String>,
    },
    /// Resume automatic sync
    Resume,
    /// List synced commits
    History {
        path: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Show one commit's changed files and execution-surface flags
    Show { sha: String },
    /// List unresolved conflicts
    Conflicts,
    /// Resolve a conflict (keep | other | edited | delete) or undo a recent "other"
    Resolve {
        id: String,
        #[arg(long)]
        keep: bool,
        #[arg(long)]
        other: bool,
        #[arg(long)]
        edited: bool,
        #[arg(long)]
        delete: bool,
        #[arg(long)]
        undo: bool,
        #[arg(long)]
        expected_head: Option<String>,
    },
    /// List holds (plaintext secrets, deletion breakers)
    Holds,
    /// Apply a hold action (apply | restore | allow)
    Hold {
        id: String,
        #[arg(long)]
        apply: bool,
        #[arg(long)]
        restore: bool,
        #[arg(long)]
        allow: bool,
    },
    /// Preview or restore vault files from a past commit (forward-only)
    Restore {
        sha: String,
        paths: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// List known machines synced to this vault
    Machines,
    /// Rename this Mac or forget another machine
    Machine {
        #[command(subcommand)]
        action: SyncMachineCommand,
    },
    /// Check, set or clear the Git remote
    Remote {
        #[command(subcommand)]
        action: SyncRemoteCommand,
    },
    /// Preview or join an existing Coffer vault from a Git remote
    Join {
        url: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, conflicts_with = "use_synced")]
        keep_local: bool,
        #[arg(long)]
        use_synced: bool,
    },
    /// Read-only plaintext secret scan of the vault
    Scan {
        #[arg(long)]
        history: bool,
    },
    /// Request pairing with another Mac (or list/consume keyshares)
    Pair {
        #[arg(long)]
        list: bool,
        #[arg(long)]
        consume: bool,
    },
    /// Approve a pairing request and share the vault key with a 6-digit SAS check
    Approve { id: String },
    /// Rotate the vault master key and re-encrypt all local secrets
    RotateKey,
}

#[derive(Subcommand)]
pub enum SyncMachineCommand {
    /// Rename this Mac
    Rename { name: String },
    /// Remove another machine's descriptor
    Forget { id: String },
}

#[derive(Subcommand)]
pub enum SyncRemoteCommand {
    /// Check reachability, auth and repository kind for a remote URL
    Check { url: String },
    /// Start syncing this Mac to an empty remote (or same vault)
    Set { url: String },
    /// Stop syncing on this Mac (vault and history remain)
    Unset,
}

pub(crate) fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

pub(crate) fn from_body(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `coffer doctor --json`",
        )
    })
}

pub(crate) async fn call(
    paths: &CofferPaths,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> Result<String, AgentErrorEnvelope> {
    let payload = body.map(|value| value.to_string());
    match uds_client::send_json(&paths.daemon_sock(), method, uri, payload).await {
        Ok((code, text)) if (200..300).contains(&code) => Ok(text),
        Ok((code, text)) => Err(from_body(code, &text)),
        Err(err) => Err(envelope(
            "daemon_unreachable",
            err.to_string(),
            "Start Coffer.app or run `coffer daemon` first",
        )),
    }
}

pub(crate) fn print_result(json: bool, body: &str, human: impl FnOnce(&Value)) {
    if json {
        println!("{body}");
        return;
    }
    let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    human(&value);
}

pub(crate) fn parse_duration_seconds(raw: &str) -> Result<i64, AgentErrorEnvelope> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let (digits, multiplier) = if let Some(v) = trimmed.strip_suffix('d') {
        (v, 86_400)
    } else if let Some(v) = trimmed.strip_suffix('h') {
        (v, 3_600)
    } else if let Some(v) = trimmed.strip_suffix('m') {
        (v, 60)
    } else if let Some(v) = trimmed.strip_suffix('s') {
        (v, 1)
    } else {
        (trimmed.as_str(), 60)
    };
    let amount = digits.trim().parse::<i64>().map_err(|_| {
        envelope(
            "invalid_duration",
            format!("Invalid duration: {raw}"),
            "Use a value like `1h`, `30m` or `1d`",
        )
    })?;
    if amount <= 0 {
        return Err(envelope(
            "invalid_duration",
            "Duration must be positive".to_owned(),
            "Use a value like `1h`, `30m` or `1d`",
        ));
    }
    Ok(amount.saturating_mul(multiplier))
}

pub(crate) fn url_escape(raw: &str) -> String {
    raw.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[allow(clippy::cognitive_complexity)]
pub async fn run_sync_cmd(
    action: SyncCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<i32, AgentErrorEnvelope> {
    match action {
        SyncCommand::Status => crate::sync_cmd_local::status(paths, json).await,
        SyncCommand::Now { dry_run } => crate::sync_cmd_local::now(paths, json, dry_run).await,
        SyncCommand::Pause { for_window } => {
            crate::sync_cmd_local::pause(paths, json, for_window).await
        }
        SyncCommand::Resume => crate::sync_cmd_local::resume(paths, json).await,
        SyncCommand::History { path, limit } => {
            crate::sync_cmd_local::history(paths, json, path, limit).await
        }
        SyncCommand::Show { sha } => crate::sync_cmd_local::show(paths, json, sha).await,
        SyncCommand::Conflicts => crate::sync_cmd_local::conflicts(paths, json).await,
        SyncCommand::Resolve {
            id,
            keep,
            other,
            edited,
            delete,
            undo,
            expected_head,
        } => {
            crate::sync_cmd_local::resolve(
                paths,
                json,
                id,
                keep,
                other,
                edited,
                delete,
                undo,
                expected_head,
            )
            .await
        }
        SyncCommand::Holds => crate::sync_cmd_local::holds(paths, json).await,
        SyncCommand::Hold {
            id,
            apply,
            restore,
            allow,
        } => crate::sync_cmd_local::hold(paths, json, id, apply, restore, allow).await,
        SyncCommand::Restore {
            sha,
            paths: restore_paths,
            dry_run,
        } => crate::sync_cmd_extra::restore(paths, json, sha, restore_paths, dry_run).await,
        SyncCommand::Machines => crate::sync_cmd_extra::machines(paths, json).await,
        SyncCommand::Machine { action } => {
            crate::sync_cmd_extra::machine(paths, json, action).await
        }
        SyncCommand::Remote { action } => crate::sync_cmd_extra::remote(paths, json, action).await,
        SyncCommand::Join {
            url,
            dry_run,
            keep_local,
            use_synced,
        } => crate::sync_cmd_extra::join(paths, json, url, dry_run, keep_local, use_synced).await,
        SyncCommand::Scan { history } => crate::sync_cmd_extra::scan(paths, json, history).await,
        SyncCommand::Pair { list, consume } => {
            crate::sync_pair_cmd::pair(paths, json, list, consume).await
        }
        SyncCommand::Approve { id } => crate::sync_pair_cmd::approve(paths, json, id).await,
        SyncCommand::RotateKey => crate::sync_pair_cmd::rotate_key(paths, json).await,
    }
}
