//! Git blob adapter for the pure TOML three-way merge used by sync conflicts.

use std::path::Path;

use coffer_domain::sync_toml_merge::{
    TomlMergeResult, is_structured_merge_path, merge_toml_config,
};

use crate::sync::SyncError;
use crate::sync::git::{self, TreeEntry};
use crate::sync::round_settle::git_err;

fn blob_text(vault: &Path, entry: &TreeEntry) -> Result<Option<String>, SyncError> {
    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
    Ok(String::from_utf8(bytes).ok())
}

/// Try a structured merge for Coffer-owned config paths. `Ok(None)` means the
/// caller should fall back to the existing whole-file conflict handling.
pub(super) fn structured_merge(
    vault: &Path,
    path: &str,
    base: Option<&TreeEntry>,
    left: &TreeEntry,
    right: &TreeEntry,
) -> Result<Option<String>, SyncError> {
    if !is_structured_merge_path(path) {
        return Ok(None);
    }
    let Some(left_text) = blob_text(vault, left)? else {
        return Ok(None);
    };
    let Some(right_text) = blob_text(vault, right)? else {
        return Ok(None);
    };
    let base_text = match base {
        Some(entry) => match blob_text(vault, entry)? {
            Some(text) => Some(text),
            None => return Ok(None),
        },
        None => None,
    };
    match merge_toml_config(path, base_text.as_deref(), &left_text, &right_text) {
        TomlMergeResult::Merged(text) => {
            if toml::from_str::<toml::Value>(&text).is_err() {
                return Ok(None);
            }
            Ok(Some(text))
        }
        TomlMergeResult::Conflict | TomlMergeResult::Invalid => Ok(None),
    }
}
