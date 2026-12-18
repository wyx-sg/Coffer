//! Merge-tree, tree override, ref update and remote fetch/push helpers.

use std::collections::BTreeMap;
use std::path::Path;

use coffer_domain::sync_layout::validate_branch_name;
use coffer_domain::sync_plaintext::sanitize_git_text;

use crate::sync::git::{
    GitError, GitOutput, MergeTreeOutcome, TreeEntry, failed, head_commit, run_allow_fail, run_ok,
    run_vec, run_with_env_allowed,
};

pub fn merge_tree(
    vault: &Path,
    base: &str,
    left: &str,
    right: &str,
) -> Result<MergeTreeOutcome, GitError> {
    let base_arg = format!("--merge-base={base}");
    let out = run_vec(
        vault,
        &[
            "merge-tree".to_owned(),
            "--write-tree".to_owned(),
            base_arg,
            left.to_owned(),
            right.to_owned(),
        ],
    )?;
    if !matches!(out.status.code(), Some(0) | Some(1)) {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines = stdout.lines();
    let tree = lines
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .ok_or_else(|| GitError::EmptyOutput("merge-tree".to_owned()))?
        .to_owned();
    let mut conflicts = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            break;
        }
        let Some((header, path)) = line.split_once('\t') else {
            break;
        };
        let parts: Vec<&str> = header.split_whitespace().collect();
        if parts.len() >= 3 && matches!(parts.get(2).copied(), Some("1" | "2" | "3")) {
            conflicts.push(path.to_owned());
            continue;
        }
        break;
    }
    conflicts.sort();
    conflicts.dedup();
    Ok(MergeTreeOutcome { tree, conflicts })
}

