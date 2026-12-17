//! Streaming secret masking for `coffer run` child output (pure, zero I/O).

/// Values shorter than this many bytes are not masked to avoid mangling normal output.
pub const MIN_MASKED_LENGTH: usize = 8;

#[derive(Debug, Clone)]
pub struct StreamMasker {
    patterns: Vec<Vec<u8>>,
    max_len: usize,
    tail: Vec<u8>,
}

impl StreamMasker {
    #[must_use]
    pub fn new(secrets: &[Vec<u8>]) -> Self {
        let patterns = collect_patterns(secrets);
        let max_len = patterns.iter().map(Vec::len).max().unwrap_or(0);
        Self {
            patterns,
            max_len,
            tail: Vec::new(),
        }
    }

    #[must_use]
    pub fn has_patterns(&self) -> bool {
        !self.patterns.is_empty()
    }

    /// Feed a chunk and emit all bytes that can no longer be part of a secret.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<u8> {
        if self.patterns.is_empty() {
            return chunk.to_vec();
        }
        self.tail.extend_from_slice(chunk);
        let replaced = replace_all(&self.tail, &self.patterns);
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
        if self.patterns.is_empty() {
            return Vec::new();
        }
        let out = replace_all(&self.tail, &self.patterns);
        self.tail.clear();
        out
    }
}

fn collect_patterns(secrets: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut raw: Vec<Vec<u8>> = Vec::new();
    for secret in secrets {
        if secret.len() >= MIN_MASKED_LENGTH {
            raw.push(secret.clone());
        }
        if secret.iter().any(|&b| b == b'\n' || b == b'\r') {
            for line in secret.split(|&b| b == b'\n') {
                let trimmed = trim_bytes(line);
                if trimmed.len() >= MIN_MASKED_LENGTH {
                    raw.push(trimmed.to_vec());
                }
            }
        }
    }
    raw.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    raw.dedup();
    raw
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

fn replace_all(input: &[u8], patterns: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        let mut matched = None;
        for pat in patterns {
            if !pat.is_empty()
                && i + pat.len() <= input.len()
                && input.get(i..i + pat.len()) == Some(pat.as_slice())
            {
                matched = Some(pat.len());
                break;
            }
        }
        if let Some(len) = matched {
            out.extend_from_slice(b"***");
            i += len;
        } else {
            if let Some(&byte) = input.get(i) {
                out.push(byte);
            }
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
