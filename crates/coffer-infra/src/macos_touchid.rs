//! Real macOS `LAContext` Touch ID presence verification (feature `macos-privileged`).

use crate::platform_security::PresenceOutcome;

#[must_use]
pub fn evaluate_presence(reason: &str) -> PresenceOutcome {
    match crate::macos_native::touchid_evaluate(reason) {
        0 => PresenceOutcome::Approved,
        1 => PresenceOutcome::Denied,
        _ => PresenceOutcome::Unavailable(
            "Touch ID/system password authentication unavailable in this session".to_owned(),
        ),
    }
}
