//! JSON-serialization and percent-encoding helpers matching v1 HTTP tool rendering.

use serde_json::Value;

pub(crate) fn scalar(value: &Value) -> String {
    match value {
        Value::Bool(true) => "true".to_owned(),
        Value::Bool(false) => "false".to_owned(),
        Value::Object(_) | Value::Array(_) => python_json_dumps(value, true),
        Value::Null => "null".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
    }
}

pub(crate) fn python_json_dumps(value: &Value, compact: bool) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(true) => "true".to_owned(),
        Value::Bool(false) => "false".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => python_json_string(s),
        Value::Array(items) => {
            let sep = if compact { "," } else { ", " };
            let body: Vec<String> = items
                .iter()
                .map(|item| python_json_dumps(item, compact))
                .collect();
            format!("[{}]", body.join(sep))
        }
        Value::Object(map) => {
            let sep = if compact { "," } else { ", " };
            let colon = if compact { ":" } else { ": " };
            let body: Vec<String> = map
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}{colon}{}",
                        python_json_string(k),
                        python_json_dumps(v, compact)
                    )
                })
                .collect();
            format!("{{{}}}", body.join(sep))
        }
    }
}

pub(crate) fn python_json_string(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(&mut out, "\\u{:04x}", c as u32);
            }
            c if (c as u32) < 0x80 => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(&mut out, "\\u{:04x}", unit);
                }
            }
        }
    }
    out.push('"');
    out
}

pub(crate) fn percent_encode(text: &str, safe_slash: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved || (safe_slash && byte == b'/') {
            out.push(char::from(byte));
        } else {
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}
