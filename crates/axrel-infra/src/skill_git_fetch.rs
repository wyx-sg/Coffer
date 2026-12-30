//! Git subprocess helpers for skill Git URL imports.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;
use crate::skill_import::SkillImportError;
use crate::sync::git::{GitError, spawn_command_with_timeout};

const MAX_SKILL_GIT_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

fn build_git_command(args: &[&str], cwd: Option<&Path>) -> Command {
    let mut cmd = Command::new("git");
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    for var in STRIPPED_PROXY_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.env("GIT_ALLOW_PROTOCOL", "https:ssh:git")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        );
    }
    cmd.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.attributesFile=/dev/null",
        "-c",
        "core.symlinks=false",
        "-c",
        "submodule.recurse=false",
        "-c",
        "credential.helper=",
        "-c",
        "diff.external=",
        "-c",
        "filter.lfs.smudge=",
        "-c",
        "filter.lfs.process=",
        "-c",
        "gpg.program=/usr/bin/false",
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "transfer.fsckObjects=true",
        "-c",
        "fetch.fsckObjects=true",
    ]);
    cmd.args(args);
    cmd
}

pub(crate) fn run_git(args: &[&str], cwd: Option<&Path>) -> Result<String, SkillImportError> {
    let cmd = build_git_command(args, cwd);
    let output = spawn_command_with_timeout(cmd, 300, MAX_SKILL_GIT_OUTPUT_BYTES).map_err(
        |err| match err {
            GitError::Timeout { .. } => {
                SkillImportError::SourceUnreachable("git clone timed out".to_owned())
            }
            other => SkillImportError::SourceUnreachable(other.to_string()),
        },
    )?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(SkillImportError::SourceUnreachable(stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(crate) fn clone_git_source(
    url: &str,
    git_ref: Option<&str>,
    dest: &Path,
) -> Result<String, SkillImportError> {
    if let Some(reference) = git_ref {
        axrel_domain::skill_git_url::validate_git_ref(reference)
            .map_err(|e| SkillImportError::SourceNotFound(e.to_string()))?;
    }
    let dest_str = dest.to_string_lossy().into_owned();
    let mut cloned = false;
    if let Some(reference) = git_ref {
        let args = [
            "clone", "--depth", "1", "--branch", reference, "--", url, &dest_str,
        ];
        if run_git(&args, None).is_ok() {
            cloned = true;
        } else {
            let _ = fs::remove_dir_all(dest);
        }
    }
    if !cloned {
        run_git(&["clone", "--depth", "1", "--", url, &dest_str], None)?;
        if let Some(reference) = git_ref {
            run_git(
                &["fetch", "--depth", "1", "--", "origin", reference],
                Some(dest),
            )?;
            run_git(&["checkout", "FETCH_HEAD"], Some(dest))?;
        }
    }
    run_git(&["rev-parse", "HEAD"], Some(dest))
}

pub(crate) fn copy_tree(
    source: &Path,
    target: &Path,
    canonical_root: &Path,
) -> Result<(), SkillImportError> {
    fs::create_dir_all(target).map_err(|e| SkillImportError::Io(e.to_string()))?;
    let entries = fs::read_dir(source).map_err(|e| SkillImportError::Io(e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| SkillImportError::Io(e.to_string()))?;
        let name = entry.file_name();
        if name == ".git" || name == "__MACOSX" || name == ".DS_Store" {
            continue;
        }
        let src = entry.path();
        let dst = target.join(&name);
        let meta = fs::symlink_metadata(&src).map_err(|e| SkillImportError::Io(e.to_string()))?;
        if meta.file_type().is_symlink() {
            let canonical =
                fs::canonicalize(&src).map_err(|e| SkillImportError::Io(e.to_string()))?;
            if !canonical.starts_with(canonical_root) || canonical.is_dir() {
                return Err(SkillImportError::InvalidSkill(
                    "unsafe symlink in skill".to_owned(),
                ));
            }
            fs::copy(&canonical, &dst).map_err(|e| SkillImportError::Io(e.to_string()))?;
        } else if meta.is_dir() {
            copy_tree(&src, &dst, canonical_root)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| SkillImportError::Io(e.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skill_archive::TempDirGuard;

    #[test]
    fn rejects_dangerous_git_refs_and_file_protocol() {
        let guard = TempDirGuard::create("git-guard").unwrap();
        for bad in [
            "--upload-pack=touch /tmp/pwn",
            "-b",
            "a..b",
            "bad ref",
            "a\nb",
        ] {
            let err = clone_git_source("https://example.invalid/repo.git", Some(bad), guard.path())
                .unwrap_err();
            assert!(matches!(err, SkillImportError::SourceNotFound(_)));
        }
        let err = clone_git_source("file:///tmp/axrel-no-repo", None, guard.path()).unwrap_err();
        assert!(matches!(err, SkillImportError::SourceUnreachable(_)));
    }

    #[test]
    fn build_git_command_enforces_fsck_objects_and_disables_hooks() {
        let cmd = build_git_command(&["clone", "--", "https://example.invalid/repo.git"], None);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.windows(2)
                .any(|w| w[0] == "-c" && w[1] == "transfer.fsckObjects=true")
        );
        assert!(
            args.windows(2)
                .any(|w| w[0] == "-c" && w[1] == "fetch.fsckObjects=true")
        );
        assert!(
            args.windows(2)
                .any(|w| w[0] == "-c" && w[1] == "core.hooksPath=/dev/null")
        );
    }
}
