//! Knowledge verification dates, four-state staleness and Unix-day conversions (pure).

use crate::kb_frontmatter::KbCollectionConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationState {
    Fresh,
    Stale,
    Unverified,
    Invalid,
}

impl VerificationState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Stale => "stale",
            Self::Unverified => "unverified",
            Self::Invalid => "invalid",
        }
    }
}

/// Validate `YYYY-MM-DD` including calendar leap-year days.
#[must_use]
pub fn is_valid_ymd(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 {
        return false;
    }
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    let Some(year) = raw.get(0..4).and_then(|s| s.parse::<i32>().ok()) else {
        return false;
    };
    let Some(month) = raw.get(5..7).and_then(|s| s.parse::<u32>().ok()) else {
        return false;
    };
    let Some(day) = raw.get(8..10).and_then(|s| s.parse::<u32>().ok()) else {
        return false;
    };
    if year < 1970 || !(1..=12).contains(&month) {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    day >= 1 && day <= days_in_month
}

/// Convert `YYYY-MM-DD` to days since Unix epoch (1970-01-01).
#[must_use]
pub fn ymd_to_epoch_days(raw: &str) -> Option<i64> {
    if !is_valid_ymd(raw) {
        return None;
    }
    let year: i64 = raw.get(0..4)?.parse().ok()?;
    let month: i64 = raw.get(5..7)?.parse().ok()?;
    let day: i64 = raw.get(8..10)?.parse().ok()?;
    // Civil-from-days algorithm (Howard Hinnant), days relative to 1970-01-01.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Staleness threshold: collection override, then path-based defaults (90/180 days).
#[must_use]
pub fn stale_threshold_days(rel_path: &str, cfg: &KbCollectionConfig) -> i64 {
    if let Some(days) = cfg.stale_days {
        return days.max(0);
    }
    if rel_path.contains("/pages/service/") || rel_path.contains("/pages/runbook/") {
        90
    } else {
        180
    }
}

/// Four-state verification: `fresh | stale | unverified | invalid`.
#[must_use]
pub fn verification_state(
    verified_at: Option<&str>,
    threshold_days: i64,
    today_epoch_days: i64,
) -> VerificationState {
    match verified_at.map(str::trim) {
        None | Some("") => VerificationState::Unverified,
        Some(raw) => match ymd_to_epoch_days(raw) {
            None => VerificationState::Invalid,
            Some(days) => {
                if today_epoch_days.saturating_sub(days) > threshold_days {
                    VerificationState::Stale
                } else {
                    VerificationState::Fresh
                }
            }
        },
    }
}

/// Whole days since `verified_at` (`None` when missing or invalid).
#[must_use]
pub fn verification_age_days(verified_at: Option<&str>, today_epoch_days: i64) -> Option<i64> {
    let days = ymd_to_epoch_days(verified_at?.trim())?;
    Some(today_epoch_days.saturating_sub(days))
}

/// Stale flag for search results: only genuinely stale documents are flagged.
/// Unverified and invalid-date documents are not treated as stale.
#[must_use]
pub fn is_page_stale(
    verified_at: Option<&str>,
    threshold_days: i64,
    today_epoch_days: i64,
) -> bool {
    matches!(
        verification_state(verified_at, threshold_days, today_epoch_days),
        VerificationState::Stale
    )
}

/// Lint helper: only flag stale_document when a valid date is present and older than threshold.
#[must_use]
pub fn lint_stale_days(
    verified_at: &str,
    threshold_days: i64,
    today_epoch_days: i64,
) -> Option<i64> {
    let age = verification_age_days(Some(verified_at), today_epoch_days)?;
    (age > threshold_days).then_some(age)
}

/// Convert days since Unix epoch to `YYYY-MM-DD` (UTC civil date).
#[must_use]
pub fn epoch_days_to_ymd(days: i64) -> String {
    let z = days.saturating_add(719_468);
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_validation_and_stale_thresholds() {
        assert!(is_valid_ymd("2026-02-28"));
        assert!(!is_valid_ymd("2025-02-29"));
        assert!(is_valid_ymd("2024-02-29"));
        assert!(ymd_to_epoch_days("1970-01-01") == Some(0));
        let today = ymd_to_epoch_days("2026-05-01").unwrap_or(0);
        assert_eq!(
            verification_state(Some("2026-01-01"), 90, today),
            VerificationState::Stale
        );
        assert!(!is_page_stale(None, 90, 100));
        assert_eq!(
            verification_state(None, 90, 100),
            VerificationState::Unverified
        );
        assert_eq!(
            verification_state(Some("bad-date"), 90, 100),
            VerificationState::Invalid
        );
        assert_eq!(
            epoch_days_to_ymd(ymd_to_epoch_days("2026-12-18").unwrap_or(0)),
            "2026-12-18"
        );
        assert_eq!(
            lint_stale_days(
                "2026-01-01",
                10,
                ymd_to_epoch_days("2026-01-20").unwrap_or(0)
            ),
            Some(19)
        );
    }
}
