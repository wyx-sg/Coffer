//! Shared human-presence gate for sensitive daemon HTTP handlers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use axum::response::Response;
use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};

use crate::api_error;

const PRESENCE_MAX_PER_WINDOW: usize = 5;
const PRESENCE_WINDOW: Duration = Duration::from_secs(60);
const PRESENCE_TIMEOUT_SECS: u64 = 60;

struct BusyGuard;

impl Drop for BusyGuard {
    fn drop(&mut self) {
        PRESENCE_BUSY.store(false, Ordering::SeqCst);
    }
}

static PRESENCE_BUSY: AtomicBool = AtomicBool::new(false);
static PRESENCE_ATTEMPTS: OnceLock<Mutex<Vec<Instant>>> = OnceLock::new();

fn rate_limit_ok() -> bool {
    let attempts = PRESENCE_ATTEMPTS.get_or_init(|| Mutex::new(Vec::new()));
    let Ok(mut list) = attempts.lock() else {
        return false;
    };
    list.retain(|at| at.elapsed() < PRESENCE_WINDOW);
    if list.len() >= PRESENCE_MAX_PER_WINDOW {
        return false;
    }
    list.push(Instant::now());
    true
}

fn presence_timeout() -> Duration {
    let secs = std::env::var("COFFER_PRESENCE_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(PRESENCE_TIMEOUT_SECS);
    Duration::from_secs(secs.max(1))
}

/// Require hardware/system presence for a sensitive action.
///
/// Debug builds skip the prompt unless `COFFER_REQUIRE_PRESENCE=1` so the
/// conformance harness keeps working; release builds always fail closed.
/// At most one prompt runs at a time, attempts are rate-limited, and the
/// blocking OS prompt is bounded by a timeout.
pub async fn presence_gate(reason: &str) -> Result<(), Response> {
    let required = cfg!(not(debug_assertions))
        || std::env::var("COFFER_REQUIRE_PRESENCE").ok().as_deref() == Some("1");
    if !required {
        return Ok(());
    }
    if !rate_limit_ok() {
        return Err(api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "presence_rate_limited",
            "too many human presence requests; wait before retrying".to_owned(),
            "Wait a minute before asking for Touch ID again",
        ));
    }
    if PRESENCE_BUSY
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(api_error(
            StatusCode::CONFLICT,
            "presence_busy",
            "another human presence verification is already in progress".to_owned(),
            "Finish or dismiss the existing Touch ID prompt, then retry",
        ));
    }
    let reason = reason.to_owned();
    let task = tokio::task::spawn_blocking(move || {
        let _guard = BusyGuard;
        evaluate_hardware_presence(&reason)
    });
    let outcome = match tokio::time::timeout(presence_timeout(), task).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(_)) => PresenceOutcome::Unavailable("presence check task failed".to_owned()),
        Err(_) => {
            return Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "presence_timeout",
                "human presence verification timed out".to_owned(),
                "Retry and complete Touch ID or system authentication",
            ));
        }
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
