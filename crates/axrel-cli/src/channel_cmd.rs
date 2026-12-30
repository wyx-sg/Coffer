//! CLI handlers for `axrel channel list|add|rm|status|pair|unpair|restart|notify|read-thread`.

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use axrel_ipc::channel::{
    ChannelActionResponse, ChannelListResponse, ChannelNotifyRequest, ChannelReadThreadRequest,
    ChannelStatusResponse, ChannelSummary, PairingIssueResponse,
};
use clap::Subcommand;

use crate::channel_cmd_add::AddOptions;
use crate::sync_cmd::url_escape;
use crate::uds_client;

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
pub enum ChannelCommand {
    /// List configured channels and their health
    List,
    /// Add or update a channel in machine-local channels.toml
    Add {
        name: String,
        #[arg(long = "type", default_value = "telegram")]
        channel_type: String,
        #[command(flatten)]
        options: AddOptions,
    },
    /// Remove a channel and its persisted state
    Rm { target: String },
    /// Show the complete machine-local channel config and revision
    Show { target: String },
    /// Enable one channel
    Enable { target: String },
    /// Disable one channel (keeps config, pairing and history)
    Disable { target: String },
    /// Set one channel config field
    Set {
        target: String,
        field: String,
        value: String,
    },
    /// Show channel status (all channels when TARGET is omitted)
    Status { target: Option<String> },
    /// Issue an 8-character pairing code
    Pair { target: String },
    /// Remove a paired sender (and group peers they added)
    Unpair { target: String, sender_id: String },
    /// Restart a channel runtime
    Restart { target: String },
    /// Send a message to the paired owner's direct chat
    Notify {
        #[arg(long)]
        text: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long = "file")]
        files: Vec<String>,
        /// Approved one-time approval id when attaching local files
        #[arg(long)]
        approval_id: Option<String>,
    },
    /// Read a thread page using the current turn token
    ReadThread {
        #[arg(long)]
        token: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        chat_id: Option<String>,
        #[arg(long)]
        chat_kind: Option<String>,
        #[arg(long)]
        thread_id: Option<String>,
        #[arg(long)]
        before: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
}

