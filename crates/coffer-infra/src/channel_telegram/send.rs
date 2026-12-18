//! Telegram outbound calls: rendered text, cards, typing, reactions, topics and
//! multipart media uploads.

use std::time::Duration;

use coffer_domain::channel::render_telegram_pieces;
use coffer_domain::channel::{ChoiceButton, SentMessage};
use serde_json::{Value, json};

use super::TelegramAdapter;

const ALLOWED_REACTIONS: [&str; 5] = ["👀", "👨‍💻", "👌", "😢", "🤷"];

fn escape_header_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\r' | '\n' => {}
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out
}

pub(super) fn render_keyboard(buttons: &[ChoiceButton]) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    for button in buttons {
        let cell = json!({"text": button.label, "callback_data": button.value});
        if button.own_row {
            if !current.is_empty() {
                rows.push(Value::Array(std::mem::take(&mut current)));
            }
            rows.push(Value::Array(vec![cell]));
        } else {
            current.push(cell);
            if current.len() >= 2 {
                rows.push(Value::Array(std::mem::take(&mut current)));
            }
        }
    }
    if !current.is_empty() {
        rows.push(Value::Array(current));
    }
    json!({"inline_keyboard": rows})
}

fn parse_i64(value: &str, name: &str) -> Result<i64, String> {
    value
        .trim()
        .parse::<i64>()
        .map_err(|_| format!("invalid Telegram {name}: {value}"))
}

pub(super) async fn send_text(
    adapter: &TelegramAdapter,
    chat_id: &str,
    thread_id: &str,
    markdown: &str,
    buttons: Option<Vec<ChoiceButton>>,
    reply_to: Option<&str>,
) -> Result<SentMessage, String> {
    let pieces = render_telegram_pieces(markdown);
    let total = pieces.len();
    let mut ids = Vec::with_capacity(total);
    for (idx, piece) in pieces.into_iter().enumerate() {
        let mut body = json!({
            "chat_id": parse_i64(chat_id, "chat_id")?,
            "text": piece,
            "parse_mode": "HTML",
            "disable_notification": idx > 0,
        });
        if !thread_id.is_empty() {
            if let Ok(thread) = thread_id.parse::<i64>() {
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("message_thread_id".to_owned(), json!(thread));
                }
            }
        }
        if idx == 0 {
            if let Some(reply) = reply_to {
                if let Ok(reply_id) = reply.parse::<i64>() {
                    if let Some(obj) = body.as_object_mut() {
                        obj.insert("reply_to_message_id".to_owned(), json!(reply_id));
                    }
                }
            }
        }
        if idx + 1 == total {
            if let Some(buttons) = &buttons {
                if let Some(obj) = body.as_object_mut() {
                    obj.insert("reply_markup".to_owned(), render_keyboard(buttons));
                }
            }
        }
        let (status, payload) = adapter.post_json("sendMessage", &body, 30).await?;
        let payload = if status == 400 && is_entity_error(&payload) {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("parse_mode");
            }
            let (retry_status, retry_payload) = adapter.post_json("sendMessage", &body, 30).await?;
            if retry_status == 200 {
                retry_payload
            } else {
                payload
            }
        } else {
            payload
        };
        if payload.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(adapter.sanitize(&format!(
                "telegram sendMessage failed (HTTP {status}): {}",
                payload
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            )));
        }
        let message_id = payload
            .get("result")
            .and_then(|r| r.get("message_id"))
            .and_then(Value::as_i64)
            .map(|v| v.to_string())
            .unwrap_or_default();
        ids.push(message_id);
    }
    let last = ids.last().cloned().unwrap_or_default();
    Ok(SentMessage {
        message_id: last,
        message_ids: ids,
    })
}

fn is_entity_error(payload: &Value) -> bool {
    let description = payload
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    description.contains("entities") || description.contains("parse")
}

pub(super) async fn answer_callback(
    adapter: &TelegramAdapter,
    callback_id: &str,
) -> Result<(), String> {
    let body = json!({"callback_query_id": callback_id});
    let (status, payload) = adapter.post_json("answerCallbackQuery", &body, 10).await?;
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(adapter.sanitize(&format!("answerCallbackQuery failed (HTTP {status})")));
    }
    Ok(())
}

pub(super) async fn update_card(
    adapter: &TelegramAdapter,
    chat_id: &str,
    message_id: &str,
    markdown: &str,
    buttons: Vec<ChoiceButton>,
) -> Result<(), String> {
    let text = coffer_domain::channel::markdown_to_telegram_html(markdown);
    let body = json!({
        "chat_id": parse_i64(chat_id, "chat_id")?,
        "message_id": parse_i64(message_id, "message_id")?,
        "text": text,
        "parse_mode": "HTML",
        "reply_markup": render_keyboard(&buttons),
    });
    let (status, payload) = adapter.post_json("editMessageText", &body, 20).await?;
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(adapter.sanitize(&format!(
            "telegram editMessageText failed (HTTP {status}): {}",
            payload
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
        )));
    }
    Ok(())
}

