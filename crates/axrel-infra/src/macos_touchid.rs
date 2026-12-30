//! Real macOS `LAContext` Touch ID presence verification (feature `macos-privileged`).

use crate::platform_security::PresenceOutcome;

fn presence_timeout_secs() -> f64 {
    std::env::var("AXREL_PRESENCE_TIMEOUT_SECS")
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(|secs| secs.clamp(1, 3600) as f64)
        .unwrap_or(60.0)
}

#[must_use]
pub fn evaluate_presence(reason: &str) -> PresenceOutcome {
    match crate::macos_native::touchid_evaluate(reason, presence_timeout_secs()) {
        0 => PresenceOutcome::Approved,
        1 => PresenceOutcome::Denied,
        3 => PresenceOutcome::TimedOut,
        _ => PresenceOutcome::Unavailable(
            "Touch ID/system password authentication unavailable in this session".to_owned(),
        ),
    }
}
