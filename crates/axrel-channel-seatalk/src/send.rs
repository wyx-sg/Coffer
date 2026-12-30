//! SeaTalk outbound rendering: cards, text pieces, typing, updates and media.

use axrel_domain::channel::{ChoiceButton, SentMessage, numbered, split_utf8_bytes};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::SeaTalkAdapter;
use crate::transport::{post, send_message};

const SEATALK_BYTE_LIMIT: usize = 3900;

/// SeaTalk pieces: markdown byte-split under the 3900-byte cap, numbered.
fn render_seatalk_pieces(text: &str) -> Vec<String> {
    let raw_pieces = split_utf8_bytes(text, 3800);
    let total = raw_pieces.len();
    raw_pieces
        .iter()
        .enumerate()
        .map(|(idx, piece)| numbered(piece, idx, total))
        .filter(|piece| piece.len() <= SEATALK_BYTE_LIMIT)
        .collect()
}

pub(crate) fn build_card(markdown: &str, buttons: &[ChoiceButton]) -> Value {
    let mut elements: Vec<Value> = Vec::new();
    let description: String = markdown.chars().take(1000).collect();
    elements.push(json!({
        "element_type": "description",
        "description": {"format": 1, "text": description}
    }));
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    for button in buttons {
        current.push(json!({
            "button_type": "callback",
            "text": button.label,
            "value": button.value
        }));
        if button.own_row || current.len() >= 3 {
            rows.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        rows.push(current);
    }
    for row in rows.into_iter().take(3) {
        elements.push(json!({"element_type": "button_group", "button_group": row}));
    }
    json!({"tag": "interactive_message", "interactive_message": {"elements": elements}})
}

pub(crate) async fn send_text(
    adapter: &SeaTalkAdapter,
    chat_kind: &str,
    chat_id: &str,
    thread_id: &str,
    markdown: &str,
    buttons: Option<Vec<ChoiceButton>>,
) -> Result<SentMessage, String> {
    if let Some(buttons) = buttons.filter(|list| !list.is_empty()) {
        let message = build_card(markdown, &buttons);
        let message_id = send_message(adapter, chat_kind, chat_id, thread_id, message).await?;
        return Ok(SentMessage::single(message_id));
    }
    let pieces = render_seatalk_pieces(markdown);
    let mut ids = Vec::new();
    for piece in pieces {
        let message = json!({
            "tag": "text",
            "text": {"format": 1, "content": piece}
        });
        let message_id = send_message(adapter, chat_kind, chat_id, thread_id, message).await?;
        ids.push(message_id);
    }
    let last = ids.last().cloned().unwrap_or_default();
    Ok(SentMessage {
        message_id: last,
        message_ids: ids,
    })
}

pub(crate) async fn update_card(
    adapter: &SeaTalkAdapter,
    chat_kind: &str,
    chat_id: &str,
    message_id: &str,
    markdown: &str,
    buttons: Vec<ChoiceButton>,
) -> Result<(), String> {
    let message = build_card(markdown, &buttons);
    let body = json!({"message_id": message_id, "message": message});
    match post(adapter, "/messaging/v2/update", &body).await {
        Ok(_) => Ok(()),
        Err(_) => {
            // Card older than 7 days (code 102) or missing: fall back to a new message.
            send_text(adapter, chat_kind, chat_id, "", markdown, Some(buttons)).await?;
            Ok(())
        }
    }
}

pub(crate) async fn send_typing(
    adapter: &SeaTalkAdapter,
    chat_id: &str,
    thread_id: &str,
    chat_kind: &str,
) -> Result<(), String> {
    let (path, body) = if chat_kind == "group" {
        let mut body = json!({"group_id": chat_id});
        if !thread_id.is_empty()
            && let Some(obj) = body.as_object_mut()
        {
            obj.insert("thread_id".to_owned(), Value::String(thread_id.to_owned()));
        }
        ("/messaging/v2/group_chat_typing", body)
    } else {
        (
            "/messaging/v2/single_chat_typing",
            json!({"employee_code": chat_id}),
        )
    };
    // Typing is best-effort; large-group code 7003 is ignored.
    let _ = post(adapter, path, &body).await;
    Ok(())
}

pub(crate) async fn create_topic(
    adapter: &SeaTalkAdapter,
    chat_id: &str,
    title: &str,
) -> Result<String, String> {
    let sent = send_text(adapter, "direct", chat_id, "", title, None).await?;
    Ok(sent.message_id)
}

pub(crate) async fn send_media(
    adapter: &SeaTalkAdapter,
    chat_kind: &str,
    chat_id: &str,
    thread_id: &str,
    path: &str,
    caption: Option<&str>,
    as_photo: bool,
) -> Result<SentMessage, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    if metadata.len() > axrel_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES {
        return Err(format!("file exceeds 50MB limit: {path}"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let encoded = STANDARD.encode(bytes);
    let filename = path.rsplit('/').next().unwrap_or("file.bin");
    let message = if as_photo {
        json!({"tag": "image", "image": {"content": encoded}})
    } else {
        json!({"tag": "file", "file": {"filename": filename, "content": encoded}})
    };
    let message_id = send_message(adapter, chat_kind, chat_id, thread_id, message).await?;
    if let Some(caption) = caption.filter(|c| !c.trim().is_empty()) {
        let _ = send_text(adapter, chat_kind, chat_id, thread_id, caption, None).await;
    }
    Ok(SentMessage::single(message_id))
}
