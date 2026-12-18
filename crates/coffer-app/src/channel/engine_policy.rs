//! Pure channel-engine decisions extracted from the runtime event loop.

use coffer_domain::channel::commands::is_group_command;
use coffer_domain::channel::{ChatKind, RetainedCommand};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingStartAction {
    NoStart,
    IgnoreGroup,
    AlreadyPaired,
    Claim { code: String },
}

/// Decide what a `/start <CODE>` message should do before any pairing hub I/O.
#[must_use]
pub fn decide_pairing_start(
    chat_kind: ChatKind,
    is_paired: bool,
    start_arg: Option<String>,
) -> PairingStartAction {
    let Some(code) = start_arg else {
        return PairingStartAction::NoStart;
    };
    match chat_kind {
        ChatKind::Group => PairingStartAction::IgnoreGroup,
        ChatKind::Direct if is_paired => PairingStartAction::AlreadyPaired,
        ChatKind::Direct => PairingStartAction::Claim { code },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision {
    Ignore,
    ReplyDirectUnpaired,
    ReplyGroupOwnerOnly,
    Allow { read_only: bool },
}

/// Gate a non-command inbound message by pairing and group ownership rules.
#[must_use]
pub fn decide_access(
    chat_kind: ChatKind,
    is_paired: bool,
    group_known: bool,
    others_can_ask: bool,
) -> AccessDecision {
    match chat_kind {
        ChatKind::Direct if !is_paired => AccessDecision::ReplyDirectUnpaired,
        ChatKind::Direct => AccessDecision::Allow { read_only: false },
        ChatKind::Group if is_paired => AccessDecision::Allow { read_only: false },
        ChatKind::Group if !group_known => AccessDecision::Ignore,
        ChatKind::Group if !others_can_ask => AccessDecision::ReplyGroupOwnerOnly,
        ChatKind::Group => AccessDecision::Allow { read_only: true },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetainedDecision {
    Ignore,
    ReplyDirectUnpaired,
    ReplyOwnerOnly,
    ReplyDirectOnly,
    Allow,
}

/// Gate a retained slash command by chat kind and pairing state.
#[must_use]
pub fn decide_retained(
    chat_kind: ChatKind,
    is_paired: bool,
    group_known: bool,
    command: &RetainedCommand,
) -> RetainedDecision {
    match chat_kind {
        ChatKind::Direct if !is_paired => RetainedDecision::ReplyDirectUnpaired,
        ChatKind::Direct => RetainedDecision::Allow,
        ChatKind::Group if is_paired && !is_group_command(command) => {
            RetainedDecision::ReplyDirectOnly
        }
        ChatKind::Group if is_paired => RetainedDecision::Allow,
        ChatKind::Group if !group_known => RetainedDecision::Ignore,
        ChatKind::Group => RetainedDecision::ReplyOwnerOnly,
    }
}

/// True when any message in a batch came from a non-owner in a group chat.
#[must_use]
pub fn batch_is_read_only<'a>(
    messages: impl IntoIterator<Item = (ChatKind, &'a str)>,
    is_paired_sender: impl Fn(&str) -> bool,
) -> bool {
    messages
        .into_iter()
        .any(|(kind, sender_id)| kind == ChatKind::Group && !is_paired_sender(sender_id))
}

/// Burst window for a message: forwards/media-only wait longer than text.
#[must_use]
pub fn burst_wait_seconds(
    is_forward: bool,
    text: &str,
    has_attachments: bool,
    wait_text: f64,
    wait_forward: f64,
) -> f64 {
    let forward_like = is_forward || (text.trim().is_empty() && has_attachments);
    if forward_like {
        wait_forward
    } else {
        wait_text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_start_and_access_gates_match_channel_rules() {
        assert_eq!(
            decide_pairing_start(ChatKind::Direct, false, None),
            PairingStartAction::NoStart
        );
        assert_eq!(
            decide_pairing_start(ChatKind::Group, false, Some("ABCD".to_owned())),
            PairingStartAction::IgnoreGroup
        );
        assert_eq!(
            decide_pairing_start(ChatKind::Direct, true, Some("ABCD".to_owned())),
            PairingStartAction::AlreadyPaired
        );
        assert_eq!(
            decide_pairing_start(ChatKind::Direct, false, Some("ABCD".to_owned())),
            PairingStartAction::Claim {
                code: "ABCD".to_owned()
            }
        );
        assert_eq!(
            decide_access(ChatKind::Group, false, true, true),
            AccessDecision::Allow { read_only: true }
        );
        assert_eq!(
            decide_access(ChatKind::Group, false, true, false),
            AccessDecision::ReplyGroupOwnerOnly
        );
        assert_eq!(
            decide_access(ChatKind::Group, false, false, true),
            AccessDecision::Ignore
        );
        assert_eq!(
            decide_access(ChatKind::Direct, false, false, true),
            AccessDecision::ReplyDirectUnpaired
        );
    }

    #[test]
    fn retained_commands_and_burst_wait_follow_group_policy() {
        assert_eq!(
            decide_retained(ChatKind::Group, true, true, &RetainedCommand::Model(None)),
            RetainedDecision::ReplyDirectOnly
        );
        assert_eq!(
            decide_retained(ChatKind::Group, true, true, &RetainedCommand::Help),
            RetainedDecision::Allow
        );
        assert_eq!(
            decide_retained(ChatKind::Group, false, false, &RetainedCommand::Help),
            RetainedDecision::Ignore
        );
        assert_eq!(
            decide_retained(ChatKind::Group, false, true, &RetainedCommand::Help),
            RetainedDecision::ReplyOwnerOnly
        );
        assert_eq!(burst_wait_seconds(false, "hi", false, 1.5, 5.0), 1.5);
        assert_eq!(burst_wait_seconds(false, "  ", true, 1.5, 5.0), 5.0);
        assert_eq!(burst_wait_seconds(true, "hi", false, 1.5, 5.0), 5.0);
    }

    #[test]
    fn batch_read_only_flags_any_non_owner_not_just_last() {
        let messages = [(ChatKind::Group, "guest"), (ChatKind::Group, "owner")];
        assert!(batch_is_read_only(messages, |id| id == "owner"));
        assert!(!batch_is_read_only([(ChatKind::Group, "owner")], |id| {
            id == "owner"
        }));
        assert!(!batch_is_read_only([(ChatKind::Direct, "guest")], |_| {
            false
        }));
    }
}
