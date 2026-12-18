//! Scalar, array and object keyword checks for HTTP tool argument schemas.

use regex::Regex;
use serde_json::{Map, Value};

use crate::schema_util::{json_equal, pattern_matches};
use crate::schema_validate::{Issue, check_node, node_is_valid, pointer, push};

pub(crate) fn check_number(
    obj: &Map<String, Value>,
    number: f64,
    path: &str,
    issues: &mut Vec<Issue>,
) {
    let minimum = obj.get("minimum").and_then(Value::as_f64);
    let maximum = obj.get("maximum").and_then(Value::as_f64);
    if let Some(min) = minimum
        && number < min
    {
        push(issues, path, "minimum", format!("value is less than {min}"));
    }
    if let Some(max) = maximum
        && number > max
    {
        push(
            issues,
            path,
            "maximum",
            format!("value is greater than {max}"),
        );
    }
    match obj.get("exclusiveMinimum") {
        Some(Value::Bool(true)) => {
            if let Some(min) = minimum
                && number <= min
            {
                push(
                    issues,
                    path,
                    "exclusiveMinimum",
                    format!("value must be greater than {min}"),
                );
            }
        }
        Some(Value::Number(limit)) => {
            if let Some(limit) = limit.as_f64()
                && number <= limit
            {
                push(
                    issues,
                    path,
                    "exclusiveMinimum",
                    format!("value must be greater than {limit}"),
                );
            }
        }
        _ => {}
    }
    match obj.get("exclusiveMaximum") {
        Some(Value::Bool(true)) => {
            if let Some(max) = maximum
                && number >= max
            {
                push(
                    issues,
                    path,
                    "exclusiveMaximum",
                    format!("value must be less than {max}"),
                );
            }
        }
        Some(Value::Number(limit)) => {
            if let Some(limit) = limit.as_f64()
                && number >= limit
            {
                push(
                    issues,
                    path,
                    "exclusiveMaximum",
                    format!("value must be less than {limit}"),
                );
            }
        }
        _ => {}
    }
    if let Some(multiple) = obj.get("multipleOf").and_then(Value::as_f64)
        && multiple > 0.0
    {
        let ratio = number / multiple;
        if (ratio - ratio.round()).abs() > 1e-9 {
            push(
                issues,
                path,
                "multipleOf",
                format!("value must be a multiple of {multiple}"),
            );
        }
    }
}

pub(crate) fn check_string(
    obj: &Map<String, Value>,
    text: &str,
    path: &str,
    issues: &mut Vec<Issue>,
) {
    let len = text.chars().count() as u64;
    if let Some(min) = obj.get("minLength").and_then(Value::as_u64)
        && len < min
    {
        push(
            issues,
            path,
            "minLength",
            format!("string is shorter than {min}"),
        );
    }
    if let Some(max) = obj.get("maxLength").and_then(Value::as_u64)
        && len > max
    {
        push(
            issues,
            path,
            "maxLength",
            format!("string is longer than {max}"),
        );
    }
    if let Some(pattern) = obj.get("pattern").and_then(Value::as_str)
        && !pattern_matches(pattern, text)
    {
        push(
            issues,
            path,
            "pattern",
            format!("string does not match {pattern:?}"),
        );
    }
}

fn check_array_length_and_contains(
    root: &Value,
    obj: &Map<String, Value>,
    items: &[Value],
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    let path = pointer(path_parts);
    if let Some(min) = obj.get("minItems").and_then(Value::as_u64)
        && (items.len() as u64) < min
    {
        push(
            issues,
            &path,
            "minItems",
            format!("array has fewer than {min} items"),
        );
    }
    if let Some(max) = obj.get("maxItems").and_then(Value::as_u64)
        && (items.len() as u64) > max
    {
        push(
            issues,
            &path,
            "maxItems",
            format!("array has more than {max} items"),
        );
    }
    if obj.get("uniqueItems").and_then(Value::as_bool) == Some(true) {
        let duplicate = items
            .iter()
            .enumerate()
            .any(|(i, a)| items.iter().skip(i + 1).any(|b| json_equal(a, b)));
        if duplicate {
            push(
                issues,
                &path,
                "uniqueItems",
                "array items must be unique".to_owned(),
            );
        }
    }
    if let Some(contains) = obj.get("contains")
        && !items
            .iter()
            .any(|item| node_is_valid(root, contains, item, depth + 1))
    {
        push(
            issues,
            &path,
            "contains",
            "array has no matching item".to_owned(),
        );
    }
}

