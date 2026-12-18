//! P2 structured three-way merge for Coffer-owned TOML configuration files.
//!
//! Scope is intentionally limited to `mcp.toml`, `providers.toml` and `skills.toml`.
//! Entries are matched by their `name` field inside the file's array-of-tables
//! (`[[server]]`, `[[provider]]`, `[[skill]]`). Non-conflicting changes on either
//! side are combined while preserving local formatting and comments through
//! `toml_edit`; any conflict or invalid input falls back to the caller's
//! whole-file newer-wins conflict path.

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TomlMergeResult {
    Merged(String),
    Conflict,
    Invalid,
}

struct MergeFailure;

#[must_use]
pub fn is_structured_merge_path(path: &str) -> bool {
    entry_key_for(path).is_some()
}

fn entry_key_for(path: &str) -> Option<&'static str> {
    match path {
        "mcp.toml" => Some("server"),
        "providers.toml" => Some("provider"),
        "skills.toml" => Some("skill"),
        _ => None,
    }
}

fn parse_document(text: &str) -> Option<DocumentMut> {
    text.parse::<DocumentMut>().ok()
}

fn canonical(item: &Item) -> Option<toml::Value> {
    let mut doc = DocumentMut::new();
    doc.as_table_mut().insert("value", item.clone());
    toml::from_str::<toml::Value>(&doc.to_string()).ok()
}

fn same_item(left: Option<&Item>, right: Option<&Item>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            let Some(left_value) = canonical(left) else {
                return false;
            };
            canonical(right).as_ref() == Some(&left_value)
        }
        _ => false,
    }
}

fn same_table(left: Option<&Table>, right: Option<&Table>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => same_item(
            Some(&Item::Table(left.clone())),
            Some(&Item::Table(right.clone())),
        ),
        _ => false,
    }
}

fn merge_presence(
    base: Option<&Item>,
    local: Option<&Item>,
    remote: Option<&Item>,
) -> Result<Option<Item>, MergeFailure> {
    if same_item(base, local) {
        return Ok(remote.cloned());
    }
    if same_item(base, remote) {
        return Ok(local.cloned());
    }
    if same_item(local, remote) {
        return Ok(local.cloned());
    }
    match (local, remote) {
        (Some(local_item), Some(remote_item)) => {
            let (Some(local_table), Some(remote_table)) =
                (local_item.as_table(), remote_item.as_table())
            else {
                return Err(MergeFailure);
            };
            let base_table = match base {
                Some(Item::Table(table)) => Some(table),
                Some(_) => return Err(MergeFailure),
                None => None,
            };
            merge_table(base_table, local_table, remote_table, None)
                .map(|table| Some(Item::Table(table)))
        }
        _ => Err(MergeFailure),
    }
}

fn entry_map(entries: &ArrayOfTables) -> Result<Vec<(String, &Table)>, MergeFailure> {
    let mut map: Vec<(String, &Table)> = Vec::new();
    for table in entries.iter() {
        let name = table
            .get("name")
            .and_then(Item::as_str)
            .ok_or(MergeFailure)?
            .to_owned();
        if name.is_empty() || map.iter().any(|(existing, _)| existing == &name) {
            return Err(MergeFailure);
        }
        map.push((name, table));
    }
    Ok(map)
}

