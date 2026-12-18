//! Telegram long-poll receive loop, getMe/setMyCommands setup and media download.

use std::time::Duration;

use coffer_domain::channel::{ChannelHealthState, MediaAttachment};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::TelegramAdapter;
use super::parse::dispatch_update;
use coffer_app::channel::ports::AdapterEvent;

#[derive(Debug, Clone)]
pub(super) struct MediaDescriptor {
    pub file_id: String,
    pub filename: String,
    pub mime: String,
    pub kind: String,
}

enum SetupError {
    Rejected(String),
    Network(String),
}

pub(super) async fn run(adapter: &TelegramAdapter, events: mpsc::UnboundedSender<AdapterEvent>) {
    adapter
        .health
        .set(ChannelHealthState::Starting, "starting telegram adapter");
    let mut setup_attempt = 0u32;
    loop {
        adapter
            .health
            .set(ChannelHealthState::Connecting, "connecting to Telegram");
        match setup(adapter).await {
            Ok(()) => break,
            Err(SetupError::Rejected(detail)) => {
                adapter.health.set(ChannelHealthState::Rejected, detail);
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            Err(SetupError::Network(detail)) => {
                adapter.health.set(ChannelHealthState::NetworkError, detail);
                let wait = coffer_domain::channel::backoff_seconds(
                    ChannelHealthState::NetworkError,
                    setup_attempt,
                );
                setup_attempt = setup_attempt.saturating_add(1);
                tokio::time::sleep(Duration::from_secs(wait)).await;
            }
        }
    }
    register_commands(adapter).await;
    poll_loop(adapter, events).await;
}

async fn setup(adapter: &TelegramAdapter) -> Result<(), SetupError> {
    let (status, payload) = adapter
        .post_json("getMe", &json!({}), 10)
        .await
        .map_err(SetupError::Network)?;
    if status == 401
        || status == 404
        || payload.get("error_code").and_then(Value::as_i64) == Some(401)
    {
        return Err(SetupError::Rejected(format!(
            "telegram rejected the bot token (HTTP {status})"
        )));
    }
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(SetupError::Network(format!(
            "telegram getMe failed (HTTP {status}): {}",
            payload
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
        )));
    }
    let result = payload.get("result").cloned().unwrap_or(Value::Null);
    let id = result.get("id").and_then(Value::as_i64).unwrap_or(0);
    let username = result
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let can_read = result
        .get("can_read_all_group_messages")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Ok(mut guard) = adapter.bot.lock() {
        *guard = super::BotInfo {
            id,
            username: username.clone(),
            ready: true,
        };
    }
    let mut diagnostics = Vec::new();
    if !adapter.config.require_mention && !can_read {
        diagnostics.push(
            "require_mention=false but Telegram privacy mode is on: the bot only receives commands and @mentions"
                .to_owned(),
        );
    }
    adapter.health.set_diagnostics(diagnostics);
    adapter
        .health
        .set(ChannelHealthState::Connected, "Telegram bot connected");
    Ok(())
}

async fn register_commands(adapter: &TelegramAdapter) {
    let dm_en = vec![
        json!({"command": "new", "description": "Start a new conversation"}),
        json!({"command": "stop", "description": "Stop the running turn"}),
        json!({"command": "status", "description": "Show session status"}),
        json!({"command": "help", "description": "Show help"}),
        json!({"command": "model", "description": "Choose the model"}),
        json!({"command": "dir", "description": "List or switch directories"}),
        json!({"command": "resume", "description": "Resume an earlier conversation"}),
        json!({"command": "del", "description": "Withdraw the last bot reply"}),
        json!({"command": "thread", "description": "Open a parallel thread"}),
        json!({"command": "close", "description": "Close the current thread"}),
    ];
    let dm_zh = vec![
        json!({"command": "new", "description": "开始新对话"}),
        json!({"command": "stop", "description": "停止当前回合"}),
        json!({"command": "status", "description": "查看会话状态"}),
        json!({"command": "help", "description": "查看帮助"}),
        json!({"command": "model", "description": "选择模型"}),
        json!({"command": "dir", "description": "查看或切换目录"}),
        json!({"command": "resume", "description": "恢复历史对话"}),
        json!({"command": "del", "description": "撤回上一条回复"}),
        json!({"command": "thread", "description": "开启并行线程"}),
        json!({"command": "close", "description": "关闭当前线程"}),
    ];
    let group_en = vec![
        json!({"command": "new", "description": "Start a new conversation"}),
        json!({"command": "stop", "description": "Stop the running turn"}),
        json!({"command": "del", "description": "Withdraw the last bot reply"}),
        json!({"command": "help", "description": "Show help"}),
    ];
    let group_zh = vec![
        json!({"command": "new", "description": "开始新对话"}),
        json!({"command": "stop", "description": "停止当前回合"}),
        json!({"command": "del", "description": "撤回上一条回复"}),
        json!({"command": "help", "description": "查看帮助"}),
    ];
    let scopes = [
        (json!({"type": "all_private_chats"}), "", dm_en),
        (json!({"type": "all_private_chats"}), "zh", dm_zh),
        (json!({"type": "all_group_chats"}), "", group_en),
        (json!({"type": "all_group_chats"}), "zh", group_zh),
    ];
    for (scope, language, commands) in scopes {
        let body = json!({"commands": commands, "scope": scope, "language_code": language});
        let _ = adapter.post_json("setMyCommands", &body, 10).await;
    }
}

