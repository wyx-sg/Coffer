//! HTTP tool request rendering with v1-compatible hole, path, query and body semantics.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::HttpToolError;
use crate::http_render_json::{percent_encode, python_json_dumps, python_json_string, scalar};

/// Match `{name}` at the start of `text`; returns (consumed bytes, name).
fn hole_at(text: &str) -> Option<(usize, &str)> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'{') {
        return None;
    }
    let first = *bytes.get(1)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut end = 2;
    while let Some(byte) = bytes.get(end) {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-') {
            end += 1;
        } else {
            break;
        }
    }
    if bytes.get(end) != Some(&b'}') {
        return None;
    }
    text.get(1..end).map(|name| (end + 1, name))
}

/// Match `{env:NAME}` at the start of `text`; returns (consumed bytes, name).
fn env_at(text: &str) -> Option<(usize, &str)> {
    let rest = text.strip_prefix("{env:")?;
    let first = rest.bytes().next()?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut end = 1;
    while let Some(byte) = rest.as_bytes().get(end) {
        if byte.is_ascii_alphanumeric() || *byte == b'_' {
            end += 1;
        } else {
            break;
        }
    }
    if end > 64 || rest.as_bytes().get(end) != Some(&b'}') {
        return None;
    }
    rest.get(..end).map(|name| (end + "{env:".len() + 1, name))
}

fn substitute_env(
    text: &str,
    variables: &BTreeMap<String, String>,
    encode: impl Fn(&str) -> String,
) -> Result<String, HttpToolError> {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while let Some(offset) = text.get(pos..).and_then(|rest| rest.find('{')) {
        let start = pos + offset;
        if let Some(before) = text.get(pos..start) {
            out.push_str(before);
        }
        let Some(rest) = text.get(start..) else { break };
        if let Some((len, name)) = env_at(rest) {
            let value = variables
                .get(name)
                .ok_or_else(|| HttpToolError::MissingEnvVariable(name.to_owned()))?;
            out.push_str(&encode(value));
            pos = start + len;
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            pos = start + ch.len_utf8();
        } else {
            break;
        }
    }
    if let Some(tail) = text.get(pos..) {
        out.push_str(tail);
    }
    Ok(out)
}

fn fill_holes(
    template: &str,
    args: &Value,
    encode: bool,
    reject_dot_segment: bool,
) -> Result<Option<String>, HttpToolError> {
    let mut out = String::with_capacity(template.len());
    let mut pos = 0;
    while let Some(offset) = template.get(pos..).and_then(|rest| rest.find('{')) {
        let start = pos + offset;
        if let Some(before) = template.get(pos..start) {
            out.push_str(before);
        }
        let Some(rest) = template.get(start..) else {
            break;
        };
        if let Some((len, name)) = hole_at(rest) {
            let value = args.get(name);
            if value.is_none() || matches!(value, Some(Value::Null)) {
                return Ok(None);
            }
            let text = scalar(value.unwrap_or(&Value::Null));
            if reject_dot_segment && matches!(text.trim(), "." | "..") {
                return Err(HttpToolError::InvalidArguments(format!(
                    "path parameter '{name}' must not be '.' or '..'"
                )));
            }
            if encode {
                out.push_str(&percent_encode(&text, false));
            } else {
                out.push_str(&text);
            }
            pos = start + len;
            continue;
        }
        if let Some(ch) = rest.chars().next() {
            out.push(ch);
            pos = start + ch.len_utf8();
        } else {
            break;
        }
    }
    if let Some(tail) = template.get(pos..) {
        out.push_str(tail);
    }
    Ok(Some(out))
}

