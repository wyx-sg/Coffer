//! Pure channel-manager use-cases: notify selection and read-thread pagination.

use axrel_domain::channel::{ChannelAttentionItem, ChannelHealthState};
use axrel_ipc::channel::{ChannelReadThreadRequest, ChannelThreadMessage};

use super::ports::ThreadMessageData;
use super::tools::TurnContext;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyCandidate {
    pub uid: String,
    pub name: String,
    pub chat_id: String,
}

pub fn validate_notify_body(text: &str, files_len: usize) -> Result<String, String> {
    let body = text.trim();
    if body.is_empty() {
        return Err("`text` is required".to_owned());
    }
    if body.chars().count() > 4000 {
        return Err("`text` exceeds 4000 characters".to_owned());
    }
    if files_len > 10 {
        return Err("send at most 10 files at once".to_owned());
    }
    Ok(body.to_owned())
}

#[must_use]
pub fn compose_notify_message(title: Option<&str>, body: &str) -> String {
    match title.map(str::trim).filter(|value| !value.is_empty()) {
        Some(title) => format!("{title}\n\n{body}"),
        None => body.to_owned(),
    }
}

/// Pick the single enabled/paired channel candidate for a notify request.
pub fn select_notify_candidate(
    candidates: &[NotifyCandidate],
    requested: Option<&str>,
) -> Result<usize, String> {
    let matching: Vec<(usize, &NotifyCandidate)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| {
            requested
                .is_none_or(|reference| candidate.uid == reference || candidate.name == reference)
        })
        .collect();
    if matching.is_empty() {
        return Err(match requested {
            Some(reference) => format!("No running, paired channel named {reference:?}."),
            None => "No chat channel is running and paired yet.".to_owned(),
        });
    }
    if matching.len() > 1 && requested.is_none() {
        let names = matching
            .iter()
            .map(|(_, candidate)| candidate.name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "Several channels are paired ({names}); pass `channel`."
        ));
    }
    Ok(matching.first().map(|(index, _)| *index).unwrap_or(0))
}

