//! Deletion circuit breaker: trip on mass deletions within a single area.

use std::collections::{BTreeMap, BTreeSet};

use crate::sync_layout::area_of;

pub const MIN_TRIP_COUNT: usize = 20;
pub const MIN_HALF_COUNT: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBlob {
    pub path: String,
    pub blob: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionTrip {
    pub area: String,
    pub lost_count: usize,
    pub original_count: usize,
    pub lost_paths: Vec<String>,
}

fn tripped(lost: usize, original: usize) -> bool {
    lost >= MIN_TRIP_COUNT || (lost >= MIN_HALF_COUNT && lost.saturating_mul(2) > original)
}

/// Evaluate deletions from `base` to `target`, treating identical blobs moved
/// within the same area as moves (not deletions) and skipping `allowed_paths`.
pub fn evaluate_deletions(
    base: &[FileBlob],
    target: &[FileBlob],
    allowed_paths: &BTreeSet<String>,
) -> Vec<DeletionTrip> {
    if base.is_empty() {
        return Vec::new();
    }
    let target_paths: BTreeSet<&str> = target.iter().map(|f| f.path.as_str()).collect();
    let mut target_blobs_by_area: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for item in target {
        target_blobs_by_area
            .entry(area_of(&item.path))
            .or_default()
            .insert(item.blob.as_str());
    }
    let mut per_area: BTreeMap<&str, (usize, Vec<String>)> = BTreeMap::new();
    for item in base {
        let area = area_of(&item.path);
        let entry = per_area.entry(area).or_insert((0, Vec::new()));
        entry.0 += 1;
        if target_paths.contains(item.path.as_str()) {
            continue;
        }
        if allowed_paths.contains(&item.path) {
            continue;
        }
        let moved = target_blobs_by_area
            .get(area)
            .is_some_and(|blobs| blobs.contains(item.blob.as_str()));
        if !moved {
            entry.1.push(item.path.clone());
        }
    }
    let mut trips: Vec<DeletionTrip> = per_area
        .into_iter()
        .filter_map(|(area, (original, mut lost_paths))| {
            let lost_count = lost_paths.len();
            if !tripped(lost_count, original) {
                return None;
            }
            lost_paths.sort();
            Some(DeletionTrip {
                area: area.to_owned(),
                lost_count,
                original_count: original,
                lost_paths,
            })
        })
        .collect();
    trips.sort_by(|a, b| {
        b.lost_count
            .cmp(&a.lost_count)
            .then_with(|| a.area.cmp(&b.area))
    });
    trips
}

/// Flatten tripped areas into the ordered unique lost path list.
#[must_use]
pub fn trip_paths(trips: &[DeletionTrip]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for trip in trips {
        for path in &trip.lost_paths {
            if seen.insert(path.clone()) {
                out.push(path.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(pairs: &[(&str, &str)]) -> Vec<FileBlob> {
        pairs
            .iter()
            .map(|(p, b)| FileBlob {
                path: (*p).to_owned(),
                blob: (*b).to_owned(),
            })
            .collect()
    }

    #[test]
    fn trips_at_twenty_or_half_majority_but_ignores_moves_and_allowed() {
        let mut base = Vec::new();
        let mut target = Vec::new();
        // 20 knowledge files deleted
        for i in 0..20 {
            base.push(FileBlob {
                path: format!("knowledge/a{i}.md"),
                blob: format!("b{i}"),
            });
        }
        for i in 25..30 {
            base.push(FileBlob {
                path: format!("skills/s{i}/SKILL.md"),
                blob: format!("sb{i}"),
            });
        }
        // moves in skills
        for i in 25..30 {
            target.push(FileBlob {
                path: format!("skills/moved{i}/SKILL.md"),
                blob: format!("sb{i}"),
            });
        }
        let trips = evaluate_deletions(&base, &target, &BTreeSet::new());
        assert_eq!(trips.len(), 1);
        assert_eq!(trips[0].area, "knowledge");
        assert_eq!(trips[0].lost_count, 20);
        // allowing 19 of them drops below threshold
        let allowed: BTreeSet<String> = trips[0].lost_paths.iter().take(19).cloned().collect();
        assert!(evaluate_deletions(&base, &target, &allowed).is_empty());
        // small deletion doesn't trip
        let base2 = files(&[
            ("knowledge/a.md", "1"),
            ("knowledge/b.md", "2"),
            ("knowledge/c.md", "3"),
        ]);
        assert!(evaluate_deletions(&base2, &[], &BTreeSet::new()).is_empty());
    }

    #[test]
    fn half_majority_threshold() {
        let base: Vec<FileBlob> = (0..8)
            .map(|i| FileBlob {
                path: format!("knowledge/a{i}.md"),
                blob: format!("b{i}"),
            })
            .collect();
        let target: Vec<FileBlob> = (0..3)
            .map(|i| FileBlob {
                path: format!("knowledge/a{i}.md"),
                blob: format!("b{i}"),
            })
            .collect();
        let trips = evaluate_deletions(&base, &target, &BTreeSet::new());
        assert_eq!(trips.len(), 1);
        assert_eq!(trips[0].lost_count, 5);
        assert_eq!(trip_paths(&trips).len(), 5);
    }
}