fn lookup<'a>(map: &'a [(String, &'a Table)], name: &str) -> Option<&'a Table> {
    map.iter()
        .find_map(|(key, table)| (key == name).then_some(*table))
}

fn merge_entry_table(
    base: Option<&Table>,
    local: Option<&Table>,
    remote: Option<&Table>,
) -> Result<Option<Table>, MergeFailure> {
    if same_table(base, local) {
        return Ok(remote.cloned());
    }
    if same_table(base, remote) {
        return Ok(local.cloned());
    }
    if same_table(local, remote) {
        return Ok(local.cloned());
    }
    match (local, remote) {
        (Some(local_table), Some(remote_table)) => {
            merge_table(base, local_table, remote_table, None).map(Some)
        }
        _ => Err(MergeFailure),
    }
}

fn merge_entry_arrays(
    base: Option<&ArrayOfTables>,
    local: &ArrayOfTables,
    remote: &ArrayOfTables,
) -> Result<ArrayOfTables, MergeFailure> {
    let local_entries = entry_map(local)?;
    let remote_entries = entry_map(remote)?;
    let base_entries = match base {
        Some(entries) => Some(entry_map(entries)?),
        None => None,
    };
    let mut merged = ArrayOfTables::new();
    let mut names: Vec<String> = Vec::new();
    for (name, _) in &local_entries {
        names.push(name.clone());
    }
    for (name, _) in &remote_entries {
        if !names.iter().any(|existing| existing == name) {
            names.push(name.clone());
        }
    }
    for name in names {
        let base_entry = base_entries.as_deref().and_then(|map| lookup(map, &name));
        let local_entry = lookup(&local_entries, &name);
        let remote_entry = lookup(&remote_entries, &name);
        if let Some(table) = merge_entry_table(base_entry, local_entry, remote_entry)? {
            merged.push(table);
        }
    }
    Ok(merged)
}

fn merge_table(
    base: Option<&Table>,
    local: &Table,
    remote: &Table,
    entry_key: Option<&str>,
) -> Result<Table, MergeFailure> {
    let mut out = local.clone();
    let mut keys: Vec<String> = local.iter().map(|(key, _)| key.to_owned()).collect();
    for (key, _) in remote.iter() {
        if !keys.iter().any(|existing| existing == key) {
            keys.push(key.to_owned());
        }
    }
    for key in keys {
        let base_item = base.and_then(|table| table.get(&key));
        let local_item = local.get(&key);
        let remote_item = remote.get(&key);
        let merge_entries = entry_key.is_some_and(|expected| expected == key)
            && matches!(local_item, Some(Item::ArrayOfTables(_)))
            && matches!(remote_item, Some(Item::ArrayOfTables(_)));
        let merged = if merge_entries {
            if same_item(base_item, local_item) {
                remote_item.cloned()
            } else if same_item(base_item, remote_item) || same_item(local_item, remote_item) {
                local_item.cloned()
            } else {
                let base_entries = match base_item {
                    Some(Item::ArrayOfTables(entries)) => Some(entries),
                    Some(_) => return Err(MergeFailure),
                    None => None,
                };
                let local_entries = local_item
                    .and_then(Item::as_array_of_tables)
                    .ok_or(MergeFailure)?;
                let remote_entries = remote_item
                    .and_then(Item::as_array_of_tables)
                    .ok_or(MergeFailure)?;
                Some(Item::ArrayOfTables(merge_entry_arrays(
                    base_entries,
                    local_entries,
                    remote_entries,
                )?))
            }
        } else {
            merge_presence(base_item, local_item, remote_item)?
        };
        match merged {
            Some(item) => {
                if let Some(existing) = out.get_mut(&key) {
                    *existing = item;
                } else {
                    out.insert(&key, item);
                }
            }
            None => {
                if out.contains_key(&key) {
                    let _ = out.remove(&key);
                }
            }
        }
    }
    Ok(out)
}

/// Three-way merge a Coffer configuration TOML. Returns `Invalid` if any input
/// or the merged output is not valid TOML, and `Conflict` for same-key clashes,
/// edit/delete clashes or unsupported shapes.
#[must_use]
pub fn merge_toml_config(
    path: &str,
    base: Option<&str>,
    local: &str,
    remote: &str,
) -> TomlMergeResult {
    let Some(entry_key) = entry_key_for(path) else {
        return TomlMergeResult::Conflict;
    };
    let Some(local_doc) = parse_document(local) else {
        return TomlMergeResult::Invalid;
    };
    let Some(remote_doc) = parse_document(remote) else {
        return TomlMergeResult::Invalid;
    };
    let base_doc = match base {
        Some(text) => match parse_document(text) {
            Some(doc) => Some(doc),
            None => return TomlMergeResult::Invalid,
        },
        None => None,
    };
    let merged = match merge_table(
        base_doc.as_ref().map(DocumentMut::as_table),
        local_doc.as_table(),
        remote_doc.as_table(),
        Some(entry_key),
    ) {
        Ok(table) => table,
        Err(MergeFailure) => return TomlMergeResult::Conflict,
    };
    let mut out_doc = local_doc;
    *out_doc.as_table_mut() = merged;
    let rendered = out_doc.to_string();
    if toml::from_str::<toml::Value>(&rendered).is_err() || parse_document(&rendered).is_none() {
        return TomlMergeResult::Invalid;
    }
    TomlMergeResult::Merged(rendered)
}

#[cfg(test)]
#[path = "sync_toml_merge_tests.rs"]
mod tests;
