//! Terminal color (`NO_COLOR` + TTY) awareness and semantic CLI exit codes.

use std::io::IsTerminal;

use axrel_ipc::AgentErrorEnvelope;

pub const EXIT_OK: u8 = 0;
pub const EXIT_ERROR: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_APPROVAL_REQUIRED: u8 = 3;
pub const EXIT_DAEMON_UNREACHABLE: u8 = 4;

/// Map structured `AgentErrorEnvelope` codes to stable, documented CLI exit codes.
#[must_use]
pub fn exit_code_for_error(err: &AgentErrorEnvelope) -> u8 {
    match err.error_code.as_str() {
        "approval_required" | "secret_binding_required" => EXIT_APPROVAL_REQUIRED,
        "daemon_unreachable" => EXIT_DAEMON_UNREACHABLE,
        "invalid_json_args"
        | "invalid_tool_args"
        | "missing_secret_value"
        | "invalid_argument"
        | "invalid_arguments"
        | "invalid_args"
        | "invalid_agent"
        | "invalid_pair"
        | "invalid_json"
        | "missing_name"
        | "invalid_transport"
        | "invalid_secret_binding"
        | "invalid_env_name"
        | "missing_command"
        | "invalid_env_file"
        | "invalid_duration"
        | "invalid_value"
        | "unknown_channel_field"
        | "invalid_grant_json"
        | "missing_passphrase"
        | "server_required"
        | "unsupported_notify_target"
        | "invalid_target_key_mode"
        | "invalid_secret_ref"
        | "unknown_env"
        | "invalid_tool_policy"
        | "invalid_approval_kind"
        | "confirmation_required"
        | "channel_invalid"
        | "invalid_config"
        | "invalid_backup"
        | "usage_error"
        | "unknown_experiment"
        | "invalid_since"
        | "invalid_limit" => EXIT_USAGE,
        code if code.starts_with("invalid_")
            && !matches!(code, "invalid_daemon_response" | "invalid_remote_url") =>
        {
            EXIT_USAGE
        }
        _ => EXIT_ERROR,
    }
}

/// Decide whether ANSI colors may be emitted according to `NO_COLOR`, `TERM`, TTY, and `--json`.
#[must_use]
pub const fn should_use_color(
    is_tty: bool,
    no_color_non_empty: bool,
    term_is_dumb: bool,
    json_mode: bool,
) -> bool {
    !json_mode && is_tty && !no_color_non_empty && !term_is_dumb
}

fn env_no_color() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
}

fn env_term_dumb() -> bool {
    std::env::var("TERM")
        .map(|t| t.eq_ignore_ascii_case("dumb"))
        .unwrap_or(false)
}

#[must_use]
pub fn stdout_color_enabled(json_mode: bool) -> bool {
    should_use_color(
        std::io::stdout().is_terminal(),
        env_no_color(),
        env_term_dumb(),
        json_mode,
    )
}

#[must_use]
pub fn stderr_color_enabled(json_mode: bool) -> bool {
    should_use_color(
        std::io::stderr().is_terminal(),
        env_no_color(),
        env_term_dumb(),
        json_mode,
    )
}

#[must_use]
pub fn paint(text: &str, code: &str, enabled: bool) -> String {
    if enabled {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_owned()
    }
}

#[must_use]
pub fn ok_text(text: &str, enabled: bool) -> String {
    paint(text, "32", enabled)
}

#[must_use]
pub fn warn_text(text: &str, enabled: bool) -> String {
    paint(text, "33", enabled)
}

#[must_use]
pub fn err_text(text: &str, enabled: bool) -> String {
    paint(text, "31;1", enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axrel_domain::RequestState;

    fn env_err(code: &str) -> AgentErrorEnvelope {
        AgentErrorEnvelope {
            error_code: code.to_owned(),
            message: "msg".to_owned(),
            request_state: RequestState::NotSent,
            next_action: "next".to_owned(),
        }
    }

    #[test]
    fn maps_semantic_exit_codes_deterministically() {
        assert_eq!(exit_code_for_error(&env_err("approval_required")), 3);
        assert_eq!(exit_code_for_error(&env_err("daemon_unreachable")), 4);
        assert_eq!(exit_code_for_error(&env_err("invalid_tool_args")), 2);
        assert_eq!(exit_code_for_error(&env_err("invalid_json_args")), 2);
        assert_eq!(exit_code_for_error(&env_err("unknown_experiment")), 2);
        assert_eq!(exit_code_for_error(&env_err("tool_exec_failed")), 1);
    }

    #[test]
    fn color_disabled_under_no_color_non_tty_or_json() {
        assert!(should_use_color(true, false, false, false));
        assert!(!should_use_color(false, false, false, false));
        assert!(!should_use_color(true, true, false, false));
        assert!(!should_use_color(true, false, true, false));
        assert!(!should_use_color(true, false, false, true));
        assert_eq!(err_text("fail", false), "fail");
        assert!(!err_text("fail", false).contains("\x1b["));
        assert!(err_text("fail", true).starts_with("\x1b["));
    }
}