pub fn write_tree_with_overrides(
    vault: &Path,
    base_tree: &str,
    overrides: &BTreeMap<String, Option<TreeEntry>>,
) -> Result<String, GitError> {
    let temp_path = std::env::temp_dir().join(format!(
        "coffer-sync-index-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    let temp_str = temp_path.to_string_lossy().into_owned();
    let result = (|| -> Result<String, GitError> {
        let read = run_with_env_allowed(
            vault,
            &["read-tree".to_owned(), base_tree.to_owned()],
            &[("GIT_INDEX_FILE", temp_str.as_str())],
        )?;
        if !read.success {
            return Err(GitError::Failed {
                code: read.code,
                message: read.stderr,
            });
        }
        for (path, entry) in overrides {
            let args = match entry {
                Some(entry) => vec![
                    "update-index".to_owned(),
                    "--add".to_owned(),
                    "--cacheinfo".to_owned(),
                    entry.mode.clone(),
                    entry.sha.clone(),
                    path.clone(),
                ],
                None => vec![
                    "update-index".to_owned(),
                    "--force-remove".to_owned(),
                    "--".to_owned(),
                    path.clone(),
                ],
            };
            let out = run_with_env_allowed(vault, &args, &[("GIT_INDEX_FILE", temp_str.as_str())])?;
            if !out.success {
                return Err(GitError::Failed {
                    code: out.code,
                    message: out.stderr,
                });
            }
        }
        let write = run_with_env_allowed(
            vault,
            &["write-tree".to_owned()],
            &[("GIT_INDEX_FILE", temp_str.as_str())],
        )?;
        if !write.success || write.stdout.is_empty() {
            return Err(GitError::Failed {
                code: write.code,
                message: if write.stderr.is_empty() {
                    "write-tree failed".to_owned()
                } else {
                    write.stderr
                },
            });
        }
        Ok(write.stdout.trim().to_owned())
    })();
    let _ = std::fs::remove_file(&temp_path);
    result
}

pub fn unstage_paths(vault: &Path, paths: &[String]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args: Vec<String> = if head_commit(vault).is_some() {
        vec![
            "reset".to_owned(),
            "-q".to_owned(),
            "HEAD".to_owned(),
            "--".to_owned(),
        ]
    } else {
        vec![
            "rm".to_owned(),
            "--cached".to_owned(),
            "-q".to_owned(),
            "--".to_owned(),
        ]
    };
    args.extend(paths.iter().cloned());
    let out = run_vec(vault, &args)?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    Ok(())
}

pub fn update_head(vault: &Path, new_sha: &str, old_sha: Option<&str>) -> Result<(), GitError> {
    let mut args = vec![
        "update-ref".to_owned(),
        "HEAD".to_owned(),
        new_sha.to_owned(),
    ];
    if let Some(old) = old_sha {
        args.push(old.to_owned());
    }
    let out = run_vec(vault, &args)?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    Ok(())
}

pub fn read_tree(vault: &Path, treeish: &str) -> Result<(), GitError> {
    run_ok(vault, &["read-tree", treeish]).map(|_| ())
}

fn invalid_branch(branch: &str) -> GitError {
    GitError::Failed {
        code: -1,
        message: format!("invalid branch name: {branch}"),
    }
}

fn classify_fetch_failure(out: &GitOutput) -> Result<GitFetchOutcome, GitError> {
    if out.success {
        return Ok(GitFetchOutcome::Fetched);
    }
    let lower = out.stderr.to_ascii_lowercase();
    if lower.contains("couldn't find remote ref")
        || lower.contains("no such remote ref")
        || lower.contains("could not find remote ref")
    {
        return Ok(GitFetchOutcome::BranchMissing);
    }
    Err(GitError::Failed {
        code: out.code,
        message: sanitize_git_text(&out.stderr),
    })
}

pub fn set_head_branch_to_commit(vault: &Path, branch: &str, commit: &str) -> Result<(), GitError> {
    validate_branch_name(branch).map_err(|_| invalid_branch(branch))?;
    let refname = format!("refs/heads/{branch}");
    run_ok(vault, &["symbolic-ref", "HEAD", &refname])?;
    run_ok(vault, &["update-ref", &refname, commit])?;
    read_tree(vault, commit)?;
    Ok(())
}

pub fn run_fetch(
    vault: &Path,
    url_or_origin: &str,
    branch: &str,
) -> Result<GitFetchOutcome, GitError> {
    validate_branch_name(branch).map_err(|_| invalid_branch(branch))?;
    let out = run_allow_fail(vault, &["fetch", "--no-tags", "--", url_or_origin, branch])?;
    classify_fetch_failure(&out)
}

/// Fetch a remote branch into a dedicated preview ref without clobbering FETCH_HEAD.
pub(crate) fn run_fetch_preview(
    vault: &Path,
    url: &str,
    branch: &str,
) -> Result<GitFetchOutcome, GitError> {
    validate_branch_name(branch).map_err(|_| invalid_branch(branch))?;
    let refspec = format!("+refs/heads/{branch}:refs/coffer/join-preview");
    let out = run_allow_fail(
        vault,
        &[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            url,
            &refspec,
        ],
    )?;
    classify_fetch_failure(&out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitFetchOutcome {
    Fetched,
    BranchMissing,
}

pub fn run_push(vault: &Path, sha: &str, branch: &str) -> Result<GitOutput, GitError> {
    validate_branch_name(branch).map_err(|_| invalid_branch(branch))?;
    let refspec = format!("{sha}:refs/heads/{branch}");
    let out = run_allow_fail(vault, &["push", "origin", "--", &refspec])?;
    Ok(out)
}

pub fn is_ancestor(vault: &Path, ancestor: &str, descendant: &str) -> Result<bool, GitError> {
    let out = run_allow_fail(
        vault,
        &["merge-base", "--is-ancestor", ancestor, descendant],
    )?;
    match out.code {
        0 => Ok(true),
        1 => Ok(false),
        code => Err(GitError::Failed {
            code,
            message: sanitize_git_text(&out.stderr),
        }),
    }
}

pub fn merge_base(vault: &Path, left: &str, right: &str) -> Result<Option<String>, GitError> {
    let out = run_allow_fail(vault, &["merge-base", left, right])?;
    if out.success && !out.stdout.trim().is_empty() {
        Ok(Some(out.stdout.trim().to_owned()))
    } else {
        Ok(None)
    }
}
