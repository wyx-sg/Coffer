//! Shared human-presence gate for sensitive daemon HTTP handlers.

use axum::http::StatusCode;
use axum::response::Response;
use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};

use crate::api_error;

/// Require hardware/system presence for a sensitive action.
///
/// Debug builds skip the prompt unless `COFFER_REQUIRE_PRESENCE=1` so the
/// conformance harness keeps working; release builds always fail closed.
pub async fn presence_gate(reason: &str) -> Result<(), Response> {
    let required = cfg!(not(debug_assertions))
        || std::env::var("COFFER_REQUIRE_PRESENCE").ok().as_deref() == Some("1");
    if !required {
        return Ok(());
    }
    let reason = reason.to_owned();
    let outcome =
        match tokio::task::spawn_blocking(move || evaluate_hardware_presence(&reason)).await {
            Ok(outcome) => outcome,
            Err(_) => PresenceOutcome::Unavailable("presence check task failed".to_owned()),
        };
    match outcome {
        PresenceOutcome::Approved => Ok(()),
        PresenceOutcome::Denied => Err(api_error(
            StatusCode::FORBIDDEN,
            "presence_denied",
            "human presence verification was denied".to_owned(),
            "Retry and complete Touch ID or system authentication",
        )),
        PresenceOutcome::Unavailable(message) => Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "presence_unavailable",
            format!("human presence unavailable: {message}"),
            "Run from a signed Coffer.app Aqua session or interactive tty",
        )),
    }
}
