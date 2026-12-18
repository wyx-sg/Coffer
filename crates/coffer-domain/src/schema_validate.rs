//! JSON Schema validation subset for declarative HTTP tool arguments (v1-compatible).

use serde_json::Value;

use crate::schema_util::{json_equal, resolve_ref, type_matches};

const MAX_ERRORS: usize = 50;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub(crate) struct Issue {
    pub(crate) path: String,
    pub(crate) keyword: &'static str,
    pub(crate) message: String,
}

pub(crate) fn pointer(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        out.push('/');
        out.push_str(&part.replace('~', "~0").replace('/', "~1"));
    }
    out
}

pub(crate) fn push(issues: &mut Vec<Issue>, path: &str, keyword: &'static str, message: String) {
    if issues.len() < MAX_ERRORS {
        issues.push(Issue {
            path: path.to_owned(),
            keyword,
            message,
        });
    }
}

pub(crate) fn check_node(
    root: &Value,
    schema: &Value,
    value: &Value,
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    if issues.len() >= MAX_ERRORS {
        return;
    }
    if depth > MAX_DEPTH {
        push(
            issues,
            &pointer(path_parts),
            "$ref",
            "schema reference chain is too deep".to_owned(),
        );
        return;
    }
    let path = pointer(path_parts);
    let obj = match schema {
        Value::Bool(true) => return,
        Value::Bool(false) => {
            push(
                issues,
                &path,
                "false",
                "schema rejects every value".to_owned(),
            );
            return;
        }
        Value::Object(map) => map,
        _ => return,
    };
    if let Some(reference) = obj.get("$ref").and_then(Value::as_str) {
        match resolve_ref(root, reference) {
            Some(target) => check_node(root, target, value, path_parts, issues, depth + 1),
            None => push(
                issues,
                &path,
                "$ref",
                format!("$ref {reference:?} cannot be resolved"),
            ),
        }
    }
    if !check_type(obj, value, &path, issues) {
        return;
    }
    if obj.get("nullable").and_then(Value::as_bool) == Some(true) && value.is_null() {
        return;
    }
    if let Some(expected) = obj.get("enum").and_then(Value::as_array)
        && !expected.iter().any(|item| json_equal(item, value))
    {
        push(
            issues,
            &path,
            "enum",
            "value is not one of the allowed values".to_owned(),
        );
    }
    if let Some(expected) = obj.get("const")
        && !json_equal(expected, value)
    {
        push(
            issues,
            &path,
            "const",
            format!("expected constant {expected}"),
        );
    }
    if let Some(number) = value.as_f64() {
        crate::schema_validate_kinds::check_number(obj, number, &path, issues);
    }
    if let Some(text) = value.as_str() {
        crate::schema_validate_kinds::check_string(obj, text, &path, issues);
    }
    if let Some(items) = value.as_array() {
        crate::schema_validate_kinds::check_array(root, obj, items, path_parts, issues, depth);
    }
    if let Some(map) = value.as_object() {
        crate::schema_validate_kinds::check_object(root, obj, map, path_parts, issues, depth);
    }
    crate::schema_validate_logic::check_combinators(root, obj, value, path_parts, issues, depth);
}

fn check_type(
    obj: &serde_json::Map<String, Value>,
    value: &Value,
    path: &str,
    issues: &mut Vec<Issue>,
) -> bool {
    let Some(type_spec) = obj.get("type") else {
        return true;
    };
    let names: Vec<&str> = match type_spec {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let nullable = obj.get("nullable").and_then(Value::as_bool) == Some(true);
    let allowed =
        names.iter().any(|name| type_matches(name, value)) || (nullable && value.is_null());
    if allowed {
        return true;
    }
    push(
        issues,
        path,
        "type",
        format!("expected {}", names.join(" or ")),
    );
    false
}

pub(crate) fn node_is_valid(root: &Value, schema: &Value, value: &Value, depth: usize) -> bool {
    let mut issues = Vec::new();
    check_node(root, schema, value, &[], &mut issues, depth);
    issues.is_empty()
}

/// Validate arguments against a tool's JSON Schema. Empty/absent schema accepts any value.
pub fn validate_tool_arguments(schema: Option<&Value>, value: &Value) -> Result<(), String> {
    let Some(schema) = schema else {
        return Ok(());
    };
    if schema.is_null() {
        return Ok(());
    }
    let mut issues = Vec::new();
    check_node(schema, schema, value, &[], &mut issues, 0);
    if issues.is_empty() {
        return Ok(());
    }
    let lines: Vec<String> = issues
        .iter()
        .take(MAX_ERRORS)
        .map(|issue| {
            let path = if issue.path.is_empty() {
                "/"
            } else {
                &issue.path
            };
            format!("{path} ({}): {}", issue.keyword, issue.message)
        })
        .collect();
    Err(lines.join("; "))
}
