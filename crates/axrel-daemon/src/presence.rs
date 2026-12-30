//! Shared human-presence gate for sensitive daemon HTTP handlers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axrel_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};
use axum::http::StatusCode;
use axum::response::Response;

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
    let secs = std::env::var("AXREL_PRESENCE_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(PRESENCE_TIMEOUT_SECS);
    Duration::from_secs(secs.max(1))
}

/// Require hardware/system presence for a sensitive action.
///
/// Debug builds skip the prompt unless `AXREL_REQUIRE_PRESENCE=1` so the
/// conformance harness keeps working; release builds always fail closed.
/// At most one prompt runs at a time, attempts are rate-limited, and the
/// blocking OS prompt is bounded by a timeout.
pub async fn presence_gate(reason: &str) -> Result<(), Response> {
    let required = cfg!(not(debug_assertions))
        || std::env::var("AXREL_REQUIRE_PRESENCE").ok().as_deref() == Some("1");
    if !required {
        return Ok(());
    }
    presence_gate_with(
        reason,
        presence_timeout().saturating_add(Duration::from_secs(2)),
        evaluate_hardware_presence,
    )
    .await
}

async fn presence_gate_with<F>(
    reason: &str,
    timeout: Duration,
    evaluator: F,
) -> Result<(), Response>
where
    F: FnOnce(&str) -> PresenceOutcome + Send + 'static,
{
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
    let guard = BusyGuard;
    if !rate_limit_ok() {
        return Err(api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "presence_rate_limited",
            "too many human presence requests; wait before retrying".to_owned(),
            "Wait a minute before asking for Touch ID again",
        ));
    }
    let reason = reason.to_owned();
    let task = tokio::task::spawn_blocking(move || {
        let _busy = guard;
        evaluator(&reason)
    });
    let outcome = match tokio::time::timeout(timeout, task).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(_)) => PresenceOutcome::Unavailable("presence check task failed".to_owned()),
        Err(_) => PresenceOutcome::TimedOut,
    };
    match outcome {
        PresenceOutcome::Approved => Ok(()),
        PresenceOutcome::Denied => Err(api_error(
            StatusCode::FORBIDDEN,
            "presence_denied",
            "human presence verification was denied".to_owned(),
            "Retry and complete Touch ID or system authentication",
        )),
        PresenceOutcome::TimedOut => Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "presence_timeout",
            "human presence verification timed out".to_owned(),
            "Retry and complete Touch ID or system authentication",
        )),
        PresenceOutcome::Unavailable(message) => Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "presence_unavailable",
            format!("human presence unavailable: {message}"),
            "Run from a signed Axrel.app Aqua session or interactive tty",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    fn reset_rate_limit() {
        if let Some(m) = PRESENCE_ATTEMPTS.get()
            && let Ok(mut list) = m.lock()
        {
            list.clear();
        }
        PRESENCE_BUSY.store(false, Ordering::SeqCst);
    }

    #[tokio::test]
    async fn presence_gate_enforces_busy_before_rate_limit_and_handles_all_outcomes() {
        static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _lock = TEST_LOCK.lock().await;
        reset_rate_limit();

        // Busy rejection must happen BEFORE burning rate-limit quota.
        PRESENCE_BUSY.store(true, Ordering::SeqCst);
        for _ in 0..8 {
            let resp = presence_gate_with("busy", Duration::from_secs(1), |_| {
                PresenceOutcome::Approved
            })
            .await
            .unwrap_err();
            assert_eq!(resp.status(), StatusCode::CONFLICT);
        }
        PRESENCE_BUSY.store(false, Ordering::SeqCst);

        // Approved, Denied, Unavailable, and Timeout all map cleanly & release BusyGuard.
        assert!(
            presence_gate_with("ok", Duration::from_secs(1), |_| PresenceOutcome::Approved)
                .await
                .is_ok()
        );
        assert!(!PRESENCE_BUSY.load(Ordering::SeqCst));
        let denied = presence_gate_with("no", Duration::from_secs(1), |_| PresenceOutcome::Denied)
            .await
            .unwrap_err();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        let unavail = presence_gate_with("unavail", Duration::from_secs(1), |_| {
            PresenceOutcome::Unavailable("no tty".to_owned())
        })
        .await
        .unwrap_err();
        assert_eq!(unavail.status(), StatusCode::SERVICE_UNAVAILABLE);
        let timed_out = presence_gate_with("slow", Duration::from_millis(20), |_| {
            std::thread::sleep(Duration::from_millis(80));
            PresenceOutcome::Approved
        })
        .await
        .unwrap_err();
        assert_eq!(timed_out.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            PRESENCE_BUSY.load(Ordering::SeqCst),
            "BusyGuard must stay held until the blocking prompt thread exits"
        );
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(!PRESENCE_BUSY.load(Ordering::SeqCst));

        // 5th attempt succeeds; 6th within window hits 429 Too Many Requests.
        assert!(
            presence_gate_with("5th", Duration::from_secs(1), |_| PresenceOutcome::Approved)
                .await
                .is_ok()
        );
        let limited =
            presence_gate_with("6th", Duration::from_secs(1), |_| PresenceOutcome::Approved)
                .await
                .unwrap_err();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        reset_rate_limit();
    }
}
