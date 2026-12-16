//! Pure sideband SSE / JSON token & prompt-cache telemetry parser for
//! Anthropic, OpenAI, and Gemini (zero I/O, zero protocol translation).

use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedUsage {
    pub model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
}

/// Incremental line-oriented accumulator tapped onto raw proxy response chunks.
#[derive(Debug, Default)]
pub struct SseUsageAccumulator {
    line_buf: String,
    pub usage: ParsedUsage,
}

impl SseUsageAccumulator {
    pub fn push_chunk(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        self.line_buf.push_str(&text);
        while let Some(pos) = self.line_buf.find('\n') {
            let line = self.line_buf[..pos].trim().to_owned();
            self.line_buf.drain(..=pos);
            self.process_line(&line);
        }
    }

    pub fn finish(&mut self) {
        let rem = self.line_buf.trim().to_owned();
        self.line_buf.clear();
        if !rem.is_empty() {
            self.process_line(&rem);
        }
    }

    fn process_line(&mut self, line: &str) {
        let payload = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        if payload.is_empty() || payload == "[DONE]" || !payload.starts_with('{') {
            return;
        }
        let Ok(json) = serde_json::from_str::<Value>(payload) else {
            return;
        };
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
        // Gemini `usageMetadata`.
        if let Some(u) = json.get("usageMetadata") {
            if let Some(v) = u.get("promptTokenCount").and_then(Value::as_i64) {
                self.usage.input_tokens = v;
            }
            if let Some(v) = u.get("candidatesTokenCount").and_then(Value::as_i64) {
                self.usage.output_tokens = v;
            }
            if let Some(v) = u.get("cachedContentTokenCount").and_then(Value::as_i64) {
                self.usage.cache_read_tokens = v;
            }
        }
    }

    fn apply_anthropic_or_openai_usage(&mut self, u: &Value) {
        if let Some(v) = u
            .get("input_tokens")
            .or_else(|| u.get("prompt_tokens"))
            .and_then(Value::as_i64)
        {
            self.usage.input_tokens = v;
        }
        if let Some(v) = u
            .get("output_tokens")
            .or_else(|| u.get("completion_tokens"))
            .and_then(Value::as_i64)
        {
            self.usage.output_tokens = v;
        }
        if let Some(v) = u
            .get("cache_read_input_tokens")
            .or_else(|| {
                u.get("prompt_tokens_details")
                    .and_then(|d| d.get("cached_tokens"))
            })
            .and_then(Value::as_i64)
        {
            self.usage.cache_read_tokens = v;
        }
        if let Some(v) = u.get("cache_creation_input_tokens").and_then(Value::as_i64) {
            self.usage.cache_write_tokens = v;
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
    fn parses_openai_and_gemini_usage() {
        let mut oai = SseUsageAccumulator::default();
        oai.push_chunk(
            b"data: {\"model\":\"gpt-4.1\",\"usage\":{\"prompt_tokens\":500,\"completion_tokens\":80,\"prompt_tokens_details\":{\"cached_tokens\":350}}}\n",
        );
        oai.finish();
        assert_eq!(oai.usage.model, "gpt-4.1");
        assert_eq!(oai.usage.cache_read_tokens, 350);

        let mut gem = SseUsageAccumulator::default();
        gem.push_chunk(
            b"{\"modelVersion\":\"gemini-2.5-pro\",\"usageMetadata\":{\"promptTokenCount\":900,\"candidatesTokenCount\":140,\"cachedContentTokenCount\":700}}",
        );
        gem.finish();
        assert_eq!(gem.usage.model, "gemini-2.5-pro");
        assert_eq!(gem.usage.cache_read_tokens, 700);
    }
}
