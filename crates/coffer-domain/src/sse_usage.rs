//! Pure sideband SSE / JSON token & prompt-cache telemetry parser for
//! Anthropic, OpenAI, and Gemini (zero I/O, zero protocol translation).
//!
//! Normalizes `input_tokens` across all three providers to **non-cached input tokens**
//! so `total_input = input_tokens + cache_read_tokens` and `cache_hit_ratio_pct`
//! are directly comparable across Anthropic, OpenAI, and Gemini.

use serde_json::Value;

/// Maximum buffered bytes for a single SSE/JSON line (prevents OOM on malformed streams).
pub const MAX_SSE_LINE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedUsage {
    pub model: String,
    /// Non-cached input tokens (already excludes `cache_read_tokens` for OpenAI/Gemini).
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
}

/// Incremental byte-oriented line accumulator tapped onto raw proxy response chunks.
#[derive(Debug, Default)]
pub struct SseUsageAccumulator {
    line_buf: Vec<u8>,
    raw_json_buf: Vec<u8>,
    raw_json_overflow: bool,
    parsed_any_json: bool,
    discarding_oversized: bool,
    pub usage: ParsedUsage,
}

impl SseUsageAccumulator {
    pub fn push_chunk(&mut self, bytes: &[u8]) {
        if !self.parsed_any_json && !self.raw_json_overflow {
            if self.raw_json_buf.len().saturating_add(bytes.len()) <= MAX_SSE_LINE_BYTES {
                self.raw_json_buf.extend_from_slice(bytes);
            } else {
                self.raw_json_buf.clear();
                self.raw_json_overflow = true;
            }
        }
        let mut cursor = bytes;
        while let Some(pos) = cursor.iter().position(|&b| b == b'\n') {
            if let Some(segment) = cursor.get(..pos) {
                if !self.discarding_oversized {
                    if self.line_buf.len().saturating_add(segment.len()) <= MAX_SSE_LINE_BYTES {
                        self.line_buf.extend_from_slice(segment);
                        let owned = std::mem::take(&mut self.line_buf);
                        self.process_line_bytes(&owned);
                    } else {
                        self.line_buf.clear();
                    }
                } else {
                    self.discarding_oversized = false;
                }
            }
            cursor = cursor.get(pos + 1..).unwrap_or(&[]);
        }
        if !cursor.is_empty() && !self.discarding_oversized {
            if self.line_buf.len().saturating_add(cursor.len()) <= MAX_SSE_LINE_BYTES {
                self.line_buf.extend_from_slice(cursor);
            } else {
                self.line_buf.clear();
                self.discarding_oversized = true;
            }
        }
    }

    pub fn finish(&mut self) {
        if !self.discarding_oversized && !self.line_buf.is_empty() {
            let owned = std::mem::take(&mut self.line_buf);
            self.process_line_bytes(&owned);
        }
        // Fallback for pretty-printed multi-line non-SSE JSON responses (e.g. Gemini `:generateContent`).
        if !self.parsed_any_json && !self.raw_json_overflow && !self.raw_json_buf.is_empty() {
            let decoded = String::from_utf8_lossy(&self.raw_json_buf);
            let trimmed = decoded.trim();
            if trimmed.starts_with('{')
                && let Ok(json) = serde_json::from_str::<Value>(trimmed)
            {
                self.ingest_json(&json);
            }
        }
        self.line_buf.clear();
        self.raw_json_buf.clear();
        self.discarding_oversized = false;
    }

    fn process_line_bytes(&mut self, raw: &[u8]) {
        let decoded = String::from_utf8_lossy(raw);
        let line = decoded.trim();
        let payload = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        if payload.is_empty() || payload == "[DONE]" || !payload.starts_with('{') {
            return;
        }
        let Ok(json) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        self.parsed_any_json = true;
        self.raw_json_buf.clear();
        self.ingest_json(&json);
    }

