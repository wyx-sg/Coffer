//! SeaTalk event-envelope parsing into channel-domain envelopes.

use std::path::PathBuf;

use coffer_app::channel::ports::AdapterEvent;
use coffer_domain::channel::{
    ChatKind, InboundCallback, InboundLifecycle, InboundMessage, LifecycleKind, MediaAttachment,
};
use serde_json::Value;

use crate::SeaTalkAdapter;
use crate::history::{fetch_quoted_text, flatten_forwarded_texts};
use crate::json_str;
use crate::transport::download_file_to;

pub(crate) async fn parse_envelope(
    adapter: &SeaTalkAdapter,
    envelope: &Value,
) -> Option<AdapterEvent> {
    let event_type = envelope.get("event_type").and_then(Value::as_str)?;
    let event = envelope.get("event")?;
    let timestamp = envelope
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    match event_type {
        "message_from_bot_subscriber" => {
            let message = build_message(adapter, event, ChatKind::Direct, timestamp).await?;
            Some(AdapterEvent::Message(message))
        }
        "new_mentioned_message_received_from_group_chat" => {
            let message = build_message(adapter, event, ChatKind::Group, timestamp).await?;
            Some(AdapterEvent::Message(message))
        }
        "interactive_message_click" => build_callback(adapter, event).map(AdapterEvent::Callback),
        "bot_removed_from_group_chat" => {
            let remover = event.get("remover").cloned().unwrap_or(Value::Null);
            let actor = first_non_empty(&[
                json_str(&remover, &["email"]),
                json_str(&remover, &["seatalk_id"]),
            ]);
            Some(AdapterEvent::Lifecycle(InboundLifecycle {
                channel_uid: adapter.channel_uid_static().to_owned(),
                chat_id: json_str(event, &["group_id"]),
                kind: LifecycleKind::RemovedFromGroup,
                actor_display: actor,
            }))
        }
        "group_chat_converted_to_external_group" => {
            Some(AdapterEvent::Lifecycle(InboundLifecycle {
                channel_uid: adapter.channel_uid_static().to_owned(),
                chat_id: json_str(event, &["group_id"]),
                kind: LifecycleKind::GroupBecameExternal,
                actor_display: String::new(),
            }))
        }
        _ => None,
    }
}

async fn build_message(
    adapter: &SeaTalkAdapter,
    event: &Value,
    chat_kind: ChatKind,
    timestamp: i64,
) -> Option<InboundMessage> {
    let message = event.get("message")?;
    let (chat_id, sender_id, sender_display, sender_mention_id, sender_mention_email) =
        match chat_kind {
            ChatKind::Direct => {
                let employee = json_str(event, &["employee_code"]);
                let email = json_str(event, &["email"]);
                let seatalk = json_str(event, &["seatalk_id"]);
                let display = first_non_empty(&[email, seatalk.clone(), employee.clone()]);
                (
                    employee.clone(),
                    employee.clone(),
                    display,
                    if seatalk.is_empty() {
                        employee
                    } else {
                        seatalk
                    },
                    json_str(event, &["email"]),
                )
            }
            ChatKind::Group => {
                let sender = message.get("sender").cloned().unwrap_or(Value::Null);
                let employee = json_str(&sender, &["employee_code"]);
                let email = json_str(&sender, &["email"]);
                let seatalk = json_str(&sender, &["seatalk_id"]);
                let display = first_non_empty(&[email, seatalk.clone(), employee.clone()]);
                (
                    json_str(event, &["group_id"]),
                    employee.clone(),
                    display,
                    if seatalk.is_empty() {
                        employee
                    } else {
                        seatalk
                    },
                    json_str(&sender, &["email"]),
                )
            }
        };
    let tag = message.get("tag").and_then(Value::as_str).unwrap_or("");
    let body = message.get("text").cloned().unwrap_or(Value::Null);
    let mut text = if tag == "text" {
        let content = json_str(&body, &["content"]);
        if content.is_empty() {
            json_str(&body, &["plain_text"])
        } else {
            content
        }
    } else {
        String::new()
    };
    if chat_kind == ChatKind::Group {
        text = strip_mention_tags(&text);
    }
    let is_forward = tag == "combined_forwarded_chat_history";
    let forwarded_texts = if is_forward {
        flatten_forwarded_texts(message)
    } else {
        Vec::new()
    };
    let platform_message_id = json_str(message, &["message_id"]);
    let quoted_message_id = json_str(message, &["quoted_message_id"]);
    let quoted_text = if quoted_message_id.is_empty() {
        String::new()
    } else {
        fetch_quoted_text(adapter, &quoted_message_id)
            .await
            .unwrap_or_default()
    };
    let (attachments, is_voice) = extract_attachments(adapter, message, &platform_message_id).await;
    if text.trim().is_empty() && !attachments.is_empty() && !is_forward {
        text = attachments
            .iter()
            .map(|a| format!("[{}] {}", a.kind, a.filename))
            .collect::<Vec<_>>()
            .join("\n");
    }
    Some(InboundMessage {
        channel_uid: adapter.channel_uid_static().to_owned(),
        chat_id,
        chat_kind,
        sender_id,
        sender_display,
        sender_mention_id,
        sender_mention_email,
        text,
        platform_message_id,
        thread_id: json_str(message, &["thread_id"]),
        addressed: true,
        quoted_message_id,
        quoted_text,
        forwarded_texts,
        attachments,
        is_forward,
        is_voice,
        timestamp,
    })
}

