//! Telegram Update parsing into channel-domain envelopes.

use coffer_domain::channel::{
    ChatKind, InboundCallback, InboundLifecycle, InboundMessage, LifecycleKind,
};
use serde_json::Value;
use tokio::sync::mpsc;

use coffer_app::channel::ports::ChannelAdapter;

use super::TelegramAdapter;
use super::poll::{MediaDescriptor, download_file};
use coffer_app::channel::ports::AdapterEvent;

pub(super) async fn dispatch_update(
    adapter: &TelegramAdapter,
    update: &Value,
    events: &mpsc::UnboundedSender<AdapterEvent>,
) {
    if let Some(message) = update.get("message") {
        if let Some((album_id, event)) = parse_message(adapter, message).await {
            if let Some(album_id) = album_id {
                let is_first = match adapter.pending_albums.lock() {
                    Ok(mut guard) => {
                        let entry = guard.entry(album_id.clone()).or_default();
                        entry.push(event);
                        entry.len() == 1
                    }
                    Err(_) => false,
                };
                if is_first {
                    let albums = std::sync::Arc::clone(&adapter.pending_albums);
                    let sender = events.clone();
                    let group_id = album_id;
                    tokio::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                        let drained = albums
                            .lock()
                            .ok()
                            .and_then(|mut guard| guard.remove(&group_id));
                        let Some(items) = drained else {
                            return;
                        };
                        let Some(mut merged) = items.first().cloned() else {
                            return;
                        };
                        for item in items.iter().skip(1) {
                            merged.attachments.extend(item.attachments.clone());
                            if merged.text.trim().is_empty() {
                                merged.text = item.text.clone();
                            }
                            merged.forwarded_texts.extend(item.forwarded_texts.clone());
                        }
                        let _ = sender.send(AdapterEvent::Message(merged));
                    });
                }
            } else {
                let _ = events.send(AdapterEvent::Message(event));
            }
        }
    } else if let Some(callback) = update.get("callback_query") {
        if let Some(event) = parse_callback(adapter, callback).await {
            let _ = events.send(AdapterEvent::Callback(event));
        }
    } else if let Some(member) = update.get("my_chat_member") {
        if let Some(event) = parse_membership(adapter, member) {
            let _ = events.send(AdapterEvent::Lifecycle(event));
        }
    }
}

async fn parse_message(
    adapter: &TelegramAdapter,
    message: &Value,
) -> Option<(Option<String>, InboundMessage)> {
    let from = message.get("from")?;
    if from.get("is_bot").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let chat = message.get("chat")?;
    let chat_id = value_id(chat.get("id")?)?;
    let chat_type = chat
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("private");
    let chat_kind = if chat_type == "private" {
        ChatKind::Direct
    } else {
        ChatKind::Group
    };
    let sender_id = value_id(from.get("id")?)?;
    let username = from
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let first_name = from.get("first_name").and_then(Value::as_str).unwrap_or("");
    let sender_display = if username.is_empty() {
        first_name.to_owned()
    } else {
        format!("@{username}")
    };
    let message_id = message
        .get("message_id")
        .and_then(Value::as_i64)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let thread_id = message
        .get("message_thread_id")
        .and_then(Value::as_i64)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let mut text = message
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| message.get("caption").and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();

    let bot = adapter.bot_info();
    let mentions_bot = detect_mention(message, &text, &bot.username);
    let is_reply_to_bot = message
        .get("reply_to_message")
        .and_then(|r| r.get("from"))
        .and_then(|f| f.get("id"))
        .and_then(Value::as_i64)
        == Some(bot.id);
    let addressed = chat_kind == ChatKind::Direct || mentions_bot || is_reply_to_bot;
    let quoted_message_id = message
        .get("reply_to_message")
        .and_then(|r| r.get("message_id"))
        .and_then(Value::as_i64)
        .map(|v| v.to_string())
        .unwrap_or_default();
    let quoted_text = message
        .get("reply_to_message")
        .and_then(|r| {
            r.get("text")
                .and_then(Value::as_str)
                .or_else(|| r.get("caption").and_then(Value::as_str))
        })
        .unwrap_or("")
        .to_owned();
    let is_forward = message.get("forward_origin").is_some()
        || message.get("forward_from").is_some()
        || message.get("forward_date").is_some();

    let descriptors = media_descriptors(message);
    let is_voice = descriptors
        .iter()
        .any(|d| d.kind == "voice" || d.kind == "audio");
    let mut attachments = Vec::new();
    for (idx, descriptor) in descriptors.iter().enumerate() {
        if let Some(att) = download_file(adapter, descriptor, &message_id, idx).await {
            attachments.push(att);
        }
    }
    if text.trim().is_empty() && !attachments.is_empty() {
        text = attachments
            .iter()
            .map(|a| format!("[{}] {}", a.kind, a.filename))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let sender_mention_id = sender_id.clone();
    let album_id = message
        .get("media_group_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Some((
        album_id,
        InboundMessage {
            channel_uid: adapter.channel_uid().to_owned(),
            chat_id,
            chat_kind,
            sender_id,
            sender_display,
            sender_mention_id,
            sender_mention_email: String::new(),
            text,
            platform_message_id: message_id,
            thread_id,
            addressed,
            quoted_message_id,
            quoted_text,
            forwarded_texts: Vec::new(),
            attachments,
            is_forward,
            is_voice,
            timestamp: message
                .get("date")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
        },
    ))
}

