//! Deterministic conflict winner selection: newer author time wins; ties break by machine id.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SyncSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    BothChanged,
    EditVsDelete,
    Binary,
    InvalidMerge,
}

impl ConflictKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BothChanged => "both_changed",
            Self::EditVsDelete => "edit_vs_delete",
            Self::Binary => "binary",
            Self::InvalidMerge => "invalid_merge",
        }
    }
}

/// Pick the side to keep temporarily. Newer timestamp wins; on ties compare
/// machine ids lexicographically, then commit ids.
#[must_use]
pub fn pick_newer(
    left_at: i64,
    left_machine: &str,
    left_commit: &str,
    right_at: i64,
    right_machine: &str,
    right_commit: &str,
) -> SyncSide {
    if left_at != right_at {
        return if left_at > right_at {
            SyncSide::Left
        } else {
            SyncSide::Right
        };
    }
    if left_machine != right_machine {
        return if left_machine > right_machine {
            SyncSide::Left
        } else {
            SyncSide::Right
        };
    }
    if left_commit >= right_commit {
        SyncSide::Left
    } else {
        SyncSide::Right
    }
}

/// Classify a both-changed conflict.
#[must_use]
pub fn classify_conflict(path: &str, binary: bool) -> ConflictKind {
    if binary || path.ends_with(".enc") {
        ConflictKind::Binary
    } else {
        ConflictKind::BothChanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_side_wins_and_ties_are_deterministic() {
        assert_eq!(
            pick_newer(200, "m_a", "c1", 100, "m_b", "c2"),
            SyncSide::Left
        );
        assert_eq!(
            pick_newer(100, "m_a", "c1", 100, "m_b", "c2"),
            SyncSide::Right
        );
        assert_eq!(
            pick_newer(100, "m_a", "c1", 100, "m_a", "c2"),
            SyncSide::Right
        );
        assert_eq!(
            classify_conflict("secrets/a.enc", true),
            ConflictKind::Binary
        );
        assert_eq!(
            classify_conflict("knowledge/a.md", false),
            ConflictKind::BothChanged
        );
    }
}
