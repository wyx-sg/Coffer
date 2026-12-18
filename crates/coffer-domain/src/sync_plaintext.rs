//! Plaintext secret detection for pre-commit scanning (no I/O, reports no values).

use std::sync::LazyLock;

use regex::Regex;
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaintextHit {
    pub kind: String,
    pub line: usize,
}

struct Pattern {
    kind: &'static str,
    regex: Regex,
    assignment: bool,
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let specs: [(&str, &str, bool); 6] = [
        (
            "github_token",
            r"(?i)\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b",
            false,
        ),
        ("api_key", r"\bsk-(?:ant-)?[A-Za-z0-9_-]{20,}\b", false),
        ("slack_token", r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b", false),
        ("aws_access_key", r"\bAKIA[0-9A-Z]{16}\b", false),
        (
            "private_key",
            r"-----BEGIN (?:[A-Z0-9 ]+ )?PRIVATE KEY-----",
            false,
        ),
        (
            "secret_assignment",
            r#"(?i)\b(?:password|passwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token|token)\b\s*[:=]\s*["']?([A-Za-z0-9_\-./+=]{12,})["']?"#,
            true,
        ),
    ];
    specs
        .into_iter()
        .filter_map(|(kind, raw, assignment)| {
            Regex::new(raw).ok().map(|regex| Pattern {
                kind,
                regex,
                assignment,
            })
        })
        .collect()
});

fn line_of(content: &str, offset: usize) -> usize {
    content
        .get(..offset)
        .map(|prefix| prefix.bytes().filter(|b| *b == b'\n').count() + 1)
        .unwrap_or(1)
}

fn looks_like_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("example")
        || lower.contains("placeholder")
        || lower.contains("your")
        || lower.contains("redacted")
        || lower.contains("changeme")
        || lower.contains("dummy")
        || lower.contains("xxxx")
        || lower.contains("sample")
}

/// Scan text for token shapes and suspicious literal secret assignments.
#[must_use]
pub fn scan_text(content: &str) -> Vec<PlaintextHit> {
    let mut hits = Vec::new();
    for pattern in PATTERNS.iter() {
        for caps in pattern.regex.captures_iter(content) {
            let Some(full) = caps.get(0) else {
                continue;
            };
            if pattern.assignment {
                let Some(value) = caps.get(1).map(|m| m.as_str()) else {
                    continue;
                };
                if looks_like_placeholder(value) {
                    continue;
                }
            }
            hits.push(PlaintextHit {
                kind: pattern.kind.to_owned(),
                line: line_of(content, full.start()),
            });
        }
    }
    hits.sort();
    hits.dedup();
    hits
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Scan text for exact values of known secrets (length >= 8), reporting only lines.
#[must_use]
pub fn scan_known_values(content: &str, values: &[Zeroizing<Vec<u8>>]) -> Vec<PlaintextHit> {
    let haystack = content.as_bytes();
    let mut lines = Vec::new();
    for value in values {
        if value.len() < 8 {
            continue;
        }
        if let Some(offset) = find_bytes(haystack, value.as_slice()) {
            let line = haystack
                .get(..offset)
                .map(|prefix| prefix.iter().filter(|b| **b == b'\n').count() + 1)
                .unwrap_or(1);
            lines.push(line);
        }
    }
    lines.sort_unstable();
    lines.dedup();
    lines
        .into_iter()
        .map(|line| PlaintextHit {
            kind: "known_secret".to_owned(),
            line,
        })
        .collect()
}

static GIT_URL_CRED_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"([A-Za-z][A-Za-z0-9+.-]*://)[^/@\s]+@").ok());
static GIT_TOKEN_RE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-(?:ant-)?[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9-]{10,}|AKIA[0-9A-Z]{16})\b",
    )
    .ok()
});
static GIT_AUTH_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(authorization:\s*(?:bearer|token|basic)\s+)[^\s]+").ok());
static GIT_QUERY_TOKEN_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)([?&](?:token|access_token|api_key|key)=)[^&\s]+").ok());

/// Redact credentials and token shapes from git stderr/stdout before showing it.
#[must_use]
pub fn sanitize_git_text(raw: &str) -> String {
    let mut text = raw.to_owned();
    if let Some(regex) = GIT_URL_CRED_RE.as_ref() {
        text = regex.replace_all(&text, "$1").into_owned();
    }
    if let Some(regex) = GIT_TOKEN_RE.as_ref() {
        text = regex.replace_all(&text, "<redacted>").into_owned();
    }
    if let Some(regex) = GIT_AUTH_RE.as_ref() {
        text = regex.replace_all(&text, "$1<redacted>").into_owned();
    }
    if let Some(regex) = GIT_QUERY_TOKEN_RE.as_ref() {
        text = regex.replace_all(&text, "$1<redacted>").into_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tokens_and_assignments_without_returning_values() {
        let doc = "hello\nkey = \"ghp_1234567890abcdefghijklmnop\"\npassword: super-secret-password-123\npassword: your-example-placeholder\n";
        let hits = scan_text(doc);
        assert!(hits.iter().any(|h| h.kind == "github_token" && h.line == 2));
        assert!(
            hits.iter()
                .any(|h| h.kind == "secret_assignment" && h.line == 3)
        );
        assert!(!hits.iter().any(|h| h.line == 4));
        let values = vec![Zeroizing::new(b"known-secret-value".to_vec())];
        let known = scan_known_values("a\nknown-secret-value\n", &values);
        assert_eq!(known.len(), 1);
        assert_eq!(known.first().map(|h| h.line), Some(2));
        assert_eq!(known.first().map(|h| h.kind.as_str()), Some("known_secret"));
    }

    #[test]
    fn sanitizes_git_output_tokens_and_url_credentials() {
        let raw = "fatal: https://user:ghp_1234567890abcdefghijklmnop@github.com/x.git Authorization: Bearer abc123 ?token=xyz";
        let clean = sanitize_git_text(raw);
        assert!(!clean.contains("ghp_"));
        assert!(!clean.contains("user:"));
        assert!(!clean.contains("abc123"));
        assert!(!clean.contains("xyz"));
    }
}