    fn ingest_json(&mut self, json: &Value) {
        if let Some(m) = json.get("model").and_then(Value::as_str) {
            self.usage.model = m.to_owned();
        } else if let Some(m) = json
            .get("message")
            .and_then(|msg| msg.get("model"))
            .and_then(Value::as_str)
        {
            self.usage.model = m.to_owned();
        } else if let Some(m) = json.get("modelVersion").and_then(Value::as_str) {
            self.usage.model = m.to_owned();
        }

        // Anthropic `message_start` wraps usage inside `message.usage`.
        if let Some(u) = json.get("message").and_then(|m| m.get("usage")) {
            self.apply_anthropic_or_openai_usage(u);
        }
        // Anthropic `message_delta` / non-streaming & OpenAI top-level `usage`.
        if let Some(u) = json.get("usage") {
            self.apply_anthropic_or_openai_usage(u);
        }
        // Gemini `usageMetadata` (`promptTokenCount` includes `cachedContentTokenCount`).
        if let Some(u) = json.get("usageMetadata") {
            let cached = u
                .get("cachedContentTokenCount")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .max(0);
            if u.get("cachedContentTokenCount").is_some() {
                self.usage.cache_read_tokens = cached;
            }
            if let Some(prompt_total) = u.get("promptTokenCount").and_then(Value::as_i64) {
                let effective_cached = if u.get("cachedContentTokenCount").is_some() {
                    cached
                } else {
                    self.usage.cache_read_tokens
                };
                self.usage.input_tokens = prompt_total.saturating_sub(effective_cached).max(0);
            }
            if let Some(v) = u.get("candidatesTokenCount").and_then(Value::as_i64) {
                self.usage.output_tokens = v.max(0);
            }
        }
    }

    fn apply_anthropic_or_openai_usage(&mut self, u: &Value) {
        let is_openai = u.get("prompt_tokens").is_some()
            || u.get("completion_tokens").is_some()
            || u.get("prompt_tokens_details").is_some();

        let openai_cached = u
            .get("prompt_tokens_details")
            .and_then(|d| d.get("cached_tokens"))
            .and_then(Value::as_i64)
            .map(|v| v.max(0));
        let anthropic_cached = u
            .get("cache_read_input_tokens")
            .and_then(Value::as_i64)
            .map(|v| v.max(0));

        if let Some(v) = anthropic_cached.or(openai_cached) {
            self.usage.cache_read_tokens = v;
        }
        if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_i64) {
            self.usage.cache_write_tokens = v.max(0);
        }

