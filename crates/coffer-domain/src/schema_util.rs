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
        let Some(inner) = rest.get(..end) else {
            return false;
        };
        let Some(tail) = rest.get(end + 1..) else {
            return false;
        };
        let inner_pat = inner.strip_suffix('$').unwrap_or(inner);
        let Ok(negated_re) = Regex::new(&format!("^(?:{inner_pat})$")) else {
            return false;
        };
        let Ok(tail_re) = Regex::new(&format!("^(?:{tail})")) else {
            return false;
        };
        return !negated_re.is_match(text) && tail_re.is_match(text);
    }
    false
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
        _ => false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_patterns_fail_closed() {
        assert!(!pattern_matches("([unterminated", "anything"));
        assert!(!pattern_matches("^(?!([unterminated)x", "anything"));
        assert!(!pattern_matches("^(?![0-9]+$)([unterminated", "abc"));
        assert!(pattern_matches("^[a-z]+$", "abc"));
        assert!(!pattern_matches("^[a-z]+$", "123"));
    }

    #[test]
    fn unknown_schema_types_fail_closed() {
        assert!(!type_matches("mystery", &json!("x")));
        assert!(type_matches("integer", &json!(1)));
        assert!(!type_matches("integer", &json!(1.5)));
        assert!(type_matches("object", &json!({})));
        assert!(!type_matches("array", &json!({})));
    }
}
