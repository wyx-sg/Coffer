//! Lightweight knowledge directory snapshots for external-change SSE events.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeSnapshot {
    entries: BTreeMap<String, (u64, u64)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KnowledgeDiff {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

impl KnowledgeDiff {
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.added == 0 && self.updated == 0 && self.removed == 0
    }
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, (u64, u64)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target") {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            walk(root, &path, out);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX))
            .unwrap_or(0);
        out.insert(rel, (modified_ns, meta.len()));
    }
}

/// Snapshot file paths, mtimes and sizes under a knowledge directory.
#[must_use]
pub fn snapshot_knowledge(root: &Path) -> KnowledgeSnapshot {
    let mut entries = BTreeMap::new();
    if root.is_dir() {
        walk(root, root, &mut entries);
    }
    KnowledgeSnapshot { entries }
}

/// Compare two snapshots to report added, updated and removed paths.
#[must_use]
pub fn diff_snapshots(previous: &KnowledgeSnapshot, next: &KnowledgeSnapshot) -> KnowledgeDiff {
    let mut diff = KnowledgeDiff::default();
    for (path, fingerprint) in &next.entries {
        match previous.entries.get(path) {
            None => diff.added += 1,
            Some(old) if old != fingerprint => diff.updated += 1,
            Some(_) => {}
        }
    }
    for path in previous.entries.keys() {
        if !next.entries.contains_key(path) {
            diff.removed += 1;
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_detect_added_updated_removed_and_ignore_hidden() {
        let root = std::env::temp_dir().join(format!("coffer-kb-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("team")).unwrap();
        let file = root.join("team/doc.md");
        fs::write(&file, "one").unwrap();
        let first = snapshot_knowledge(&root);
        fs::write(&file, "two-longer").unwrap();
        fs::write(root.join("team/new.md"), "new").unwrap();
        fs::write(root.join("team/.hidden"), "hidden").unwrap();
        let second = snapshot_knowledge(&root);
        let diff = diff_snapshots(&first, &second);
        assert_eq!(diff.added, 1);
        assert_eq!(diff.updated, 1);
        assert_eq!(diff.removed, 0);
        assert!(diff_snapshots(&second, &second).is_empty());
        fs::remove_file(&file).unwrap();
        let third = snapshot_knowledge(&root);
        assert_eq!(diff_snapshots(&second, &third).removed, 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ignores_junk_dirs_and_symlink_loops() {
        let root = std::env::temp_dir().join(format!(
            "coffer-kb-watch-loop-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("team/node_modules/pkg")).unwrap();
        fs::create_dir_all(root.join("team/target/debug")).unwrap();
        fs::write(root.join("team/keep.md"), "keep").unwrap();
        fs::write(root.join("team/node_modules/pkg/x.md"), "skip").unwrap();
        fs::write(root.join("team/target/debug/y.md"), "skip").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, root.join("team/loop")).unwrap();
            std::os::unix::fs::symlink(root.join("team/keep.md"), root.join("team/link.md"))
                .unwrap();
        }
        let snapshot = snapshot_knowledge(&root);
        assert_eq!(
            diff_snapshots(&KnowledgeSnapshot::default(), &snapshot).added,
            1
        );
        #[cfg(unix)]
        assert_eq!(snapshot.entries.len(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}