        if let Some(v) = u.get("input_tokens").and_then(Value::as_i64) {
            // Anthropic (and OpenAI Responses API): check if `input_tokens_details.cached_tokens`
            // is present (OpenAI Responses API includes cached_tokens inside input_tokens).
            if let Some(resp_cached) = u
                .get("input_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(Value::as_i64)
            {
                let c = resp_cached.max(0);
                self.usage.cache_read_tokens = c;
                self.usage.input_tokens = v.saturating_sub(c).max(0);
            } else {
                self.usage.input_tokens = v.max(0);
            }
        } else if let Some(prompt_total) = u.get("prompt_tokens").and_then(Value::as_i64) {
            // OpenAI Chat Completions: `prompt_tokens` includes `cached_tokens`.
            let cached = openai_cached.unwrap_or(if is_openai {
                self.usage.cache_read_tokens
            } else {
                0
            });
            self.usage.input_tokens = prompt_total.saturating_sub(cached).max(0);
        }

        if let Some(v) = u
            .get("output_tokens")
            .or_else(|| u.get("completion_tokens"))
            .and_then(Value::as_i64)
        {
            self.usage.output_tokens = v.max(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anthropic_sse_stream_usage_and_cache() {
        let mut acc = SseUsageAccumulator::default();
        acc.push_chunk(
            b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-sonnet-4\",\"usage\":{\"input_tokens\":120,\"cache_read_input_tokens\":4800,\"cache_creation_input_tokens\":200}}}\n\n",
        );
        acc.push_chunk(
            b"event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":310}}\n\n",
        );
        acc.finish();
        assert_eq!(acc.usage.model, "claude-sonnet-4");
        assert_eq!(acc.usage.input_tokens, 120);
        assert_eq!(acc.usage.output_tokens, 310);
        assert_eq!(acc.usage.cache_read_tokens, 4800);
        assert_eq!(acc.usage.cache_write_tokens, 200);
    }

    #[test]
    fn normalizes_openai_and_gemini_cached_tokens_out_of_input_tokens() {
        let mut oai = SseUsageAccumulator::default();
        oai.push_chunk(
            b"data: {\"model\":\"gpt-4.1\",\"usage\":{\"prompt_tokens\":500,\"completion_tokens\":80,\"prompt_tokens_details\":{\"cached_tokens\":350}}}\n",
        );
        oai.finish();
        assert_eq!(oai.usage.model, "gpt-4.1");
        assert_eq!(oai.usage.input_tokens, 150);
        assert_eq!(oai.usage.cache_read_tokens, 350);
        assert_eq!(oai.usage.output_tokens, 80);

        let mut gem = SseUsageAccumulator::default();
        gem.push_chunk(
            b"{\"modelVersion\":\"gemini-2.5-pro\",\"usageMetadata\":{\"promptTokenCount\":900,\"candidatesTokenCount\":140,\"cachedContentTokenCount\":700}}",
        );
        gem.finish();
        assert_eq!(gem.usage.model, "gemini-2.5-pro");
        assert_eq!(gem.usage.input_tokens, 200);
        assert_eq!(gem.usage.cache_read_tokens, 700);
        assert_eq!(gem.usage.output_tokens, 140);
    }

    #[test]
    fn handles_multibyte_utf8_split_across_chunks_and_oversized_lines() {
        let mut acc = SseUsageAccumulator::default();
        // Split a 3-byte Chinese UTF-8 character (`中` = E4 B8 AD) right across two chunks.
        let line = "data: {\"model\":\"模型-中文-测试\",\"usage\":{\"input_tokens\":42,\"output_tokens\":11}}\n";
        let raw = line.as_bytes();
        let split = raw.iter().position(|&b| b == 0xE4).unwrap() + 1;
        acc.push_chunk(&raw[..split]);
        acc.push_chunk(&raw[split..]);
        acc.finish();
        assert_eq!(acc.usage.model, "模型-中文-测试");
        assert_eq!(acc.usage.input_tokens, 42);
        assert_eq!(acc.usage.output_tokens, 11);

        // Oversized line is safely discarded without OOM and subsequent valid lines still parse.
        let mut bounded = SseUsageAccumulator::default();
        let huge = vec![b'a'; MAX_SSE_LINE_BYTES + 1024];
        bounded.push_chunk(&huge);
        bounded.push_chunk(b"\n");
        bounded.push_chunk(b"data: {\"model\":\"after-huge\",\"usage\":{\"input_tokens\":7}}\n");
        bounded.finish();
        assert_eq!(bounded.usage.model, "after-huge");
        assert_eq!(bounded.usage.input_tokens, 7);
    }

    #[test]
    fn parses_multiline_pretty_printed_gemini_json_response() {
        let pretty = concat!(
            "{\n",
            "  \"modelVersion\": \"gemini-2.5-flash\",\n",
            "  \"usageMetadata\": {\n",
            "    \"promptTokenCount\": 600,\n",
            "    \"candidatesTokenCount\": 90,\n",
            "    \"cachedContentTokenCount\": 400\n",
            "  }\n",
            "}\n"
        );
        let mut acc = SseUsageAccumulator::default();
        acc.push_chunk(&pretty.as_bytes()[..35]);
        acc.push_chunk(&pretty.as_bytes()[35..]);
        acc.finish();
        assert_eq!(acc.usage.model, "gemini-2.5-flash");
        assert_eq!(acc.usage.input_tokens, 200);
        assert_eq!(acc.usage.cache_read_tokens, 400);
        assert_eq!(acc.usage.output_tokens, 90);
    }
}