fn detect_mention(message: &Value, text: &str, bot_username: &str) -> bool {
    if !bot_username.is_empty()
        && text
            .to_lowercase()
            .contains(&format!("@{bot_username}").to_lowercase())
    {
        return true;
    }
    let Some(entities) = message.get("entities").and_then(Value::as_array) else {
        return false;
    };
    let chars: Vec<char> = text.chars().collect();
    for entity in entities {
        if entity.get("type").and_then(Value::as_str) != Some("mention") {
            continue;
        }
        let offset = entity.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let length = entity.get("length").and_then(Value::as_u64).unwrap_or(0) as usize;
        let slice: String = chars.iter().skip(offset).take(length).collect();
        if !bot_username.is_empty()
            && slice
                .trim_start_matches('@')
                .eq_ignore_ascii_case(bot_username)
        {
            return true;
        }
    }
    false
}

fn media_descriptors(message: &Value) -> Vec<MediaDescriptor> {
    let mut out = Vec::new();
    if let Some(photos) = message.get("photo").and_then(Value::as_array) {
        if let Some(last) = photos.last() {
            if let Some(file_id) = last.get("file_id").and_then(Value::as_str) {
                out.push(MediaDescriptor {
                    file_id: file_id.to_owned(),
                    filename: "photo.jpg".to_owned(),
                    mime: "image/jpeg".to_owned(),
                    kind: "photo".to_owned(),
                });
            }
        }
    }
    if let Some(doc) = message.get("document") {
        if let Some(file_id) = doc.get("file_id").and_then(Value::as_str) {
            out.push(MediaDescriptor {
                file_id: file_id.to_owned(),
                filename: doc
                    .get("file_name")
                    .and_then(Value::as_str)
                    .unwrap_or("document.bin")
                    .to_owned(),
                mime: doc
                    .get("mime_type")
                    .and_then(Value::as_str)
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
                kind: "document".to_owned(),
            });
        }
    }
    for (field, kind, mime) in [
        ("voice", "voice", "audio/ogg"),
        ("audio", "audio", "audio/mpeg"),
    ] {
        if let Some(item) = message.get(field) {
            if let Some(file_id) = item.get("file_id").and_then(Value::as_str) {
                let filename =
                    item.get("file_name")
                        .and_then(Value::as_str)
                        .unwrap_or(if kind == "voice" {
                            "voice.ogg"
                        } else {
                            "audio.mp3"
                        });
                out.push(MediaDescriptor {
                    file_id: file_id.to_owned(),
                    filename: filename.to_owned(),
                    mime: mime.to_owned(),
                    kind: kind.to_owned(),
                });
            }
        }
    }
    out
}

async fn parse_callback(adapter: &TelegramAdapter, callback: &Value) -> Option<InboundCallback> {
    let from = callback.get("from")?;
    let message = callback.get("message")?;
    let chat = message.get("chat")?;
    let callback_id = callback.get("id").and_then(Value::as_str).unwrap_or("");
    if !callback_id.is_empty() {
        let _ = super::send::answer_callback(adapter, callback_id).await;
    }
    let chat_type = chat
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("private");
    let chat_kind = if chat_type == "private" {
        ChatKind::Direct
    } else {
        ChatKind::Group
    };
    let username = from.get("username").and_then(Value::as_str).unwrap_or("");
    let first_name = from.get("first_name").and_then(Value::as_str).unwrap_or("");
    let sender_display = if username.is_empty() {
        first_name.to_owned()
    } else {
        format!("@{username}")
    };
    Some(InboundCallback {
        channel_uid: adapter.channel_uid().to_owned(),
        chat_id: value_id(chat.get("id")?)?,
        chat_kind,
        sender_id: value_id(from.get("id")?)?,
        sender_display,
        sender_mention_id: username.to_owned(),
        data: callback
            .get("data")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        platform_message_id: message
            .get("message_id")
            .and_then(Value::as_i64)
            .map(|v| v.to_string())
            .unwrap_or_default(),
        thread_id: message
            .get("message_thread_id")
            .and_then(Value::as_i64)
            .map(|v| v.to_string())
            .unwrap_or_default(),
    })
}

fn parse_membership(adapter: &TelegramAdapter, member: &Value) -> Option<InboundLifecycle> {
    let status = member
        .get("new_chat_member")
        .and_then(|m| m.get("status"))
        .and_then(Value::as_str)?;
    if status != "left" && status != "kicked" {
        return None;
    }
    let chat_id = member
        .get("chat")
        .and_then(|c| c.get("id"))
        .and_then(value_id)?;
    let actor = member
        .get("new_chat_member")
        .and_then(|m| m.get("user"))
        .and_then(|u| u.get("username"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Some(InboundLifecycle {
        channel_uid: adapter.channel_uid().to_owned(),
        chat_id,
        kind: LifecycleKind::RemovedFromGroup,
        actor_display: actor,
    })
}

fn value_id(value: &Value) -> Option<String> {
    if let Some(n) = value.as_i64() {
        return Some(n.to_string());
    }
    value.as_str().map(str::to_owned)
}
