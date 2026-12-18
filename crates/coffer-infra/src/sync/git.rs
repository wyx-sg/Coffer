//! Sanitized git CLI wrapper with no interactive prompts and proxy-env hygiene.

use std::path::Path;
use std::process::{Command, Output};

use coffer_domain::sync_plaintext::sanitize_git_text;
use thiserror::Error;

use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;

#[derive(Debug, Error)]
pub enum GitError {
    #[error("failed to execute git: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command failed ({code}): {message}")]
    Failed { code: i32, message: String },
    #[error("unexpected empty git output: {0}")]
    EmptyOutput(String),
}

impl GitError {
    #[must_use]
    pub fn message(&self) -> String {
        sanitize_git_text(&self.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitOutput {
    pub success: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub mode: String,
    pub sha: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeTreeOutcome {
    pub tree: String,
    pub conflicts: Vec<String>,
}

pub(crate) fn make_command(cwd: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd);
    cmd.args(args);
    for var in STRIPPED_PROXY_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("LC_ALL", "C");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        );
    }
    cmd
}

pub(crate) fn spawn_output(cwd: &Path, args: &[String]) -> Result<Output, GitError> {
    Ok(make_command(cwd, args).output()?)
}

pub(crate) fn opts(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

pub(crate) fn run_vec(cwd: &Path, args: &[String]) -> Result<Output, GitError> {
    spawn_output(cwd, args)
}

pub(crate) fn failed(code: i32, stderr: &[u8], stdout: &[u8]) -> GitError {
    let raw = String::from_utf8_lossy(stderr);
    let raw = if raw.trim().is_empty() {
        String::from_utf8_lossy(stdout).into_owned()
    } else {
        raw.into_owned()
    };
    GitError::Failed {
        code,
        message: sanitize_git_text(raw.trim()),
    }
}

pub fn run_ok(cwd: &Path, args: &[&str]) -> Result<String, GitError> {
    let out = spawn_output(cwd, &opts(args))?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn run_args(cwd: &Path, args: &[String]) -> Result<GitOutput, GitError> {
    let out = run_vec(cwd, args)?;
    Ok(GitOutput {
        success: out.status.success(),
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        stderr: sanitize_git_text(String::from_utf8_lossy(&out.stderr).trim()),
    })
}

pub fn run_allow_fail(cwd: &Path, args: &[&str]) -> Result<GitOutput, GitError> {
    let out = spawn_output(cwd, &opts(args))?;
    Ok(GitOutput {
        success: out.status.success(),
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
    })
}

pub(crate) fn run_with_env_allowed(
    cwd: &Path,
    args: &[String],
    envs: &[(&str, &str)],
) -> Result<GitOutput, GitError> {
    let mut cmd = make_command(cwd, args);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let out = cmd.output()?;
    Ok(GitOutput {
        success: out.status.success(),
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        stderr: sanitize_git_text(String::from_utf8_lossy(&out.stderr).trim()),
    })
}

pub(crate) fn run_bytes_ok(cwd: &Path, args: &[String]) -> Result<Vec<u8>, GitError> {
    let out = run_vec(cwd, args)?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    Ok(out.stdout)
}

/// Check `git --version` meets 2.40+.
#[must_use]
pub fn version_ok() -> bool {
    let Ok(out) = Command::new("git").arg("--version").output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let Some(version) = text.split_whitespace().nth(2) else {
        return false;
    };
    let mut parts = version.split('.');
    let major = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let minor = parts
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    (major, minor) >= (2, 40)
}

pub fn is_repo(vault: &Path) -> bool {
    vault.join(".git").exists()
}

pub fn init_repo(vault: &Path) -> Result<bool, GitError> {
    if is_repo(vault) {
        return Ok(false);
    }
    std::fs::create_dir_all(vault)?;
    run_ok(vault, &["init", "-b", "main"])?;
    Ok(true)
}

pub fn rev_parse(vault: &Path, rev: &str) -> Option<String> {
    let out = run_allow_fail(vault, &["rev-parse", "--verify", "--quiet", rev]).ok()?;
    if out.success && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        None
    }
}

pub fn tree_of(vault: &Path, commit: &str) -> Result<String, GitError> {
    run_ok(vault, &["rev-parse", &format!("{commit}^{{tree}}")])
}

pub fn head_commit(vault: &Path) -> Option<String> {
    rev_parse(vault, "HEAD^{commit}")
}

pub fn current_branch(vault: &Path) -> String {
    run_ok(vault, &["symbolic-ref", "--short", "HEAD"])
        .ok()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| "main".to_owned())
}

pub use crate::sync::git_merge::*;
pub use crate::sync::git_objects::*;