#[must_use]
pub fn media_as_photo(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadTarget {
    pub chat_id: String,
    pub chat_kind: String,
    pub thread_id: String,
    pub limit: usize,
}

/// Validate turn-token/channel/kind fields and resolve the effective thread query.
pub fn resolve_thread_target(
    request: &ChannelReadThreadRequest,
    header_token: Option<&str>,
    context: &TurnContext,
) -> Result<ThreadTarget, String> {
    let token = request
        .token
        .as_deref()
        .or(header_token)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| "AXREL_CHANNEL_TURN_TOKEN is required to read a thread".to_owned())?;
    let _ = token;
    if let Some(requested) = request.channel.as_deref()
        && requested != context.channel_uid
        && requested != context.channel_name
    {
        return Err(format!(
            "channel {requested:?} does not match the current turn"
        ));
    }
    // The turn token is the only authority for which conversation may be read:
    // callers cannot widen or redirect the query to another chat, kind or thread.
    if let Some(requested_kind) = request
        .chat_kind
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        && requested_kind != "direct"
        && requested_kind != "group"
    {
        return Err("`chat_kind` must be `direct` or `group`.".to_owned());
    }
    if context.chat_kind != "direct" && context.chat_kind != "group" {
        return Err("turn chat_kind must be `direct` or `group`.".to_owned());
    }
    let limit = request.limit.unwrap_or(20).clamp(1, 100);
    Ok(ThreadTarget {
        chat_id: context.chat_id.clone(),
        chat_kind: context.chat_kind.clone(),
        thread_id: context.thread_id.clone(),
        limit,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadPage {
    pub messages: Vec<ChannelThreadMessage>,
    pub has_more: bool,
    pub next_before: Option<String>,
}

pub fn page_thread_messages(
    mut messages: Vec<ThreadMessageData>,
    before: Option<&str>,
    limit: usize,
) -> Result<ThreadPage, String> {
    if let Some(before) = before.map(str::trim).filter(|value| !value.is_empty()) {
        let index = messages
            .iter()
            .position(|message| message.message_id == before)
            .ok_or_else(|| format!("No message {before:?} in this thread."))?;
        messages.truncate(index);
    }
    let limit = limit.clamp(1, 100);
    let has_more = messages.len() > limit;
    let start = messages.len().saturating_sub(limit);
    let page: Vec<ChannelThreadMessage> = messages
        .into_iter()
        .skip(start)
        .map(|message| ChannelThreadMessage {
            message_id: message.message_id,
            sender: message.sender,
            sent_at: message.sent_at,
            from_bot: message.from_bot,
            text: message.text,
            files: message.files,
        })
        .collect();
    let next_before = if has_more {
        page.first().map(|message| message.message_id.clone())
    } else {
        None
    };
    Ok(ThreadPage {
        messages: page,
        has_more,
        next_before,
    })
}

#[must_use]
pub fn attention_hint(state: ChannelHealthState) -> &'static str {
    match state {
        ChannelHealthState::Kicked => {
            "Another process connected with the same bot; waiting 60s before reconnecting."
        }
        ChannelHealthState::Rejected => {
            "Check the bot credentials; retry after 30s or restart the channel."
        }
        ChannelHealthState::SdkMissing => {
            "Install the required channel SDK/bridge into ~/.axrel/vendor or set sdk_dir."
        }
        ChannelHealthState::SecretPendingApproval => {
            "Approve the channel secret binding in Axrel.app."
        }
        ChannelHealthState::SecretRefused => "Check the secret reference and stored value.",
        _ => "Axrel will retry with backoff.",
    }
}

#[must_use]
pub fn attention_item(
    uid: &str,
    name: &str,
    state: ChannelHealthState,
    detail: String,
) -> ChannelAttentionItem {
    ChannelAttentionItem {
        channel_uid: uid.to_owned(),
        channel_name: name.to_owned(),
        state,
        detail,
        hint: attention_hint(state).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(
        channel: Option<&str>,
        chat_kind: Option<&str>,
        limit: Option<usize>,
    ) -> ChannelReadThreadRequest {
        ChannelReadThreadRequest {
            channel: channel.map(str::to_owned),
            chat_id: None,
            chat_kind: chat_kind.map(str::to_owned),
            thread_id: None,
            token: Some("turn-token".to_owned()),
            before: None,
            limit,
        }
    }

    #[test]
    fn thread_target_is_locked_to_turn_context() {
        let context = TurnContext {
            channel_uid: "u1".to_owned(),
            channel_name: "team".to_owned(),
            chat_id: "chat-turn".to_owned(),
            chat_kind: "direct".to_owned(),
            thread_id: "thread-turn".to_owned(),
            conversation_id: "conv".to_owned(),
            read_only: false,
        };
        let tampered = ChannelReadThreadRequest {
            channel: Some("team".to_owned()),
            chat_id: Some("other-chat".to_owned()),
            chat_kind: Some("group".to_owned()),
            thread_id: Some("other-thread".to_owned()),
            token: Some("turn-token".to_owned()),
            before: None,
            limit: Some(10),
        };
        let target = resolve_thread_target(&tampered, None, &context).unwrap();
        assert_eq!(target.chat_id, "chat-turn");
        assert_eq!(target.chat_kind, "direct");
        assert_eq!(target.thread_id, "thread-turn");
        assert_eq!(target.limit, 10);
    }

    #[test]
    fn validates_notify_and_selects_single_channel() {
        assert_eq!(validate_notify_body("  hello ", 0).unwrap(), "hello");
        assert!(validate_notify_body("   ", 0).is_err());
        assert!(validate_notify_body("hello", 11).is_err());
        assert_eq!(
            compose_notify_message(Some("Title"), "Body"),
            "Title\n\nBody"
        );
        assert_eq!(compose_notify_message(Some("  "), "Body"), "Body");
        let candidates = vec![
            NotifyCandidate {
                uid: "u1".to_owned(),
                name: "team".to_owned(),
                chat_id: "c1".to_owned(),
            },
            NotifyCandidate {
                uid: "u2".to_owned(),
                name: "ops".to_owned(),
                chat_id: "c2".to_owned(),
            },
        ];
        assert_eq!(select_notify_candidate(&candidates, Some("u2")).unwrap(), 1);
        assert!(select_notify_candidate(&candidates, None).is_err());
        assert_eq!(
            select_notify_candidate(&candidates, Some("nope")).unwrap_err(),
            "No running, paired channel named \"nope\"."
        );
        assert!(media_as_photo("a.PNG"));
        assert!(!media_as_photo("a.pdf"));
    }

    #[test]
    fn resolves_thread_target_and_paginates() {
        let context = TurnContext {
            channel_uid: "u1".to_owned(),
            channel_name: "team".to_owned(),
            chat_id: "chat".to_owned(),
            chat_kind: "direct".to_owned(),
            thread_id: "root".to_owned(),
            conversation_id: "conv".to_owned(),
            read_only: false,
        };
        let target = resolve_thread_target(
            &request(Some("team"), Some("group"), Some(500)),
            None,
            &context,
        )
        .unwrap();
        assert_eq!(target.limit, 100);
        assert_eq!(target.chat_kind, "direct");
        assert_eq!(target.chat_id, "chat");
        assert!(
            resolve_thread_target(&request(Some("other"), None, None), None, &context).is_err()
        );
        assert!(
            resolve_thread_target(&request(None, Some("invalid"), None), None, &context).is_err()
        );

        let messages: Vec<ThreadMessageData> = (1..=3)
            .map(|i| ThreadMessageData {
                message_id: format!("m{i}"),
                sender: "s".to_owned(),
                sent_at: Some(i),
                from_bot: false,
                text: format!("t{i}"),
                files: Vec::new(),
            })
            .collect();
        let page = page_thread_messages(messages.clone(), None, 2).unwrap();
        assert!(page.has_more);
        assert_eq!(page.next_before.as_deref(), Some("m2"));
        assert_eq!(page.messages.len(), 2);
        let older = page_thread_messages(messages.clone(), Some("m2"), 2).unwrap();
        assert!(!older.has_more);
        assert_eq!(
            older.messages.first().map(|m| m.message_id.as_str()),
            Some("m1")
        );
        assert!(page_thread_messages(messages, Some("missing"), 2).is_err());
    }
}
