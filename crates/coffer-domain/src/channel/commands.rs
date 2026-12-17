//! Reserved slash commands and help text (pure parsing, no I/O).

use super::envelopes::ChatKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetainedCommand {
    New(Option<String>),
    Stop,
    Status,
    Help,
    Model(Option<String>),
    Dir(Option<String>),
    Resume(Option<String>),
    Del,
    Thread(Option<String>),
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedCommand {
    Retained(RetainedCommand),
    /// Addressed to a different bot (`/cmd@otherbot`) — ignore silently.
    OtherBot,
    /// Not a reserved command: pass the message through to the agent.
    Passthrough,
}

/// Parse a slash command, handling Telegram's `/cmd@botname` suffix.
#[must_use]
pub fn parse_command(text: &str, bot_username: Option<&str>) -> ParsedCommand {
    let trimmed = text.trim();
    let Some(rest) = trimmed.strip_prefix('/') else {
        return ParsedCommand::Passthrough;
    };
    let (head, _) = rest.split_once('\n').unwrap_or((rest, ""));
    let mut parts = head.split_whitespace();
    let Some(raw_name) = parts.next() else {
        return ParsedCommand::Passthrough;
    };
    let (name, target) = match raw_name.split_once('@') {
        Some((name, target)) => (name, Some(target)),
        None => (raw_name, None),
    };
    if let Some(target) = target {
        if let Some(bot) = bot_username {
            if !target.eq_ignore_ascii_case(bot) {
                return ParsedCommand::OtherBot;
            }
        }
    }
    let name = name.to_ascii_lowercase();
    let arg = {
        let body = rest.split_once('\n').map_or("", |(_, body)| body);
        let mut tail: Vec<&str> = parts.collect();
        if !body.trim().is_empty() {
            tail.push(body.trim());
        }
        let joined = tail.join(" ").trim().to_owned();
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    };
    match name.as_str() {
        "new" => ParsedCommand::Retained(RetainedCommand::New(arg)),
        "stop" => ParsedCommand::Retained(RetainedCommand::Stop),
        "status" => ParsedCommand::Retained(RetainedCommand::Status),
        "help" => ParsedCommand::Retained(RetainedCommand::Help),
        "model" => ParsedCommand::Retained(RetainedCommand::Model(arg)),
        "dir" => ParsedCommand::Retained(RetainedCommand::Dir(arg)),
        "resume" => ParsedCommand::Retained(RetainedCommand::Resume(arg)),
        "del" => ParsedCommand::Retained(RetainedCommand::Del),
        "thread" => ParsedCommand::Retained(RetainedCommand::Thread(arg)),
        "close" => ParsedCommand::Retained(RetainedCommand::Close),
        _ => ParsedCommand::Passthrough,
    }
}

/// Commands registered/allowed in group chats.
#[must_use]
pub fn is_group_command(command: &RetainedCommand) -> bool {
    matches!(
        command,
        RetainedCommand::New(_)
            | RetainedCommand::Stop
            | RetainedCommand::Help
            | RetainedCommand::Del
    )
}

#[must_use]
pub fn help_text(chat_kind: ChatKind) -> String {
    match chat_kind {
        ChatKind::Direct => concat!(
            "Coffer commands\n",
            "/new [agent] — start a new conversation\n",
            "/stop — stop the running turn\n",
            "/status — show session status\n",
            "/help — show this help\n",
            "/model [id] — choose the model\n",
            "/dir [path] — list or switch allowed directories\n",
            "/resume [n|id] — list or resume an earlier conversation\n",
            "/del — withdraw the last bot reply\n",
            "/thread [title] — open a parallel thread\n",
            "/close — close the current thread"
        )
        .to_owned(),
        ChatKind::Group => concat!(
            "Coffer group commands\n",
            "/new [agent] — start a new conversation\n",
            "/stop — stop the running turn\n",
            "/del — withdraw the last bot reply\n",
            "/help — show this help"
        )
        .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_reserved_and_passthrough_commands() {
        assert_eq!(
            parse_command("/new codex", Some("coffer_bot")),
            ParsedCommand::Retained(RetainedCommand::New(Some("codex".to_owned())))
        );
        assert_eq!(
            parse_command("/thread@coffer_bot deploy now", Some("coffer_bot")),
            ParsedCommand::Retained(RetainedCommand::Thread(Some("deploy now".to_owned())))
        );
        assert_eq!(
            parse_command("/stop@other_bot", Some("coffer_bot")),
            ParsedCommand::OtherBot
        );
        assert_eq!(
            parse_command("/custom foo", Some("coffer_bot")),
            ParsedCommand::Passthrough
        );
        assert_eq!(
            parse_command("hello", Some("coffer_bot")),
            ParsedCommand::Passthrough
        );
    }

    #[test]
    fn help_differs_between_dm_and_group() {
        let dm = help_text(ChatKind::Direct);
        let group = help_text(ChatKind::Group);
        assert!(dm.contains("/model"));
        assert!(!group.contains("/model"));
        assert!(group.contains("/new"));
        assert!(is_group_command(&RetainedCommand::Help));
        assert!(!is_group_command(&RetainedCommand::Model(None)));
    }
}
