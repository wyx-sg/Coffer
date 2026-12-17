//! Pure trace/task identifier sanitization (zero I/O, zero wall clock).

pub const TRACE_HEADER: &str = "X-Coffer-Trace";
pub const TASK_HEADER: &str = "X-Coffer-Task-Id";
pub const MAX_ID_CHARS: usize = 64;

fn allowed(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-')
}

fn sanitize(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| allowed(*c))
        .take(MAX_ID_CHARS)
        .collect()
}

/// Sanitize an incoming trace ID or generate a 16-hex fallback.
#[must_use]
pub fn sanitize_trace_id(raw: Option<&str>, fallback_seed: u64) -> String {
    if let Some(value) = raw {
        let clean = sanitize(value);
        if !clean.is_empty() {
            return clean;
        }
    }
    format!("{fallback_seed:016x}")
}

/// Sanitize optional task ID; empty/invalid becomes `None`.
#[must_use]
pub fn sanitize_task_id(raw: Option<&str>) -> Option<String> {
    let value = raw?;
    let clean = sanitize(value);
    (!clean.is_empty()).then_some(clean)
}

/// Extract a task ID from a proxy path prefix `/t/<task_id>/<provider>/<rest>`.
#[must_use]
pub fn strip_task_path_prefix(path: &str) -> (Option<String>, &str) {
    let trimmed = path.trim_start_matches('/');
    let Some(rest) = trimmed.strip_prefix("t/") else {
        return (None, trimmed);
    };
    let Some((task_part, tail)) = rest.split_once('/') else {
        return (None, trimmed);
    };
    let Some(task_id) = sanitize_task_id(Some(task_part)) else {
        return (None, trimmed);
    };
    (Some(task_id), tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_trace_and_task_ids() {
        assert_eq!(sanitize_trace_id(Some("  abc-123  "), 1), "abc-123");
        assert_eq!(
            sanitize_trace_id(Some("bad\nline\x00x"), 0xabcdef),
            "badlinex"
        );
        assert_eq!(sanitize_trace_id(Some(""), 0x1a), "000000000000001a");
        assert_eq!(sanitize_trace_id(None, 7), "0000000000000007");
        let long = "a".repeat(100);
        assert_eq!(sanitize_trace_id(Some(&long), 1).len(), 64);
        assert_eq!(
            sanitize_task_id(Some("task-42")),
            Some("task-42".to_owned())
        );
        assert_eq!(sanitize_task_id(Some("bad !!!")), Some("bad".to_owned()));
        assert_eq!(sanitize_task_id(Some("  ")), None);
        let (task, rest) = strip_task_path_prefix("/t/task-99/anthropic/v1/messages");
        assert_eq!(task.as_deref(), Some("task-99"));
        assert_eq!(rest, "anthropic/v1/messages");
        let (task, rest) = strip_task_path_prefix("anthropic/v1/messages");
        assert!(task.is_none());
        assert_eq!(rest, "anthropic/v1/messages");
    }
}
