//! Join-side pre-commit plaintext scan: hold findings instead of committing them.

use std::collections::BTreeMap;

use coffer_ipc::SyncHoldView;

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::git::{self, TreeEntry};
use crate::sync::round_settle::git_err;
use crate::sync::{SyncError, records, scan};

pub(crate) fn scan_and_unstage(
    paths: &CofferPaths,
    vault: &std::path::Path,
    secrets: &SecretStore,
    plaintext_allow_hashes: &[String],
    base: &BTreeMap<String, TreeEntry>,
) -> Result<(), SyncError> {
    let staged = git::staged_entries(vault).map_err(git_err)?;
    let outcome = scan::scan_staged(vault, secrets, plaintext_allow_hashes, &staged, base)
        .map_err(|err| SyncError::new("sync_scan_failed", err, "Check vault file permissions"))?;
    if outcome.findings.is_empty() {
        return Ok(());
    }
    let mut unstage = Vec::new();
    let mut hold_ids = Vec::new();
    for finding in &outcome.findings {
        unstage.push(finding.path.clone());
        let hold = records::upsert_hold(
            paths,
            SyncHoldView {
                id: String::new(),
                kind: "plaintext".to_owned(),
                paths: vec![finding.path.clone()],
                message: format!(
                    "{} holds a plaintext secret (line {})",
                    finding.path, finding.line
                ),
                detail: format!("Detected pattern: {}", finding.kind),
                created_at: 0,
                line: Some(finding.line),
                blob: Some(finding.blob_hash.clone()),
                area: None,
                count: 1,
            },
        )
        .map_err(|err| {
            SyncError::new(
                "sync_hold_failed",
                err,
                "Check ~/.coffer/local/sync permissions",
            )
        })?;
        hold_ids.push(hold.id);
    }
    git::unstage_paths(vault, &unstage).map_err(git_err)?;
    records::prune_holds(paths, &["plaintext"], &hold_ids).map_err(|err| {
        SyncError::new(
            "sync_hold_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })
}