async fn poll_loop(adapter: &TelegramAdapter, events: mpsc::UnboundedSender<AdapterEvent>) {
    let mut attempt = 0u32;
    loop {
        let offset = adapter.current_offset();
        let body = json!({
            "timeout": 30,
            "offset": offset,
            "limit": 100,
            "allowed_updates": ["message", "edited_message", "callback_query", "my_chat_member"]
        });
        let result = adapter.post_json("getUpdates", &body, 45).await;
        let (status, payload) = match result {
            Ok(pair) => pair,
            Err(detail) => {
                adapter.health.set(ChannelHealthState::NetworkError, detail);
                let wait = coffer_domain::channel::backoff_seconds(
                    ChannelHealthState::NetworkError,
                    attempt,
                );
                attempt = attempt.saturating_add(1);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
        };
        if status == 401 || status == 404 {
            adapter.health.set(
                ChannelHealthState::Rejected,
                format!("telegram rejected the bot token (HTTP {status})"),
            );
            tokio::time::sleep(Duration::from_secs(30)).await;
            continue;
        }
        if status == 409 {
            adapter.health.set(
                ChannelHealthState::Kicked,
                "Telegram returned HTTP 409 Conflict: another poller is using this bot token",
            );
            tokio::time::sleep(Duration::from_secs(60)).await;
            continue;
        }
        if status == 429 {
            let retry_after = payload
                .get("parameters")
                .and_then(|params| params.get("retry_after"))
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 3600);
            adapter.health.set(
                ChannelHealthState::NetworkError,
                format!("telegram rate limited (HTTP 429); retrying in {retry_after}s"),
            );
            tokio::time::sleep(Duration::from_secs(retry_after)).await;
            continue;
        }
        if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
            let detail = format!(
                "telegram getUpdates failed (HTTP {status}): {}",
                payload
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            );
            adapter.health.set(ChannelHealthState::NetworkError, detail);
            let wait =
                coffer_domain::channel::backoff_seconds(ChannelHealthState::NetworkError, attempt);
            attempt = attempt.saturating_add(1);
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }
        attempt = 0;
        adapter
            .health
            .set(ChannelHealthState::Connected, "Telegram bot connected");
        if let Some(updates) = payload.get("result").and_then(Value::as_array) {
            for update in updates {
                let Some(update_id) = update.get("update_id").and_then(Value::as_i64) else {
                    continue;
                };
                dispatch_update(adapter, update, &events).await;
                if let Some(db) = &adapter.db {
                    let _ = db.save_poll_offset(&adapter.config.uid, update_id);
                }
                adapter.set_next_update(update_id.saturating_add(1));
            }
        }
    }
}

pub(super) async fn download_file(
    adapter: &TelegramAdapter,
    descriptor: &MediaDescriptor,
    message_id: &str,
    idx: usize,
) -> Option<MediaAttachment> {
    let body = json!({"file_id": descriptor.file_id});
    let (status, payload) = adapter.post_json("getFile", &body, 15).await.ok()?;
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let file_path = payload
        .get("result")
        .and_then(|r| r.get("file_path"))
        .and_then(Value::as_str)?
        .trim_start_matches('/')
        .to_owned();
    let url = format!(
        "{}/file/bot{}/{}",
        adapter.base_url, adapter.token, file_path
    );
    let mut response = adapter
        .client
        .get(&url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let max_bytes = coffer_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES;
    if response.content_length().is_some_and(|len| len > max_bytes) {
        return None;
    }
    let mut bytes: Vec<u8> = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if (bytes.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                    return None;
                }
                bytes.extend_from_slice(chunk.as_ref());
            }
            Ok(None) => break,
            Err(_) => return None,
        }
    }
    if std::fs::create_dir_all(&adapter.media_dir).is_err() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ =
            std::fs::set_permissions(&adapter.media_dir, std::fs::Permissions::from_mode(0o700));
    }
    let filename = sanitize_filename(&descriptor.filename);
    let stored_name = format!("{}-{}-{}", sanitize_filename(message_id), idx, filename);
    let target = adapter.media_dir.join(&stored_name);
    tokio::fs::write(&target, &bytes).await.ok()?;
    Some(MediaAttachment {
        path: target.display().to_string(),
        filename,
        mime: descriptor.mime.clone(),
        kind: descriptor.kind.clone(),
    })
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("file");
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file.bin".to_owned()
    } else {
        cleaned.chars().take(80).collect()
    }
}
