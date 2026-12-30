//! Streaming secret masking for `axrel run` and MCP/HTTP tool outputs (pure, zero I/O).
//! Uses Aho-Corasick linear-time multi-pattern matching and automatically expands raw
//! secrets into multiline, URL-encoded, and Base64 variants.

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use serde_json::Value;

/// Values shorter than this many bytes are not masked to avoid mangling normal output.
pub const MIN_MASKED_LENGTH: usize = 8;

#[derive(Debug, Clone)]
pub struct StreamMasker {
    automaton: Option<AhoCorasick>,
    max_len: usize,
    tail: Vec<u8>,
}

impl StreamMasker {
    #[must_use]
    pub fn new(secrets: &[Vec<u8>]) -> Self {
        let patterns = collect_patterns(secrets);
        let max_len = patterns.iter().map(Vec::len).max().unwrap_or(0);
        let automaton = if patterns.is_empty() {
            None
        } else {
            AhoCorasickBuilder::new()
                .match_kind(MatchKind::LeftmostLongest)
                .build(&patterns)
                .ok()
        };
        Self {
            automaton,
            max_len,
            tail: Vec::new(),
        }
    }

    #[must_use]
    pub fn has_patterns(&self) -> bool {
        self.automaton.is_some()
    }

    /// Feed a chunk and emit all bytes that can no longer be part of a secret.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<u8> {
        let Some(ac) = &self.automaton else {
            return chunk.to_vec();
        };
        self.tail.extend_from_slice(chunk);
        let replaced = replace_with_ac(ac, &self.tail);
        let keep = self.max_len.saturating_sub(1);
        if replaced.len() > keep {
            let split_at = replaced.len() - keep;
            let mut out = Vec::with_capacity(split_at);
            if let Some(prefix) = replaced.get(..split_at) {
                out.extend_from_slice(prefix);
            }
            self.tail = replaced
                .get(split_at..)
                .map(<[u8]>::to_vec)
                .unwrap_or_default();
            out
        } else {
            self.tail = replaced;
            Vec::new()
        }
    }

    /// Flush the remaining buffered bytes after the stream ends.
    pub fn flush(&mut self) -> Vec<u8> {
        let Some(ac) = &self.automaton else {
            return Vec::new();
        };
        let out = replace_with_ac(ac, &self.tail);
        self.tail.clear();
        out
    }

    /// Mask a complete byte slice in one shot without mutating stream state.
    #[must_use]
    pub fn mask_bytes(&self, input: &[u8]) -> Vec<u8> {
        let Some(ac) = &self.automaton else {
            return input.to_vec();
        };
        replace_with_ac(ac, input)
    }

    /// Mask a complete UTF-8 string in one shot.
    #[must_use]
    pub fn mask_str(&self, input: &str) -> String {
        if self.automaton.is_none() || input.is_empty() {
            return input.to_owned();
        }
        String::from_utf8_lossy(&self.mask_bytes(input.as_bytes())).into_owned()
    }

    /// Recursively mask all string keys and values inside a JSON value in place.
    pub fn mask_json_value(&self, value: &mut Value) {
        if self.automaton.is_none() {
            return;
        }
        match value {
            Value::String(s) => {
                *s = self.mask_str(s);
            }
            Value::Array(items) => {
                for item in items {
                    self.mask_json_value(item);
                }
            }
            Value::Object(map) => {
                let keys: Vec<String> = map.keys().cloned().collect();
                for key in keys {
                    if let Some(mut v) = map.remove(&key) {
                        self.mask_json_value(&mut v);
                        let masked_key = self.mask_str(&key);
                        map.insert(masked_key, v);
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

fn replace_with_ac(ac: &AhoCorasick, input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut last = 0usize;
    for mat in ac.find_iter(input) {
        if let Some(prefix) = input.get(last..mat.start()) {
            out.extend_from_slice(prefix);
        }
        out.extend_from_slice(b"***");
        last = mat.end();
    }
    if let Some(rest) = input.get(last..) {
        out.extend_from_slice(rest);
    }
    out
}

fn collect_patterns(secrets: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut raw: Vec<Vec<u8>> = Vec::new();
    for secret in secrets {
        push_variants(&mut raw, secret);
        if secret.iter().any(|&b| b == b'\n' || b == b'\r') {
            for line in secret.split(|&b| b == b'\n') {
                let trimmed = trim_bytes(line);
                push_variants(&mut raw, trimmed);
            }
        }
    }
    raw.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    raw.dedup();
    raw
}

fn push_variants(out: &mut Vec<Vec<u8>>, bytes: &[u8]) {
    if bytes.len() < MIN_MASKED_LENGTH {
        return;
    }
    out.push(bytes.to_vec());

    // URL-encoded variants (RFC 3986 uppercase + lowercase hex, plus '+' for space).
    let upper = percent_encode(bytes, true, false);
    if upper.len() >= MIN_MASKED_LENGTH && upper != bytes {
        out.push(upper);
    }
    // JSON-escaped variants (`\"`, `\\`, `\/`) for raw streaming logs/SSE/stdout where
    // `mask_json_value` is not applied.
    if bytes.iter().any(|&b| matches!(b, b'"' | b'\\' | b'/')) {
        let mut json_esc = Vec::with_capacity(bytes.len() + 8);
        let mut json_esc_slash = Vec::with_capacity(bytes.len() + 8);
        for &b in bytes {
            match b {
                b'"' | b'\\' => {
                    json_esc.push(b'\\');
                    json_esc.push(b);
                    json_esc_slash.push(b'\\');
                    json_esc_slash.push(b);
                }
                b'/' => {
                    json_esc.push(b);
                    json_esc_slash.push(b'\\');
                    json_esc_slash.push(b);
                }
                _ => {
                    json_esc.push(b);
                    json_esc_slash.push(b);
                }
            }
        }
        if json_esc.len() >= MIN_MASKED_LENGTH && json_esc != bytes {
            out.push(json_esc);
        }
        if json_esc_slash.len() >= MIN_MASKED_LENGTH && json_esc_slash != bytes {
            out.push(json_esc_slash);
        }
    }
    let lower = percent_encode(bytes, false, false);
    if lower.len() >= MIN_MASKED_LENGTH && lower != bytes {
        out.push(lower);
    }
    if bytes.contains(&b' ') {
        let form_upper = percent_encode(bytes, true, true);
        if form_upper.len() >= MIN_MASKED_LENGTH {
            out.push(form_upper);
        }
        let form_lower = percent_encode(bytes, false, true);
        if form_lower.len() >= MIN_MASKED_LENGTH {
            out.push(form_lower);
        }
    }

    // Base64 variants (standard, unpadded, URL-safe) plus unaligned (1 and 2 byte
    // prefix offset) stable interior substrings so `Basic base64("user:" + secret)`
    // and embedded Base64 leaks cannot escape masking.
    for encoded in [
        STANDARD.encode(bytes),
        STANDARD_NO_PAD.encode(bytes),
        URL_SAFE_NO_PAD.encode(bytes),
    ] {
        let b = encoded.into_bytes();
        if b.len() >= MIN_MASKED_LENGTH {
            out.push(b);
        }
    }
    for pad in [0usize, 1, 2] {
        let mut padded = Vec::with_capacity(pad + bytes.len());
        padded.resize(pad, 0u8);
        padded.extend_from_slice(bytes);
        let skip_chars = match pad {
            0 => 0,
            1 => 2,
            _ => 3,
        };
        let drop_tail = usize::from(!(pad + bytes.len()).is_multiple_of(3));
        for encoded in [
            STANDARD_NO_PAD.encode(&padded),
            URL_SAFE_NO_PAD.encode(&padded),
        ] {
            let raw = encoded.as_bytes();
            let end = raw.len().saturating_sub(drop_tail);
            if end > skip_chars
                && let Some(slice) = raw.get(skip_chars..end)
                && slice.len() >= MIN_MASKED_LENGTH
            {
                out.push(slice.to_vec());
            }
        }
    }
}

fn percent_encode(bytes: &[u8], uppercase: bool, space_as_plus: bool) -> Vec<u8> {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
    let table = if uppercase { HEX_UPPER } else { HEX_LOWER };
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b);
        } else if space_as_plus && b == b' ' {
            out.push(b'+');
        } else {
            out.push(b'%');
            let hi = usize::from((b >> 4) & 0x0f);
            let lo = usize::from(b & 0x0f);
            if let (Some(&h), Some(&l)) = (table.get(hi), table.get(lo)) {
                out.push(h);
                out.push(l);
            }
        }
    }
    out
}

fn trim_bytes(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map(|idx| idx + 1)
        .unwrap_or(start);
    bytes.get(start..end.max(start)).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn masks_across_chunk_boundaries_and_flushes() {
        let secret = b"super-secret-token".to_vec();
        let mut masker = StreamMasker::new(&[secret]);
        let mut out = Vec::new();
        for chunk in [
            b"before super-".as_slice(),
            b"secret-token after".as_slice(),
        ] {
            out.extend(masker.feed(chunk));
        }
        out.extend(masker.flush());
        let text = String::from_utf8_lossy(&out).into_owned();
        assert!(text.contains("***"));
        assert!(!text.contains("super-secret-token"));
    }

    #[test]
    fn masks_multiline_secret_lines_and_skips_short_values() {
        let multi = b"line-one-long\nline-two-long".to_vec();
        let short = b"abc".to_vec();
        let mut masker = StreamMasker::new(&[multi, short]);
        let mut out = masker.feed(b"x line-two-long y abc");
        out.extend(masker.flush());
        let text = String::from_utf8_lossy(&out).into_owned();
        assert!(text.contains("***"));
        assert!(!text.contains("line-two-long"));
        assert!(text.contains("abc"));
    }

    #[test]
    fn masks_url_encoded_and_base64_variants_in_strings_and_json() {
        let secret = b"tok+en/with=chars&more".to_vec();
        let url_upper = "tok%2Ben%2Fwith%3Dchars%26more";
        let url_lower = "tok%2ben%2fwith%3dchars%26more";
        let b64_std = STANDARD.encode(&secret);
        let b64_url = URL_SAFE_NO_PAD.encode(&secret);
        let masker = StreamMasker::new(std::slice::from_ref(&secret));

        let mut payload = json!({
            "raw": "leak tok+en/with=chars&more here",
            "url_u": format!("https://x.test/?k={url_upper}"),
            "url_l": format!("https://x.test/?k={url_lower}"),
            "b64": format!("Basic {b64_std}"),
            "b64u": b64_url,
            "nested": [{"echo": b64_std}]
        });
        masker.mask_json_value(&mut payload);
        let rendered = payload.to_string();
        assert!(!rendered.contains("tok+en/with=chars&more"));
        assert!(!rendered.contains(url_upper));
        assert!(!rendered.contains(url_lower));
        assert!(!rendered.contains(&STANDARD.encode(&secret)));
        assert!(!rendered.contains(&URL_SAFE_NO_PAD.encode(&secret)));
        assert!(rendered.contains("***"));
    }

    #[test]
    fn masks_unaligned_base64_basic_auth_offsets_1_and_2_mod_3() {
        let secret = b"secret-token-987654321".to_vec();
        let masker = StreamMasker::new(std::slice::from_ref(&secret));
        for prefix in ["a:", "ab:", "user:", "admin:"] {
            let mut combined = prefix.as_bytes().to_vec();
            combined.extend_from_slice(&secret);
            combined.extend_from_slice(b":tail");
            let encoded = STANDARD.encode(&combined);
            let masked = masker.mask_str(&format!("Authorization: Basic {encoded}"));
            assert!(
                masked.contains("***") && !masked.contains(&encoded),
                "unaligned base64 leak survived for prefix={prefix:?}: {masked}"
            );
        }
    }
}
