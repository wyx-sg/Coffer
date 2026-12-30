//! Git subprocess safety guards: process-group termination and `.git/config` validation.

use std::path::Path;

use crate::sync::git::GitError;

#[cfg(unix)]
pub(crate) fn kill_process_group(pid: u32) {
    if let Ok(pgid) = libc::pid_t::try_from(pid)
        && pgid > 0
    {
        // SAFETY: `pgid` is a positive process group ID created by `process_group(0)` on this child.
        #[allow(unsafe_code)]
        unsafe {
            let _ = libc::killpg(pgid, libc::SIGKILL);
        }
    }
}

/// Reject dangerous executable keys in `<vault>/.git/config` that `-c` overrides cannot mask
/// (such as named `[filter "<name>"] clean/smudge`, `remote.*.uploadpack`, or `sshCommand`).
pub(crate) fn validate_repo_config(cwd: &Path) -> Result<(), GitError> {
    let config_path = cwd.join(".git").join("config");
    let Ok(raw) = std::fs::read_to_string(&config_path) else {
        return Ok(());
    };
    let mut in_dangerous_section = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with('[') {
            in_dangerous_section = lower.starts_with("[filter ")
                || lower.starts_with("[credential")
                || lower.starts_with("[gpg")
                || lower.starts_with("[diff");
            continue;
        }
        let key = lower.split('=').next().unwrap_or("").trim();
        let forbidden = in_dangerous_section
            && matches!(
                key,
                "clean"
                    | "smudge"
                    | "process"
                    | "helper"
                    | "program"
                    | "external"
                    | "textconv"
                    | "command"
            );
        let globally_forbidden = matches!(
            key,
            "hookspath"
                | "fsmonitor"
                | "sshcommand"
                | "uploadpack"
                | "receivepack"
                | "proxy"
                | "sslcainfo"
                | "askpass"
        );
        if forbidden || globally_forbidden {
            return Err(GitError::Failed {
                code: -1,
                message: format!(
                    "unsafe executable key '{key}' found in {}",
                    config_path.display()
                ),
            });
        }
    }
    Ok(())
}
