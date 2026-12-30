//! Multi-machine vault sync: Git transport with Axrel-owned policy.
//! Round engine layout: preflight/settle, remote fetch/guards/merge, CAS apply, records.

pub mod backup;
pub mod config;
pub mod conflicts;
pub mod fs_util;
pub mod git;
pub(crate) mod git_guard;
pub mod git_merge;
pub mod git_objects;
pub mod history;
pub mod holds;
pub mod identity;
pub mod join;
pub mod join_local;
mod join_preview;
mod join_scan;
pub mod machines;
pub mod pair;
mod pair_codec;
mod pair_consume;
mod pair_remote;
mod pair_support;
pub mod records;
pub mod remote;
pub mod restore;
pub mod rotate;
pub mod rotate_recovery;
mod rotate_seal;
pub mod round;
pub mod round_apply;
mod round_apply_verify;
pub mod round_files;
pub mod round_merge;
mod round_merge_support;
pub mod round_remote;
pub mod round_settle;
mod round_settle_secrets;
pub mod round_toml_merge;
pub mod safe_path;
pub mod scan;
pub mod state;
pub mod status;
pub mod trust;
pub mod verify;

#[cfg(test)]
mod tests_apply;
#[cfg(test)]
mod tests_crypto;
#[cfg(test)]
mod tests_git;
#[cfg(test)]
mod tests_guards;
#[cfg(test)]
mod tests_merge;
#[cfg(test)]
mod tests_pair_remote;
#[cfg(test)]
mod tests_support;

/// Structured sync error mapped to the daemon error envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncError {
    pub code: &'static str,
    pub message: String,
    pub next_action: String,
}

impl SyncError {
    #[must_use]
    pub fn new(
        code: &'static str,
        message: impl Into<String>,
        next_action: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            next_action: next_action.into(),
        }
    }
}

impl From<git::GitError> for SyncError {
    fn from(err: git::GitError) -> Self {
        Self::new(
            "sync_git_failed",
            err.message(),
            "Check git is installed (2.40+) and the vault repository is valid",
        )
    }
}

impl From<String> for SyncError {
    fn from(message: String) -> Self {
        Self::new(
            "sync_io_failed",
            message,
            "Check permissions on ~/.axrel/vault and ~/.axrel/local/sync",
        )
    }
}
