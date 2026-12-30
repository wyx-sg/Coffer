//! Shared formatting/error helpers for `axrel kb` commands.

use axrel_domain::RequestState;
use axrel_infra::kb_mutations::KbOpError;
use axrel_ipc::AgentErrorEnvelope;

pub(crate) fn is_restricted_turn_env() -> bool {
    std::env::var("AXREL_CHANNEL_TURN_TOKEN")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
        || std::env::var("AXREL_AGENT_SOCK")
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
}

pub(crate) fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

pub(crate) fn op_err(err: KbOpError) -> AgentErrorEnvelope {
    envelope(err.code, err.message, &err.next_action)
}

pub(crate) fn from_body(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `axrel doctor --json`",
        )
    })
}

pub(crate) fn print_json<T: serde::Serialize>(value: &T) {
    println!(
        "{}",
        serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
    );
}

pub(crate) fn print_created(json: bool, body: &str) {
    if json {
        println!("{body}");
    } else {
        let path = serde_json::from_str::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v.get("path").and_then(|p| p.as_str()).map(str::to_owned))
            .unwrap_or_default();
        println!("created {path}");
    }
}

pub(crate) fn print_docs_human(body: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return;
    };
    for doc in value
        .get("docs")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        println!(
            "{}  —  {}  [{}]",
            doc.get("path").and_then(|v| v.as_str()).unwrap_or(""),
            doc.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            doc.get("verification")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        );
    }
}

pub(crate) fn url_escape(raw: &str) -> String {
    raw.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