pub(super) async fn send_typing(
    adapter: &TelegramAdapter,
    chat_id: &str,
    _thread_id: &str,
    _chat_kind: &str,
) -> Result<(), String> {
    let body = json!({
        "chat_id": parse_i64(chat_id, "chat_id")?,
        "action": "typing",
    });
    let _ = adapter.post_json("sendChatAction", &body, 10).await?;
    Ok(())
}

pub(super) async fn set_reaction(
    adapter: &TelegramAdapter,
    chat_id: &str,
    message_id: &str,
    emoji: &str,
) -> Result<(), String> {
    if !ALLOWED_REACTIONS.contains(&emoji) {
        return Err(format!("emoji is not an allowed reaction: {emoji}"));
    }
    let body = json!({
        "chat_id": parse_i64(chat_id, "chat_id")?,
        "message_id": parse_i64(message_id, "message_id")?,
        "reaction": [{"type": "emoji", "emoji": emoji}],
    });
    let (status, _) = adapter.post_json("setMessageReaction", &body, 10).await?;
    if status != 200 {
        return Err(adapter.sanitize(&format!("setMessageReaction failed (HTTP {status})")));
    }
    Ok(())
}

pub(super) async fn delete_message(
    adapter: &TelegramAdapter,
    chat_id: &str,
    message_id: &str,
) -> Result<(), String> {
    let body = json!({
        "chat_id": parse_i64(chat_id, "chat_id")?,
        "message_id": parse_i64(message_id, "message_id")?,
    });
    let (status, payload) = adapter.post_json("deleteMessage", &body, 10).await?;
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(adapter.sanitize("telegram deleteMessage failed"));
    }
    Ok(())
}

pub(super) async fn create_topic(
    adapter: &TelegramAdapter,
    chat_id: &str,
    title: &str,
) -> Result<String, String> {
    let body = json!({
        "chat_id": parse_i64(chat_id, "chat_id")?,
        "name": title,
    });
    let (status, payload) = adapter.post_json("createForumTopic", &body, 10).await?;
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        let detail = payload
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(adapter.sanitize(&format!(
            "Telegram refused createForumTopic (enable Threaded Mode in BotFather): {detail}"
        )));
    }
    let thread_id = payload
        .get("result")
        .and_then(|r| r.get("message_thread_id"))
        .and_then(Value::as_i64)
        .map(|v| v.to_string())
        .ok_or_else(|| "telegram createForumTopic returned no message_thread_id".to_owned())?;
    Ok(thread_id)
}

pub(super) async fn send_media(
    adapter: &TelegramAdapter,
    chat_id: &str,
    thread_id: &str,
    path: &str,
    caption: Option<&str>,
    as_photo: bool,
) -> Result<SentMessage, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    if metadata.len() > coffer_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES {
        return Err(format!("file exceeds 50MB limit: {path}"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let filename = escape_header_value(path.rsplit('/').next().unwrap_or("file.bin"));
    let field = if as_photo { "photo" } else { "document" };
    let method = if as_photo {
        "sendPhoto"
    } else {
        "sendDocument"
    };
    let boundary = format!(
        "----coffer{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let mut body: Vec<u8> = Vec::new();
    for (name, value) in [
        ("chat_id", chat_id.to_owned()),
        (
            "message_thread_id",
            if thread_id.is_empty() {
                String::new()
            } else {
                thread_id.to_owned()
            },
        ),
        ("caption", caption.unwrap_or("").to_owned()),
    ] {
        if value.is_empty() && name != "chat_id" && name != "caption" {
            continue;
        }
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n",
                escape_header_value(name)
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
            escape_header_value(field)
        )
        .as_bytes(),
    );
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = adapter
        .client
        .post(adapter.api_url(method))
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .map_err(|e| adapter.sanitize(&format!("telegram {method} failed: {e}")))?;
    let status = response.status().as_u16();
    let payload = response.json::<Value>().await.unwrap_or(Value::Null);
    if status != 200 || payload.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(adapter.sanitize(&format!(
            "telegram {method} failed (HTTP {status}): {}",
            payload
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
        )));
    }
    let message_id = payload
        .get("result")
        .and_then(|r| r.get("message_id"))
        .and_then(Value::as_i64)
        .map(|v| v.to_string())
        .unwrap_or_default();
    Ok(SentMessage::single(message_id))
}
