//! SeaTalk thread history and quoted-message lookups.

use coffer_app::channel::ports::ThreadMessageData;
use serde_json::Value;

use crate::SeaTalkAdapter;
use crate::json_str;
use crate::transport::get;

pub(crate) async fn fetch_thread(
    adapter: &SeaTalkAdapter,
    chat_id: &str,
    thread_id: &str,
    chat_kind: &str,
) -> Result<Vec<ThreadMessageData>, String> {
    let (path, chat_param) = if chat_kind == "group" {
        (
            "/messaging/v2/group_chat/get_thread_by_thread_id",
            "group_id",
        )
    } else {
        (
            "/messaging/v2/single_chat/get_thread_by_thread_id",
            "employee_code",
        )
    };
    let mut out: Vec<ThreadMessageData> = Vec::new();
    let mut cursor = String::new();
    for _ in 0..20 {
        let mut params = vec![
            (chat_param.to_owned(), chat_id.to_owned()),
            ("thread_id".to_owned(), thread_id.to_owned()),
            ("page_size".to_owned(), "100".to_owned()),
        ];
        if !cursor.is_empty() {
            params.push(("cursor".to_owned(), cursor.clone()));
        }
        let payload = get(adapter, path, &params).await?;
        if let Some(messages) = payload.get("thread_messages").and_then(Value::as_array) {
            for message in messages {
                out.push(thread_message_from_value(message));
            }
        }
        let next = payload
            .get("next_cursor")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if next.is_empty() {
            break;
        }
        cursor = next;
    }
    Ok(out)
}

fn thread_message_from_value(message: &Value) -> ThreadMessageData {
    let sender = message.get("sender").cloned().unwrap_or(Value::Null);
    let sender_email = json_str(&sender, &["email"]);
    let sender_type = sender
        .get("sender_type")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let from_bot = sender_type == 2;
    let sender_name = if from_bot {
        "bot".to_owned()
    } else if !sender_email.is_empty() {
        sender_email
    } else {
        let id = json_str(&sender, &["seatalk_id"]);
        if id.is_empty() {
            "unknown".to_owned()
        } else {
            id
        }
    };
    let tag = message.get("tag").and_then(Value::as_str).unwrap_or("");
    let text = if tag == "text" {
        let body = message.get("text").cloned().unwrap_or(Value::Null);
        let content = json_str(&body, &["content"]);
        if content.is_empty() {
            json_str(&body, &["plain_text"])
        } else {
            content
        }
    } else if tag == "combined_forwarded_chat_history" {
        flatten_forwarded_texts(message).join("\n")
    } else {
        String::new()
    };
    ThreadMessageData {
        message_id: json_str(message, &["message_id"]),
        sender: sender_name,
        sent_at: message.get("message_sent_time").and_then(Value::as_i64),
        from_bot,
        text,
        files: Vec::new(),
    }
}

pub(crate) async fn fetch_quoted_text(
    adapter: &SeaTalkAdapter,
    message_id: &str,
) -> Option<String> {
    let params = vec![("message_id".to_owned(), message_id.to_owned())];
    let payload = get(adapter, "/messaging/v2/get_message_by_message_id", &params)
        .await
        .ok()?;
    if payload.get("code").and_then(Value::as_i64) != Some(0) {
        return None;
    }
    let tag = payload.get("tag").and_then(Value::as_str).unwrap_or("");
    if tag == "text" {
        let body = payload.get("text").cloned().unwrap_or(Value::Null);
        let content = json_str(&body, &["content"]);
        if !content.is_empty() {
            return Some(content);
        }
        let plain = json_str(&body, &["plain_text"]);
        if !plain.is_empty() {
            return Some(plain);
        }
    }
    None
}

const MAX_FORWARD_DEPTH: usize = 8;

pub(crate) fn flatten_forwarded_texts(message: &Value) -> Vec<String> {
    let mut out = Vec::new();
    flatten_forwarded_texts_limited(message, 0, &mut out);
    out
}

fn flatten_forwarded_texts_limited(message: &Value, depth: usize, out: &mut Vec<String>) {
    if depth >= MAX_FORWARD_DEPTH {
        return;
    }
    let Some(content) = message
        .get("combined_forwarded_chat_history")
        .and_then(|v| v.get("content"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for entry in content {
        let tag = entry.get("tag").and_then(Value::as_str).unwrap_or("");
        if tag == "combined_forwarded_chat_history" {
            flatten_forwarded_texts_limited(entry, depth + 1, out);
        } else if tag == "text" {
            let body = entry.get("text").cloned().unwrap_or(Value::Null);
            let content = json_str(&body, &["content"]);
            let text = if content.is_empty() {
                json_str(&body, &["plain_text"])
            } else {
                content
            };
            if !text.is_empty() {
                out.push(text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_text_recursion_is_depth_limited() {
        let mut node = serde_json::json!({
            "tag": "text",
            "text": {"content": "deep"}
        });
        for level in 0..12 {
            node = serde_json::json!({
                "tag": "combined_forwarded_chat_history",
                "combined_forwarded_chat_history": {
                    "content": [
                        node,
                        {"tag": "text", "text": {"content": format!("level-{level}")}}
                    ]
                }
            });
        }
        let texts = flatten_forwarded_texts(&node);
        assert!(!texts.iter().any(|text| text == "deep"));
        assert!(texts.iter().any(|text| text == "level-11"));
        assert!(texts.len() <= MAX_FORWARD_DEPTH);
    }
}