pub(crate) fn check_array(
    root: &Value,
    obj: &Map<String, Value>,
    items: &[Value],
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    check_array_length_and_contains(root, obj, items, path_parts, issues, depth);
    let path = pointer(path_parts);
    let legacy_tuple = obj.get("items").is_some_and(Value::is_array);
    let prefix: Vec<&Value> = match obj.get("prefixItems").and_then(Value::as_array) {
        Some(list) => list.iter().collect(),
        None => match obj.get("items") {
            Some(Value::Array(list)) => list.iter().collect(),
            _ => Vec::new(),
        },
    };
    for (index, item) in items.iter().enumerate() {
        let mut next = path_parts.to_vec();
        next.push(index.to_string());
        if let Some(subschema) = prefix.get(index) {
            check_node(root, subschema, item, &next, issues, depth + 1);
            continue;
        }
        let rest_schema = if obj.get("prefixItems").is_some() {
            obj.get("items")
        } else if legacy_tuple {
            obj.get("additionalItems")
        } else {
            obj.get("items")
        };
        match rest_schema {
            Some(Value::Bool(false)) => push(
                issues,
                &path,
                "items",
                format!("unexpected item at index {index}"),
            ),
            Some(subschema @ Value::Object(_)) => {
                check_node(root, subschema, item, &next, issues, depth + 1);
            }
            _ => {}
        }
    }
}

fn check_object_presence(
    obj: &Map<String, Value>,
    map: &Map<String, Value>,
    path_parts: &[String],
    issues: &mut Vec<Issue>,
) {
    if let Some(required) = obj.get("required").and_then(Value::as_array) {
        for field in required.iter().filter_map(Value::as_str) {
            if !map.contains_key(field) {
                let mut next = path_parts.to_vec();
                next.push(field.to_owned());
                push(
                    issues,
                    &pointer(&next),
                    "required",
                    format!("'{field}' is required"),
                );
            }
        }
    }
    let path = pointer(path_parts);
    if let Some(min) = obj.get("minProperties").and_then(Value::as_u64)
        && (map.len() as u64) < min
    {
        push(
            issues,
            &path,
            "minProperties",
            format!("object has fewer than {min} properties"),
        );
    }
    if let Some(max) = obj.get("maxProperties").and_then(Value::as_u64)
        && (map.len() as u64) > max
    {
        push(
            issues,
            &path,
            "maxProperties",
            format!("object has more than {max} properties"),
        );
    }
    if let Some(dep) = obj.get("dependentRequired").and_then(Value::as_object) {
        for (owner, needed) in dep {
            if !map.contains_key(owner) {
                continue;
            }
            let Some(list) = needed.as_array() else {
                continue;
            };
            for name in list.iter().filter_map(Value::as_str) {
                if !map.contains_key(name) {
                    let mut next = path_parts.to_vec();
                    next.push(name.to_owned());
                    push(
                        issues,
                        &pointer(&next),
                        "dependentRequired",
                        format!("'{name}' is required with '{owner}'"),
                    );
                }
            }
        }
    }
    if let Some(names_schema) = obj.get("propertyNames") {
        for name in map.keys() {
            check_node(
                names_schema,
                names_schema,
                &Value::String(name.clone()),
                path_parts,
                issues,
                1,
            );
        }
    }
}

fn check_object_entry(
    root: &Value,
    obj: &Map<String, Value>,
    name: &str,
    item: &Value,
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    let mut next = path_parts.to_vec();
    next.push(name.to_owned());
    let properties = obj.get("properties").and_then(Value::as_object);
    if let Some(subschema) = properties.and_then(|p| p.get(name)) {
        check_node(root, subschema, item, &next, issues, depth + 1);
    }
    let mut matched_pattern = false;
    if let Some(patterns) = obj.get("patternProperties").and_then(Value::as_object) {
        for (pattern, subschema) in patterns {
            match Regex::new(pattern) {
                Ok(re) => {
                    if re.is_match(name) {
                        matched_pattern = true;
                        check_node(root, subschema, item, &next, issues, depth + 1);
                    }
                }
                Err(_) => push(
                    issues,
                    &pointer(path_parts),
                    "patternProperties",
                    format!("invalid pattern {pattern:?}"),
                ),
            }
        }
    }
    let known = properties.is_some_and(|p| p.contains_key(name));
    if !known
        && !matched_pattern
        && let Some(extra) = obj.get("additionalProperties")
    {
        match extra {
            Value::Bool(false) => push(
                issues,
                &pointer(&next),
                "additionalProperties",
                format!("'{name}' is not allowed"),
            ),
            subschema @ Value::Object(_) => {
                check_node(root, subschema, item, &next, issues, depth + 1);
            }
            _ => {}
        }
    }
}

pub(crate) fn check_object(
    root: &Value,
    obj: &Map<String, Value>,
    map: &Map<String, Value>,
    path_parts: &[String],
    issues: &mut Vec<Issue>,
    depth: usize,
) {
    check_object_presence(obj, map, path_parts, issues);
    for (name, item) in map {
        check_object_entry(root, obj, name, item, path_parts, issues, depth);
    }
}