async fn extract_attachments(
    adapter: &SeaTalkAdapter,
    message: &Value,
    message_id: &str,
) -> (Vec<MediaAttachment>, bool) {
    let tag = message.get("tag").and_then(Value::as_str).unwrap_or("");
    let (kind, filename, is_voice) = match tag {
        "image" => ("image", "image.jpg".to_owned(), false),
        "file" => {
            let name = json_str(message, &["file", "filename"]);
            (
                "file",
                if name.is_empty() {
                    "file.bin".to_owned()
                } else {
                    name
                },
                false,
            )
        }
        "audio" | "voice" => ("voice", "voice.ogg".to_owned(), true),
        _ => return (Vec::new(), false),
    };
    let url = json_str(message, &[tag, "content"]);
    if !url.starts_with("https://") {
        return (Vec::new(), is_voice);
    }
    if std::fs::create_dir_all(&adapter.media_dir).is_err() {
        return (Vec::new(), is_voice);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ =
            std::fs::set_permissions(&adapter.media_dir, std::fs::Permissions::from_mode(0o700));
    }
    let safe_name = sanitize_filename(&filename);
    let target: PathBuf = adapter
        .media_dir
        .join(format!("{}-{}", safe_id(message_id), safe_name));
    if download_file_to(adapter, &url, &target).await.is_none() {
        return (Vec::new(), is_voice);
    }
    let mime = match kind {
        "image" => "image/jpeg",
        "voice" => "audio/ogg",
        _ => "application/octet-stream",
    };
    (
        vec![MediaAttachment {
            path: target.display().to_string(),
            filename: safe_name,
            mime: mime.to_owned(),
            kind: kind.to_owned(),
        }],
        is_voice,
    )
}

fn build_callback(adapter: &SeaTalkAdapter, event: &Value) -> Option<InboundCallback> {
    let group_id = json_str(event, &["group_id"]);
    let sender = event.get("sender").cloned().unwrap_or(Value::Null);
    let chat_kind = if group_id.is_empty() {
        ChatKind::Direct
    } else {
        ChatKind::Group
    };
    let employee = first_non_empty(&[
        json_str(&sender, &["employee_code"]),
        json_str(event, &["employee_code"]),
    ]);
    let seatalk = json_str(&sender, &["seatalk_id"]);
    let display = first_non_empty(&[
        json_str(&sender, &["email"]),
        seatalk.clone(),
        employee.clone(),
    ]);
    Some(InboundCallback {
        channel_uid: adapter.channel_uid_static().to_owned(),
        chat_id: if chat_kind == ChatKind::Group {
            group_id
        } else {
            json_str(event, &["employee_code"])
        },
        chat_kind,
        sender_id: employee.clone(),
        sender_display: display,
        sender_mention_id: if seatalk.is_empty() {
            employee
        } else {
            seatalk
        },
        data: json_str(event, &["value"]),
        platform_message_id: json_str(event, &["message_id"]),
        thread_id: json_str(event, &["thread_id"]),
    })
}

fn first_non_empty(candidates: &[String]) -> String {
    candidates
        .iter()
        .find(|value| !value.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

fn strip_mention_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<mention-tag") {
        out.push_str(rest.get(..start).unwrap_or(""));
        let after = rest.get(start..).unwrap_or("");
        if let Some(end) = after.find("/>") {
            rest = after.get(end + 2..).unwrap_or("");
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn sanitize_filename(filename: &str) -> String {
    let base = filename.rsplit('/').next().unwrap_or("file.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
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

fn safe_id(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "msg".to_owned()
    } else {
        cleaned.chars().take(80).collect()
    }
}
