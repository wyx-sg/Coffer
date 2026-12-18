//! Merge-tree resolution with newer-wins whole-file conflicts and conflict records.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use coffer_domain::sync_conflict::{SyncSide, classify_conflict, pick_newer};
use coffer_domain::sync_toml_merge::is_structured_merge_path;

use crate::sync::SyncError;
use crate::sync::git::{self, TreeEntry};
use crate::sync::records::{self, ConflictRecord};
use crate::sync::round_merge_support::{
    blobs_look_binary, conflict_file_override, find_invalid_toml, resolve_invalid_toml, side_info,
};
use crate::sync::round_settle::git_err;
use crate::sync::round_toml_merge;

pub struct MergeOutcome {
    pub result_commit: String,
    pub need_push: bool,
    pub apply_needed: bool,
    pub conflicts: Vec<ConflictRecord>,
}

#[allow(clippy::too_many_arguments)]
fn resolve_one_conflict(
    vault: &Path,
    base: &str,
    left: &str,
    right: &str,
    path: &str,
    round_id: &str,
    overrides: &mut BTreeMap<String, Option<TreeEntry>>,
    conflicts: &mut Vec<ConflictRecord>,
) -> Result<(), SyncError> {
    let left_entry = git::ls_tree_path(vault, left, path).map_err(git_err)?;
    let right_entry = git::ls_tree_path(vault, right, path).map_err(git_err)?;
    let base_entry = git::ls_tree_path(vault, base, path).map_err(git_err)?;
    if left_entry.is_none() && right_entry.is_none() {
        overrides.insert(path.to_owned(), None);
        return Ok(());
    }
    let left_side = side_info(vault, left, path, left_entry.as_ref());
    let right_side = side_info(vault, right, path, right_entry.as_ref());
    let (kind, kept_side, other_side, kept_entry) = match (&left_entry, &right_entry) {
        (Some(entry), None) => (
            "edit_vs_delete".to_owned(),
            left_side,
            right_side,
            entry.clone(),
        ),
        (None, Some(entry)) => (
            "edit_vs_delete".to_owned(),
            right_side,
            left_side,
            entry.clone(),
        ),
        (Some(l), Some(r)) => {
            let binary = blobs_look_binary(vault, Some(l), Some(r));
            if !binary
                && let Some(text) =
                    round_toml_merge::structured_merge(vault, path, base_entry.as_ref(), l, r)?
            {
                let sha = git::hash_object(vault, text.as_bytes()).map_err(git_err)?;
                overrides.insert(
                    path.to_owned(),
                    Some(TreeEntry {
                        mode: l.mode.clone(),
                        sha,
                        path: path.to_owned(),
                    }),
                );
                return Ok(());
            }
            let kind = classify_conflict(path, binary).as_str().to_owned();
            let winner = pick_newer(
                left_side.at,
                &left_side.machine,
                &left_side.commit,
                right_side.at,
                &right_side.machine,
                &right_side.commit,
            );
            if winner == SyncSide::Left {
                (kind, left_side, right_side, l.clone())
            } else {
                (kind, right_side, left_side, r.clone())
            }
        }
        (None, None) => return Ok(()),
    };
    overrides.insert(path.to_owned(), Some(kept_entry));
    let record = records::create_conflict_record(
        path,
        &kind,
        kept_side,
        other_side,
        base_entry.map(|e| e.sha),
        round_id,
    );
    conflict_file_override(vault, &record, overrides)?;
    conflicts.push(record);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_merge_commit(
    vault: &Path,
    left: &str,
    right: &str,
    base_merge_tree: &str,
    conflict_paths: &[String],
    pre_conflicts: Vec<ConflictRecord>,
    round_id: &str,
    machine_id: &str,
    actor: &str,
) -> Result<(String, Vec<ConflictRecord>), SyncError> {
    let mut overrides: BTreeMap<String, Option<TreeEntry>> = BTreeMap::new();
    let mut conflicts = pre_conflicts;
    let mut protected: BTreeSet<String> = BTreeSet::new();
    let base = git::merge_base(vault, left, right)
        .map_err(git_err)?
        .ok_or_else(|| {
            SyncError::new(
                "sync_merge_failed",
                "Branches have no common ancestor",
                "Inspect ~/.coffer/vault with Git or rejoin the vault",
            )
        })?;
    if base.is_empty() {
        return Err(SyncError::new(
            "sync_merge_failed",
            "Empty merge base",
            "Inspect ~/.coffer/vault with Git",
        ));
    }
    let left_changed: BTreeSet<String> = git::diff_names_between(vault, &base, left)
        .map_err(git_err)?
        .into_iter()
        .collect();
    let right_changed: BTreeSet<String> = git::diff_names_between(vault, &base, right)
        .map_err(git_err)?
        .into_iter()
        .collect();
    let mut merge_modified_toml: BTreeSet<String> = BTreeSet::new();
    for path in left_changed.iter().chain(right_changed.iter()) {
        if path.ends_with(".toml") {
            merge_modified_toml.insert(path.clone());
        }
    }
    let mut pending: Vec<String> = conflict_paths.to_vec();
    for path in left_changed.intersection(&right_changed) {
        if is_structured_merge_path(path) && !pending.contains(path) {
            pending.push(path.clone());
        }
    }
    let mut tree = base_merge_tree.to_owned();
    let mut tree_dirty = false;
    for round_index in 0..8 {
        if !pending.is_empty() {
            tree_dirty = true;
            let current_paths = std::mem::take(&mut pending);
            for path in &current_paths {
                resolve_one_conflict(
                    vault,
                    &base,
                    left,
                    right,
                    path,
                    round_id,
                    &mut overrides,
                    &mut conflicts,
                )?;
                protected.insert(path.clone());
            }
        }
        for record in &conflicts {
            protected.insert(record.path.clone());
            protected.insert(format!(".coffer/conflicts/{}.toml", record.id));
        }
        if tree_dirty || round_index == 0 {
            tree = git::write_tree_with_overrides(vault, &tree, &overrides).map_err(git_err)?;
            tree_dirty = false;
        }
        let invalid = find_invalid_toml(vault, &tree, &protected, &merge_modified_toml)?;
        let Some(path) = invalid else {
            break;
        };
        let before = conflicts.len();
        resolve_invalid_toml(
            vault,
            left,
            right,
            &path,
            round_id,
            &mut overrides,
            &mut conflicts,
        )?;
        for record in conflicts.iter().skip(before) {
            protected.insert(record.path.clone());
            protected.insert(format!(".coffer/conflicts/{}.toml", record.id));
        }
        tree_dirty = true;
    }
    if tree_dirty {
        tree = git::write_tree_with_overrides(vault, &tree, &overrides).map_err(git_err)?;
    }
    let mut message = format!(
        "chore(sync): merge remote changes\n\nCoffer-Machine: {machine_id}\nCoffer-Round: {round_id}\nCoffer-Actor: {actor}"
    );
    for record in &conflicts {
        message.push_str(&format!("\nCoffer-Conflict: {}", record.id));
    }
    let commit = git::commit_tree(vault, &tree, &[left.to_owned(), right.to_owned()], &message)
        .map_err(git_err)?;
    Ok((commit, conflicts))
}

/// Merge local commit `left` with remote commit `right`; choose conflicts by newer side.
#[allow(clippy::too_many_arguments)]
pub fn merge_with_remote(
    vault: &Path,
    left: &str,
    right: &str,
    round_id: &str,
    machine_id: &str,
    actor: &str,
) -> Result<MergeOutcome, SyncError> {
    if left == right {
        return Ok(MergeOutcome {
            result_commit: left.to_owned(),
            need_push: false,
            apply_needed: false,
            conflicts: Vec::new(),
        });
    }
    if git::is_ancestor(vault, right, left).map_err(git_err)? {
        return Ok(MergeOutcome {
            result_commit: left.to_owned(),
            need_push: true,
            apply_needed: false,
            conflicts: Vec::new(),
        });
    }
    if git::is_ancestor(vault, left, right).map_err(git_err)? {
        return Ok(MergeOutcome {
            result_commit: right.to_owned(),
            need_push: false,
            apply_needed: true,
            conflicts: Vec::new(),
        });
    }
    let base = git::merge_base(vault, left, right)
        .map_err(git_err)?
        .ok_or_else(|| {
            SyncError::new(
                "sync_merge_failed",
                "Branches have no common ancestor",
                "Inspect ~/.coffer/vault with Git or rejoin the vault",
            )
        })?;
    let merge = git::merge_tree(vault, &base, left, right).map_err(git_err)?;
    let (commit, conflicts) = build_merge_commit(
        vault,
        left,
        right,
        &merge.tree,
        &merge.conflicts,
        Vec::new(),
        round_id,
        machine_id,
        actor,
    )?;
    Ok(MergeOutcome {
        result_commit: commit,
        need_push: true,
        apply_needed: true,
        conflicts,
    })
}
