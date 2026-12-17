//! Pairing-code helpers: 8 unambiguous characters, TTL, 10-failure destruction.

pub const CODE_LENGTH: usize = 8;
pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const CLAIM_TTL_SECONDS: i64 = 3600;
pub const MAX_PAIRING_FAILURES: u32 = 10;

/// Build an 8-character pairing code from caller-supplied random bytes.
#[must_use]
pub fn generate_pairing_code(random_bytes: &[u8]) -> String {
    let alphabet_len = CODE_ALPHABET.len();
    let mut out = String::with_capacity(CODE_LENGTH);
    for idx in 0..CODE_LENGTH {
        let byte = random_bytes.get(idx).copied().unwrap_or(0) as usize;
        let pick = byte % alphabet_len;
        let chosen = CODE_ALPHABET.get(pick).copied().unwrap_or(b'2');
        out.push(chosen as char);
    }
    out
}

/// Extract the token after `/start` (case-insensitively a command), for both
/// `/start CODE` and `/start@bot CODE`. Returns the raw token (trimmed, upper).
#[must_use]
pub fn extract_start_arg(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix('/')?;
    let mut parts = rest.split_whitespace();
    let head = parts.next()?;
    let (name, _) = match head.split_once('@') {
        Some((name, target)) => (name, Some(target)),
        None => (head, None),
    };
    if !name.eq_ignore_ascii_case("start") {
        return None;
    }
    let arg = parts.next()?.trim().to_ascii_uppercase();
    if arg.is_empty() { None } else { Some(arg) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingState {
    Pending { failures: u32, expires_at: i64 },
    Claimed,
    Destroyed,
}

impl Default for PairingState {
    fn default() -> Self {
        Self::Pending {
            failures: 0,
            expires_at: 0,
        }
    }
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let left = a.as_bytes();
    let right = b.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in left.iter().zip(right.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Verify a submitted pairing code against a pending code, enforcing TTL and
/// the 10-failure cap. Returns `(claimed, updated_state)` and whether the
/// caller should add the peer and drop the code.
#[must_use]
pub fn verify_claim(
    expected_code: &str,
    expires_at: i64,
    failures: u32,
    candidate: &str,
    now_unix: i64,
) -> (bool, PairingState) {
    if now_unix > expires_at {
        return (false, PairingState::Destroyed);
    }
    if failures >= MAX_PAIRING_FAILURES {
        return (false, PairingState::Destroyed);
    }
    if constant_time_eq(
        expected_code,
        candidate.trim().to_ascii_uppercase().as_str(),
    ) {
        (true, PairingState::Claimed)
    } else {
        let next_failures = failures.saturating_add(1);
        if next_failures >= MAX_PAIRING_FAILURES {
            (false, PairingState::Destroyed)
        } else {
            (
                false,
                PairingState::Pending {
                    failures: next_failures,
                    expires_at,
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_unambiguous_codes_and_enforces_failure_cap() {
        let code = generate_pairing_code(&[0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(code.len(), 8);
        assert!(code.chars().all(|c| CODE_ALPHABET.contains(&(c as u8))));
        assert_eq!(
            extract_start_arg("/start@bot abcd1234"),
            Some("ABCD1234".to_owned())
        );
        assert!(extract_start_arg("/start").is_none());
        let (ok, _) = verify_claim(&code, 200, 0, &code, 100);
        assert!(ok);
        let (ok, state) = verify_claim(&code, 200, 9, "WRONG", 100);
        assert!(!ok);
        assert_eq!(state, PairingState::Destroyed);
        let (ok, state) = verify_claim(&code, 50, 0, &code, 100);
        assert!(!ok);
        assert_eq!(state, PairingState::Destroyed);
    }
}
