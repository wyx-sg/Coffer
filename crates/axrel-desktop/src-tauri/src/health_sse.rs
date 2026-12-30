//! Streaming UTF-8-safe Server-Sent Events parser for `/v1/events`.

use serde_json::Value;

const MAX_SSE_DATA_BYTES: usize = 256 * 1024;

#[derive(Debug, Default)]
pub(crate) struct SseParser {
    pending: Vec<u8>,
    event: String,
    data_lines: Vec<String>,
    data_bytes: usize,
}

impl SseParser {
    pub(crate) fn feed(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.pending.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(idx) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line_bytes: Vec<u8> = self.pending.drain(..=idx).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data_lines.is_empty() {
                    let event_name = std::mem::take(&mut self.event);
                    let data = self.data_lines.join("\n");
                    self.data_lines.clear();
                    self.data_bytes = 0;
                    events.push((event_name, data));
                } else {
                    self.event.clear();
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("event:") {
                self.event = rest.trim().to_owned();
                continue;
            }
            if let Some(rest) = line.strip_prefix("data:") {
                let value = rest.strip_prefix(' ').unwrap_or(rest);
                self.data_bytes = self.data_bytes.saturating_add(value.len());
                if self.data_bytes > MAX_SSE_DATA_BYTES {
                    self.event.clear();
                    self.data_lines.clear();
                    self.data_bytes = 0;
                } else {
                    self.data_lines.push(value.to_owned());
                }
            }
        }
        if self.pending.len() > 64 * 1024 {
            self.pending.clear();
            self.event.clear();
            self.data_lines.clear();
            self.data_bytes = 0;
        }
        events
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum SsePayload {
    Notification {
        title: String,
        text: String,
        resolved: bool,
    },
    KnowledgeChanged(Value),
    Ignore,
}

pub(crate) fn parse_sse_payload(event: &str, data: &str) -> SsePayload {
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return SsePayload::Ignore;
    };
    if event == "knowledge.changed" {
        return SsePayload::KnowledgeChanged(value);
    }
    if !event.is_empty() && event != "system_notification" {
        return SsePayload::Ignore;
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Axrel notification")
        .to_owned();
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let resolved = value
        .get("resolved")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    SsePayload::Notification {
        title,
        text,
        resolved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_knowledge_and_system_events_separately() {
        assert_eq!(
            parse_sse_payload(
                "knowledge.changed",
                r#"{"event":"knowledge.changed","reason":"external_change","added":1,"updated":0,"removed":0}"#
            ),
            SsePayload::KnowledgeChanged(serde_json::json!({
                "event": "knowledge.changed",
                "reason": "external_change",
                "added": 1,
                "updated": 0,
                "removed": 0
            }))
        );
        assert_eq!(
            parse_sse_payload(
                "system_notification",
                r#"{"title":"Alert","text":"Down","resolved":false}"#
            ),
            SsePayload::Notification {
                title: "Alert".to_owned(),
                text: "Down".to_owned(),
                resolved: false
            }
        );
        assert_eq!(
            parse_sse_payload("other.event", r#"{"title":"Ignored"}"#),
            SsePayload::Ignore
        );
    }

    #[test]
    fn preserves_split_multibyte_utf8_across_chunks() {
        let payload = r#"{"title":"警报","text":"中文消息","resolved":false}"#;
        let wire = format!("event: system_notification\ndata: {payload}\n\n");
        let cutoff = wire.find('警').unwrap() + 1;
        let (first, second) = wire.as_bytes().split_at(cutoff);
        let mut parser = SseParser::default();
        assert!(parser.feed(first).is_empty());
        let events = parser.feed(second);
        assert_eq!(events.len(), 1);
        let (event, data) = events.first().cloned().unwrap();
        assert_eq!(event, "system_notification");
        assert_eq!(data, payload);
        assert_eq!(
            parse_sse_payload(&event, &data),
            SsePayload::Notification {
                title: "警报".to_owned(),
                text: "中文消息".to_owned(),
                resolved: false,
            }
        );
    }

    #[test]
    fn dispatches_multiline_data_only_on_blank_line_terminator() {
        let mut parser = SseParser::default();
        assert!(
            parser
                .feed(b"event: system_notification\ndata: {\ndata: \"title\":\"Multi\"\n")
                .is_empty()
        );
        let events = parser.feed(b"data: }\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "system_notification");
        assert_eq!(events[0].1, "{\n\"title\":\"Multi\"\n}");
    }
}
