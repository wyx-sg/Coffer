//! Origin blocks, reply styles and merged user-message rendering.

pub const DEFAULT_DIRECT_REPLY_STYLE: &str =
    "Keep replies concise and direct. Answer in the language the person used.";
pub const DEFAULT_GROUP_REPLY_STYLE: &str =
    "Keep replies concise for a group chat. Do not leak private context.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginInfo {
    pub channel_uid: String,
    pub channel_name: String,
    pub chat_id: String,
    pub chat_kind: &'static str,
    pub thread_id: String,
    pub sender: String,
    pub read_only_asker: bool,
}

#[must_use]
pub fn build_origin_block(info: &OriginInfo) -> String {
    let mut lines = vec![
        "[Message origin]".to_owned(),
        format!("channel: {} ({})", info.channel_name, info.channel_uid),
        format!("chat_id: {}", info.chat_id),
        format!("chat_kind: {}", info.chat_kind),
        format!("thread_id: {}", info.thread_id),
        format!("sender: {}", info.sender),
    ];
    if info.read_only_asker {
        lines.push("asker: not an owner (read-only)".to_owned());
        lines.push(
            "This asker is not an owner: answer read-only, do not write, send messages, or create tickets."
                .to_owned(),
        );
    }
    lines.join("\n")
}

#[must_use]
pub fn reply_style_for(direct_style: &str, group_style: &str, is_group: bool) -> String {
    let chosen = if is_group { group_style } else { direct_style };
    if chosen.trim().is_empty() {
        if is_group {
            DEFAULT_GROUP_REPLY_STYLE.to_owned()
        } else {
            DEFAULT_DIRECT_REPLY_STYLE.to_owned()
        }
    } else {
        chosen.trim().to_owned()
    }
}

#[must_use]
pub fn render_merged_messages(messages: &[String]) -> String {
    if messages.len() == 1 {
        return messages.first().cloned().unwrap_or_default();
    }
    let total = messages.len();
    messages
        .iter()
        .enumerate()
        .map(|(idx, text)| format!("[User message {}/{}]\n{}", idx + 1, total, text))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_marks_non_owner_asker_and_merges_messages() {
        let origin = build_origin_block(&OriginInfo {
            channel_uid: "ch-1".to_owned(),
            channel_name: "telegram".to_owned(),
            chat_id: "-100".to_owned(),
            chat_kind: "group",
            thread_id: "t-1".to_owned(),
            sender: "bob".to_owned(),
            read_only_asker: true,
        });
        assert!(origin.contains("asker: not an owner (read-only)"));
        let merged = render_merged_messages(&["one".to_owned(), "two".to_owned()]);
        assert!(merged.contains("[User message 1/2]"));
        assert!(merged.contains("[User message 2/2]"));
    }
}
