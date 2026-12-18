//! Per-round changed file collection for `runs.db` `sync_round_files` (V5+ schema).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use coffer_ipc::SyncRoundFile;

use crate::sync::git;

fn tree_map(vault: &Path, rev: &str) -> BTreeMap<String, String> {
    if rev.trim().is_empty() {
        return BTreeMap::new();
    }
    git::ls_tree(vault, rev)
        .unwrap_or_default()
        .into_iter()
        .map(|entry| (entry.path, entry.sha))
        .collect()
}

fn push_changes(vault: &Path, from: &str, to: &str, direction: &str, out: &mut Vec<SyncRoundFile>) {
    let before = tree_map(vault, from);
    let after = tree_map(vault, to);
    let mut paths: BTreeSet<String> = before.keys().cloned().collect();
    paths.extend(after.keys().cloned());
    for path in paths {
        if path.starts_with(".coffer/machines/") {
            continue;
        }
        if before.get(&path) == after.get(&path) {
            continue;
        }
        let change = match (before.contains_key(&path), after.contains_key(&path)) {
            (false, true) => "A",
            (true, false) => "D",
            _ => "M",
        };
        out.push(SyncRoundFile {
            path,
            direction: direction.to_owned(),
            change: change.to_owned(),
        });
    }
}

pub fn outbound(vault: &Path, local_before: &str, local_commit: &str) -> Vec<SyncRoundFile> {
    let mut out = Vec::new();
    if local_before != local_commit {
        push_changes(vault, local_before, local_commit, "out", &mut out);
    }
    out
}

pub fn inbound(vault: &Path, local_commit: &str, result_commit: &str) -> Vec<SyncRoundFile> {
    let mut out = Vec::new();
    if local_commit != result_commit {
        push_changes(vault, local_commit, result_commit, "in", &mut out);
    }
    out
}
