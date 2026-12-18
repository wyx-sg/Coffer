//! Schema combinator checks (allOf/anyOf/oneOf/not/if-then-else).

use serde_json::{Map, Value};

use crate::schema_validate::{Issue, check_node, node_is_valid, pointer, push};

pub(crate) fn check_combinators(
    root: &Value,
    obj: &Map<String, Value>,
    value: &Value,
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    let path = pointer(path_parts);
    if let Some(all) = obj.get("allOf").and_then(Value::as_array) {
        for subschema in all {
            check_node(root, subschema, value, path_parts, issues, depth + 1);
        }
    }
    if let Some(any) = obj.get("anyOf").and_then(Value::as_array)
        && !any
            .iter()
            .any(|schema| node_is_valid(root, schema, value, depth + 1))
    {
        push(
            issues,
            &path,
            "anyOf",
            "value does not match any allowed schema".to_owned(),
        );
    }
    if let Some(one) = obj.get("oneOf").and_then(Value::as_array) {
        let count = one
            .iter()
            .filter(|schema| node_is_valid(root, schema, value, depth + 1))
            .count();
        if count != 1 {
            push(
                issues,
                &path,
                "oneOf",
                format!("expected exactly one matching schema, matched {count}"),
            );
        }
    }
    if let Some(not) = obj.get("not")
        && node_is_valid(root, not, value, depth + 1)
    {
        push(
            issues,
            &path,
            "not",
            "value matches the forbidden schema".to_owned(),
        );
    }
    if let Some(cond) = obj.get("if") {
        if node_is_valid(root, cond, value, depth + 1) {
            if let Some(then) = obj.get("then") {
                check_node(root, then, value, path_parts, issues, depth + 1);
            }
        } else if let Some(otherwise) = obj.get("else") {
            check_node(root, otherwise, value, path_parts, issues, depth + 1);
        }
    }
}
