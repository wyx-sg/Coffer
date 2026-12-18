//! v1 reach.json helpers for global provider/MCP enabled state.

use std::fs;
use std::path::Path;

use serde_json::Value;

fn collect_bools(value: &Value, found: &mut bool, any: &mut bool) {
    match value {
        Value::Bool(b) => {
            *found = true;
            if *b {
                *any = true;
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_bools(v, found, any);
            }
        }
        Value::Array(items) => {
            for v in items {
                collect_bools(v, found, any);
            }
        }
        _ => {}
    }
}

fn walk_reach(value: &Value, name: &str, found: &mut bool, any: &mut bool) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if k == name {
                    collect_bools(v, found, any);
                }
                walk_reach(v, name, found, any);
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(map) = item.as_object()
                    && map
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n == name)
                {
                    collect_bools(item, found, any);
                }
                walk_reach(item, name, found, any);
            }
        }
        _ => {}
    }
}

pub fn reach_enabled(reach: &Value, name: &str) -> Option<bool> {
    let mut found = false;
    let mut any_enabled = false;
    walk_reach(reach, name, &mut found, &mut any_enabled);
    found.then_some(any_enabled)
}

pub fn read_reach(source: &Path) -> Option<Value> {
    let raw = fs::read_to_string(source.join("local/reach.json")).ok()?;
    serde_json::from_str(&raw).ok()
}
