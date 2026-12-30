//! Sanitized git CLI wrapper with no interactive prompts, proxy-env hygiene and timeout.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use axrel_domain::sync_plaintext::sanitize_git_text;
use thiserror::Error;

use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;
#[cfg(unix)]
use crate::sync::git_guard::kill_process_group;
use crate::sync::git_guard::validate_repo_config;

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MAX_GIT_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum GitError {
    #[error("failed to execute git: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command timed out after {seconds}s")]
    Timeout { seconds: u64 },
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

fn timeout_secs() -> u64 {
    std::env::var("AXREL_GIT_TIMEOUT_SECS")
        .ok()
        .or_else(|| std::env::var("AXREL_SYNC_GIT_TIMEOUT_SECS").ok())
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
}

fn harden_args(args: &[String]) -> Vec<String> {
    let mut out = vec![
        "-c".to_owned(),
        "core.hooksPath=/dev/null".to_owned(),
        "-c".to_owned(),
        "core.fsmonitor=false".to_owned(),
        "-c".to_owned(),
        "core.attributesFile=/dev/null".to_owned(),
        "-c".to_owned(),
        "core.symlinks=false".to_owned(),
        "-c".to_owned(),
        "core.pager=cat".to_owned(),
        "-c".to_owned(),
        "submodule.recurse=false".to_owned(),
        "-c".to_owned(),
        "credential.helper=".to_owned(),
        "-c".to_owned(),
        "diff.external=".to_owned(),
        "-c".to_owned(),
        "http.proxy=".to_owned(),
        "-c".to_owned(),
        "http.sslCAInfo=".to_owned(),
        "-c".to_owned(),
        "gpg.format=ssh".to_owned(),
        "-c".to_owned(),
        "gpg.program=/usr/bin/false".to_owned(),
        "-c".to_owned(),
        "gpg.openpgp.program=/usr/bin/false".to_owned(),
        "-c".to_owned(),
        "gpg.x509.program=/usr/bin/false".to_owned(),
        "-c".to_owned(),
        "gpg.ssh.program=ssh-keygen".to_owned(),
        "-c".to_owned(),
        "protocol.ext.allow=never".to_owned(),
        "-c".to_owned(),
        "transfer.fsckObjects=true".to_owned(),
        "-c".to_owned(),
        "fetch.fsckObjects=true".to_owned(),
    ];
    let mut index = 0usize;
    let mut seen_subcommand = false;
    while index < args.len() {
        if let Some(arg) = args.get(index) {
            if matches!(arg.as_str(), "-c" | "-C" | "--git-dir" | "--work-tree") {
                out.push(arg.clone());
                if let Some(next) = args.get(index + 1) {
                    out.push(next.clone());
                }
                index += 2;
                continue;
            }
            out.push(arg.clone());
            if !seen_subcommand && !arg.starts_with('-') {
                seen_subcommand = true;
                if arg == "commit" {
                    let has_no_verify = args.get(index + 1).is_some_and(|v| v == "--no-verify");
                    if !has_no_verify {
                        out.push("--no-verify".to_owned());
                    }
                }
            }
        }
        index += 1;
    }
    out
}

pub(crate) fn make_command(cwd: &Path, args: &[String]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd);
    let dot_git = cwd.join(".git");
    if dot_git.is_dir() && !args.iter().any(|a| a == "--git-dir" || a == "ls-remote") {
        cmd.arg("--git-dir")
            .arg(&dot_git)
            .arg("--work-tree")
            .arg(cwd);
    }
    cmd.args(harden_args(args));
    for var in STRIPPED_PROXY_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("GIT_CONFIG_NOSYSTEM", "1");
    cmd.env("GIT_CONFIG_GLOBAL", "/dev/null");
    cmd.env("LC_ALL", "C");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        );
    }
    cmd
}

fn spawn_with_timeout(cmd: Command) -> Result<Output, GitError> {
    spawn_command_with_timeout(cmd, timeout_secs(), MAX_GIT_OUTPUT_BYTES)
}

/// Spawn a subprocess in its own Unix process group with bounded stdout/stderr
/// capture and a hard process-group timeout kill.
pub(crate) fn spawn_command_with_timeout(
    mut cmd: Command,
    limit_secs: u64,
    max_bytes: u64,
) -> Result<Output, GitError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    let child_pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(reader) = stdout {
            let _ = reader.take(max_bytes).read_to_end(&mut bytes);
        }
        bytes
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(reader) = stderr {
            let _ = reader.take(max_bytes).read_to_end(&mut bytes);
        }
        bytes
    });
    let limit = Duration::from_secs(limit_secs);
    let started = Instant::now();
    let mut status = None;
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                status = Some(exit);
                break;
            }
            Ok(None) if started.elapsed() >= limit => {
                #[cfg(unix)]
                kill_process_group(child_pid);
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => {
                #[cfg(unix)]
                kill_process_group(child_pid);
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(GitError::Io(err));
            }
        }
    }
    let Some(status) = status else {
        let _ = stdout_thread.join();
        let _ = stderr_thread.join();
        return Err(GitError::Timeout {
            seconds: limit_secs,
        });
    };
    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub(crate) fn spawn_output(cwd: &Path, args: &[String]) -> Result<Output, GitError> {
    validate_repo_config(cwd)?;
    spawn_with_timeout(make_command(cwd, args))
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
        stdout: sanitize_git_text(String::from_utf8_lossy(&out.stdout).trim()),
        stderr: sanitize_git_text(String::from_utf8_lossy(&out.stderr).trim()),
    })
}

pub(crate) fn run_with_env_allowed(
    cwd: &Path,
    args: &[String],
    envs: &[(&str, &str)],
) -> Result<GitOutput, GitError> {
    validate_repo_config(cwd)?;
    let mut cmd = make_command(cwd, args);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let out = spawn_with_timeout(cmd)?;
    Ok(GitOutput {
        success: out.status.success(),
        code: out.status.code().unwrap_or(-1),
        stdout: sanitize_git_text(String::from_utf8_lossy(&out.stdout).trim()),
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