async fn call(
    paths: &AxrelPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
    headers: &[(&str, String)],
) -> Result<String, AgentErrorEnvelope> {
    let sock = if matches!(uri, "/v1/channels/notify" | "/v1/channels/read-thread") {
        paths.agent_sock()
    } else {
        paths.admin_sock()
    };
    let (status, text) = uds_client::send_json_with_headers(&sock, method, uri, body, headers)
        .await
        .map_err(crate::uds_error_envelope)?;
    if (200..300).contains(&status) {
        return Ok(text);
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&text) {
        return Err(env);
    }
    Err(envelope(
        "daemon_http_error",
        format!("daemon returned HTTP {status}: {text}"),
        "Run `axrel doctor --json` for diagnostics",
    ))
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

fn emit(body: &str, json: bool) {
    crate::channel_config_cmd::emit_human_or_json(body, json);
}

#[allow(clippy::cognitive_complexity)]
pub async fn run_channel_cmd(
    action: ChannelCommand,
    paths: &AxrelPaths,
    text_output: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        ChannelCommand::List => cmd_list(paths, text_output).await,
        ChannelCommand::Add {
            name,
            channel_type,
            options,
        } => {
            let config = crate::channel_cmd_add::build(name, channel_type, options);
            let payload = serde_json::to_string(&config)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry command"))?;
            let body = call(paths, "POST", "/v1/channels", Some(payload), &[]).await?;
            if text_output {
                println!("{body}");
            } else if let Ok(summary) = serde_json::from_str::<ChannelSummary>(&body) {
                println!(
                    "saved {} ({}) health={}",
                    summary.name,
                    summary.uid,
                    summary.health_state.as_str()
                );
            }
            Ok(())
        }
        ChannelCommand::Rm { target } => {
            let body = call(
                paths,
                "DELETE",
                &format!("/v1/channels/{}", url_escape(&target)),
                None,
                &[],
            )
            .await?;
            if text_output {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<ChannelActionResponse>(&body) {
                println!("{}", resp.detail);
            }
            Ok(())
        }
        ChannelCommand::Show { target } => {
            crate::channel_config_cmd::cmd_show(paths, &target, text_output).await
        }
        ChannelCommand::Enable { target } => {
            crate::channel_config_cmd::cmd_toggle(paths, &target, true, text_output).await
        }
        ChannelCommand::Disable { target } => {
            crate::channel_config_cmd::cmd_toggle(paths, &target, false, text_output).await
        }
        ChannelCommand::Set {
            target,
            field,
            value,
        } => crate::channel_config_cmd::cmd_set(paths, &target, &field, &value, text_output).await,
        ChannelCommand::Status { target } => cmd_status(target, paths, text_output).await,
        ChannelCommand::Pair { target } => {
            let body = call(
                paths,
                "POST",
                &format!("/v1/channels/{}/pair", url_escape(&target)),
                Some("{}".to_owned()),
                &[],
            )
            .await?;
            if text_output {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<PairingIssueResponse>(&body) {
                println!("pairing code: {}", resp.code);
            }
            Ok(())
        }
        ChannelCommand::Unpair { target, sender_id } => {
            let payload = serde_json::json!({"sender_id": sender_id}).to_string();
            let body = call(
                paths,
                "POST",
                &format!("/v1/channels/{}/unpair", url_escape(&target)),
                Some(payload),
                &[],
            )
            .await?;
            if text_output {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<ChannelActionResponse>(&body) {
                println!("{}", resp.detail);
            }
            Ok(())
        }
        ChannelCommand::Restart { target } => {
            let body = call(
                paths,
                "POST",
                &format!("/v1/channels/{}/restart", url_escape(&target)),
                Some("{}".to_owned()),
                &[],
            )
            .await?;
            emit(&body, text_output);
            Ok(())
        }
        ChannelCommand::Notify {
            text,
            title,
            key,
            channel,
            files,
            approval_id,
        } => {
            let payload = serde_json::to_string(&ChannelNotifyRequest {
                text,
                title,
                key,
                channel,
                files,
                approval_id,
            })
            .map_err(|e| envelope("encode_failed", e.to_string(), "Retry command"))?;
            let mut headers: Vec<(&str, String)> = Vec::new();
            if let Ok(token) = std::env::var("AXREL_CHANNEL_TURN_TOKEN")
                && !token.trim().is_empty()
            {
                headers.push(("x-axrel-channel-turn-token", token));
            }
            let body = call(
                paths,
                "POST",
                "/v1/channels/notify",
                Some(payload),
                &headers,
            )
            .await?;
            emit(&body, text_output);
            Ok(())
        }
        ChannelCommand::ReadThread {
            token,
            channel,
            chat_id,
            chat_kind,
            thread_id,
            before,
            limit,
        } => {
            cmd_read_thread(
                ThreadOptions {
                    token,
                    channel,
                    chat_id,
                    chat_kind,
                    thread_id,
                    before,
                    limit,
                },
                paths,
                text_output,
            )
            .await
        }
    }
}

async fn cmd_list(paths: &AxrelPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    let body = call(paths, "GET", "/v1/channels", None, &[]).await?;
    if json {
        println!("{body}");
    } else if let Ok(list) = serde_json::from_str::<ChannelListResponse>(&body) {
        for channel in list.channels {
            println!(
                "{}  [{}]  {}  health={}  owners={}",
                channel.name,
                channel.uid,
                channel.channel_type,
                channel.health_state.as_str(),
                channel.paired_owners
            );
        }
    }
    Ok(())
}

async fn cmd_status(
    target: Option<String>,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let uri = match target {
        Some(target) => format!("/v1/channels/{}/status", url_escape(&target)),
        None => "/v1/channels".to_owned(),
    };
    let body = call(paths, "GET", &uri, None, &[]).await?;
    if json {
        println!("{body}");
        return Ok(());
    }
    if uri.ends_with("/status") {
        if let Ok(status) = serde_json::from_str::<ChannelStatusResponse>(&body) {
            println!(
                "{}  [{}]  health={}  {}",
                status.name,
                status.uid,
                status.health_state.as_str(),
                status.health_detail
            );
            for diagnostic in status.diagnostics {
                println!("diagnostic: {diagnostic}");
            }
        }
    } else if let Ok(list) = serde_json::from_str::<ChannelListResponse>(&body) {
        for channel in list.channels {
            println!(
                "{}  [{}]  health={}  {}",
                channel.name,
                channel.uid,
                channel.health_state.as_str(),
                channel.health_detail
            );
        }
    }
    Ok(())
}

struct ThreadOptions {
    token: Option<String>,
    channel: Option<String>,
    chat_id: Option<String>,
    chat_kind: Option<String>,
    thread_id: Option<String>,
    before: Option<String>,
    limit: Option<usize>,
}

async fn cmd_read_thread(
    options: ThreadOptions,
    paths: &AxrelPaths,
    output_json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let token = options
        .token
        .or_else(|| std::env::var("AXREL_CHANNEL_TURN_TOKEN").ok());
    let payload = serde_json::to_string(&ChannelReadThreadRequest {
        channel: options.channel,
        chat_id: options.chat_id,
        chat_kind: options.chat_kind,
        thread_id: options.thread_id,
        before: options.before,
        limit: options.limit,
        token: None,
    })
    .map_err(|e| envelope("encode_failed", e.to_string(), "Retry command"))?;
    let mut headers: Vec<(&str, String)> = Vec::new();
    if let Some(value) = token.filter(|value| !value.trim().is_empty()) {
        headers.push(("x-axrel-channel-turn-token", value));
    }
    let body = call(
        paths,
        "POST",
        "/v1/channels/read-thread",
        Some(payload),
        &headers,
    )
    .await?;
    emit(&body, output_json);
    Ok(())
}