fn render_path(
    path_part: &str,
    args: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<String, HttpToolError> {
    let substituted = substitute_env(path_part, variables, |v| percent_encode(v, true))?;
    if substituted
        .split('/')
        .any(|segment| matches!(segment.trim(), "." | ".."))
    {
        return Err(HttpToolError::InvalidArguments(
            "path parameter values must not be '.' or '..'".to_owned(),
        ));
    }
    let mut missing = Vec::new();
    let mut pos = 0;
    while let Some(offset) = substituted.get(pos..).and_then(|rest| rest.find('{')) {
        let start = pos + offset;
        let Some(rest) = substituted.get(start..) else {
            break;
        };
        if let Some((len, name)) = hole_at(rest) {
            let value = args.get(name);
            if value.is_none() || matches!(value, Some(Value::Null)) {
                missing.push(name.to_owned());
            }
            pos = start + len;
        } else if let Some(ch) = rest.chars().next() {
            pos = start + ch.len_utf8();
        } else {
            break;
        }
    }
    if !missing.is_empty() {
        missing.sort();
        missing.dedup();
        return Err(HttpToolError::MissingPathParam(missing.join(", ")));
    }
    fill_holes(&substituted, args, true, true)?
        .ok_or_else(|| HttpToolError::MissingPathParam("unknown".to_owned()))
}

fn render_query(
    query_part: &str,
    args: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<Vec<String>, HttpToolError> {
    let mut pairs = Vec::new();
    for raw in query_part.split('&') {
        if raw.is_empty() {
            continue;
        }
        let (key_raw, value_raw) = raw.split_once('=').unwrap_or((raw, ""));
        let key = substitute_env(key_raw, variables, |v| v.to_owned())?;
        let value = substitute_env(value_raw, variables, |v| v.to_owned())?;
        if let Some((len, name)) = hole_at(&value)
            && len == value.len()
        {
            let Some(arg) = args.get(name) else { continue };
            if arg.is_null() {
                continue;
            }
            let values: Vec<&Value> = match arg {
                Value::Array(items) => items.iter().collect(),
                other => vec![other],
            };
            for item in values {
                pairs.push(format!(
                    "{}={}",
                    percent_encode(&key, false),
                    percent_encode(&scalar(item), false)
                ));
            }
            continue;
        }
        let Some(filled) = fill_holes(&value, args, false, false)? else {
            continue;
        };
        pairs.push(format!(
            "{}={}",
            percent_encode(&key, false),
            percent_encode(&filled, false)
        ));
    }
    Ok(pairs)
}

/// Render path and query portions of a tool path without the base URL.
pub fn render_http_request_target(
    path: &str,
    args: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<String, HttpToolError> {
    let (path_part, query_part) = path.split_once('?').unwrap_or((path, ""));
    let rendered = render_path(path_part, args, variables)?;
    let query = render_query(query_part, args, variables)?;
    if query.is_empty() {
        Ok(rendered)
    } else {
        Ok(format!("{rendered}?{}", query.join("&")))
    }
}

/// Render a header template, dropping it when a hole argument is absent.
pub fn render_header_template(
    template: &str,
    args: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<Option<String>, HttpToolError> {
    let substituted = substitute_env(template, variables, |v| v.to_owned())?;
    fill_holes(&substituted, args, false, false)
}

/// Render a JSON body template, distinguishing JSON strings from structural holes.
pub fn render_body_template(
    template: &str,
    args: &Value,
    variables: &BTreeMap<String, String>,
) -> Result<String, HttpToolError> {
    let mut out = String::with_capacity(template.len());
    let mut in_string = false;
    let mut pos = 0;
    while let Some(ch) = template.get(pos..).and_then(|rest| rest.chars().next()) {
        if in_string && ch == '\\' {
            let end = pos + ch.len_utf8();
            let escaped = template
                .get(end..)
                .and_then(|rest| rest.chars().next())
                .map_or(end, |next| end + next.len_utf8());
            if let Some(segment) = template.get(pos..escaped) {
                out.push_str(segment);
            }
            pos = escaped;
            continue;
        }
        if ch == '"' {
            in_string = !in_string;
            out.push(ch);
            pos += ch.len_utf8();
            continue;
        }
        if ch == '{'
            && let Some(rest) = template.get(pos..)
        {
            if let Some((len, name)) = env_at(rest) {
                let Some(value) = variables.get(name) else {
                    return Err(HttpToolError::MissingEnvVariable(name.to_owned()));
                };
                if in_string {
                    let dumped = python_json_string(value);
                    out.push_str(dumped.get(1..dumped.len().saturating_sub(1)).unwrap_or(""));
                } else {
                    out.push_str(value);
                }
                pos += len;
                continue;
            }
            if let Some((len, name)) = hole_at(rest) {
                let value = args.get(name);
                if in_string {
                    match value {
                        None | Some(Value::Null) => {}
                        Some(v) => {
                            let dumped = python_json_string(&scalar(v));
                            out.push_str(
                                dumped.get(1..dumped.len().saturating_sub(1)).unwrap_or(""),
                            );
                        }
                    }
                } else {
                    match value {
                        Some(v) => out.push_str(&python_json_dumps(v, false)),
                        None => out.push_str("null"),
                    }
                }
                pos += len;
                continue;
            }
        }
        out.push(ch);
        pos += ch.len_utf8();
    }
    serde_json::from_str::<Value>(&out)
        .map_err(|e| HttpToolError::InvalidBodyTemplate(e.to_string()))?;
    Ok(out)
}

/// Every argument hole named by a tool's path, headers and body template.
#[must_use]
pub fn template_holes(
    path: &str,
    headers: &BTreeMap<String, String>,
    body_template: Option<&str>,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut texts = vec![path];
    texts.extend(headers.values().map(String::as_str));
    if let Some(body) = body_template {
        texts.push(body);
    }
    for text in texts {
        let mut pos = 0;
        while let Some(offset) = text.get(pos..).and_then(|rest| rest.find('{')) {
            let start = pos + offset;
            let Some(rest) = text.get(start..) else { break };
            if let Some((len, name)) = hole_at(rest) {
                names.insert(name.to_owned());
                pos = start + len;
            } else if let Some(ch) = rest.chars().next() {
                pos = start + ch.len_utf8();
            } else {
                break;
            }
        }
    }
    names
}

/// Expand `{param}` holes in a single path segment string (percent-encoded).
pub fn render_path_template(path: &str, args: &Value) -> Result<String, HttpToolError> {
    render_http_request_target(path, args, &BTreeMap::new())
}

#[cfg(test)]
#[path = "http_render_tests.rs"]
mod tests;
