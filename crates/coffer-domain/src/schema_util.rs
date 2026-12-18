//! Shared JSON Schema helper predicates for HTTP tool argument validation.

use regex::Regex;
use serde_json::Value;

pub(crate) fn pattern_matches(pattern: &str, text: &str) -> bool {
    if let Ok(re) = Regex::new(pattern) {
        return re.is_match(text);
    }
    // Translate the common `^(?!inner)rest` negative-lookahead spelling.
    if let Some(rest) = pattern.strip_prefix("^(?!")
        && let Some(end) = rest.find(')')
    {
        let inner = &rest[..end];
        let tail = &rest[end + 1..];
        let inner_pat = inner.strip_suffix('$').unwrap_or(inner);
        let negated = Regex::new(&format!("^(?:{inner_pat})$"))
            .map(|re| re.is_match(text))
            .unwrap_or(false);
        let tail_ok = Regex::new(&format!("^(?:{tail})"))
            .map(|re| re.is_match(text))
            .unwrap_or(true);
        return !negated && tail_ok;
    }
    true
}

pub(crate) fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x.as_f64().zip(y.as_f64()).is_some_and(|(x, y)| x == y)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| json_equal(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|other| json_equal(v, other)))
        }
        _ => a == b,
    }
}

pub(crate) fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => match value {
            Value::Number(n) => {
                n.as_i64().is_some()
                    || n.as_u64().is_some()
                    || n.as_f64().is_some_and(|f| f.fract() == 0.0)
            }
            _ => false,
        },
        _ => true,
    }
}

pub(crate) fn resolve_ref<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let raw = reference.strip_prefix('#')?;
    if raw.is_empty() {
        return Some(root);
    }
    let pointer = raw.strip_prefix('/')?;
    let mut node = root;
    for part in pointer.split('/') {
        let key = part.replace("~1", "/").replace("~0", "~");
        node = match node {
            Value::Object(map) => map.get(&key)?,
            Value::Array(items) => items.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(node)
}
