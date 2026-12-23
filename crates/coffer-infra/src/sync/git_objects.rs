//! Tree/blob helpers on top of the git CLI wrapper.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Child, Output, Stdio};

use coffer_domain::sync_plaintext::sanitize_git_text;

use crate::sync::git::{
    GitError, TreeEntry, failed, head_commit, make_command, opts, run_allow_fail, run_bytes_ok,
    run_ok, run_vec,
};

fn ignored_untracked(vault: &Path, path: &str) -> bool {
    let tracked = run_allow_fail(vault, &["ls-files", "--error-unmatch", "--", path])
        .map(|out| out.success)
        .unwrap_or(false);
    if tracked {
        return false;
    }
    run_allow_fail(vault, &["check-ignore", "--quiet", "--", path])
        .map(|out| out.success)
        .unwrap_or(false)
}

pub fn add_all_excluding(vault: &Path, exclude_paths: &[String]) -> Result<(), GitError> {
    let mut args = vec![
        "add".to_owned(),
        "-A".to_owned(),
        "--".to_owned(),
        ".".to_owned(),
    ];
    for path in exclude_paths {
        if ignored_untracked(vault, path) {
            continue;
        }
        args.push(format!(":(exclude,literal){path}"));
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

pub fn last_change(vault: &Path, rev: &str, path: &str) -> Option<(i64, String, String)> {
    let out = run_allow_fail(vault, &["log", "-1", "--format=%at%x09%H", rev, "--", path]).ok()?;
    if !out.success || out.stdout.trim().is_empty() {
        return None;
    }
    let line = out.stdout.lines().next().unwrap_or("");
    let mut parts = line.split('\t');
    let at = parts.next()?.trim().parse::<i64>().ok()?;
    let commit = parts.next()?.trim().to_owned();
    let body = run_allow_fail(vault, &["show", "-s", "--format=%B", &commit]).ok()?;
    let machine = body
        .stdout
        .lines()
        .find_map(|l| l.trim().strip_prefix("Coffer-Machine:"))
        .map(|v| v.trim().to_owned())
        .unwrap_or_default();
    Some((at, machine, commit))
}

pub fn diff_names_between(vault: &Path, from: &str, to: &str) -> Result<Vec<String>, GitError> {
    let bytes = run_bytes_ok(vault, &opts(&["diff", "--name-only", "-z", from, to]))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut paths: Vec<String> = text
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    paths.sort();
    Ok(paths)
}

pub fn rev_list_count(vault: &Path, range: &str) -> usize {
    run_ok(vault, &["rev-list", "--count", range])
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

pub fn ls_remote_heads(url: &str) -> Result<Vec<(String, String)>, GitError> {
    let temp = std::env::temp_dir().join(format!(
        "coffer-sync-ls-remote-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    std::fs::create_dir_all(&temp)?;
    let result = (|| -> Result<Vec<(String, String)>, GitError> {
        let out = run_allow_fail(&temp, &["ls-remote", "--heads", "--", url])?;
        if !out.success {
            return Err(GitError::Failed {
                code: out.code,
                message: sanitize_git_text(&out.stderr),
            });
        }
        Ok(out
            .stdout
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let sha = parts.next()?.to_owned();
                let refname = parts.next()?.to_owned();
                Some((sha, refname))
            })
            .collect())
    })();
    let _ = std::fs::remove_dir_all(&temp);
    result
}

pub fn ls_tree(vault: &Path, rev: &str) -> Result<Vec<TreeEntry>, GitError> {
    let bytes = run_bytes_ok(vault, &opts(&["ls-tree", "-r", "-z", "--full-tree", rev]))?;
    Ok(parse_tree_entries(&bytes))
}

fn parse_tree_entries(bytes: &[u8]) -> Vec<TreeEntry> {
    let text = String::from_utf8_lossy(bytes);
    let mut entries = Vec::new();
    for record in text.split('\0') {
        let Some((header, path)) = record.split_once('\t') else {
            continue;
        };
        let mut parts = header.split_whitespace();
        let Some(mode) = parts.next() else {
            continue;
        };
        let kind = parts.next().unwrap_or("");
        let sha = parts.next().unwrap_or("");
        if kind != "blob" || path.is_empty() || sha.is_empty() {
            continue;
        }
        entries.push(TreeEntry {
            mode: mode.to_owned(),
            sha: sha.to_owned(),
            path: path.to_owned(),
        });
    }
    entries
}

pub fn ls_tree_path(vault: &Path, rev: &str, path: &str) -> Result<Option<TreeEntry>, GitError> {
    let bytes = run_bytes_ok(vault, &opts(&["ls-tree", "-z", rev, "--", path]))?;
    Ok(parse_tree_entries(&bytes)
        .into_iter()
        .find(|e| e.path == path))
}

pub fn staged_entries(vault: &Path) -> Result<BTreeMap<String, TreeEntry>, GitError> {
    let bytes = run_bytes_ok(vault, &opts(&["ls-files", "--stage", "-z"]))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut map = BTreeMap::new();
    for record in text.split('\0') {
        let Some((header, path)) = record.split_once('\t') else {
            continue;
        };
        let mut parts = header.split_whitespace();
        let Some(mode) = parts.next() else {
            continue;
        };
        let sha = parts.next().unwrap_or("");
        let stage = parts.next().unwrap_or("1");
        if stage != "0" || sha.is_empty() || path.is_empty() {
            continue;
        }
        map.insert(
            path.to_owned(),
            TreeEntry {
                mode: mode.to_owned(),
                sha: sha.to_owned(),
                path: path.to_owned(),
            },
        );
    }
    Ok(map)
}

pub fn cat_blob(vault: &Path, sha: &str) -> Result<Vec<u8>, GitError> {
    let valid_oid =
        (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !valid_oid {
        return Err(GitError::Failed {
            code: -1,
            message: format!("invalid git object id: {sha}"),
        });
    }
    run_bytes_ok(vault, &opts(&["cat-file", "blob", sha]))
}

fn wait_with_stdin(mut child: Child, payload: Vec<u8>) -> Result<Output, GitError> {
    let stdin = child.stdin.take();
    let (out_result, write_result) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> io::Result<()> {
            if let Some(mut sink) = stdin {
                sink.write_all(&payload)?;
            }
            Ok(())
        });
        let out = child.wait_with_output();
        let joined = writer
            .join()
            .map_err(|_| io::Error::other("git stdin writer panicked"))
            .and_then(|result| result);
        (out, joined)
    });
    let out = out_result?;
    write_result?;
    Ok(out)
}

pub fn hash_object(vault: &Path, bytes: &[u8]) -> Result<String, GitError> {
    let mut cmd = make_command(vault, &opts(&["hash-object", "-w", "--stdin"]));
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn()?;
    let out = wait_with_stdin(child, bytes.to_vec())?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if text.is_empty() {
        Err(GitError::EmptyOutput("hash-object".to_owned()))
    } else {
        Ok(text)
    }
}

pub fn hash_paths(vault: &Path, paths: &[String]) -> Result<Vec<String>, GitError> {
    let mut cmd = make_command(vault, &opts(&["hash-object", "--stdin-paths"]));
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn()?;
    let mut payload = String::new();
    for path in paths {
        payload.push_str(path);
        payload.push('\n');
    }
    let out = wait_with_stdin(child, payload.into_bytes())?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_owned())
        .collect())
}

pub fn has_staged_changes(vault: &Path) -> Result<bool, GitError> {
    if head_commit(vault).is_none() {
        return Ok(!staged_entries(vault)?.is_empty());
    }
    let out = run_allow_fail(vault, &["diff", "--cached", "--quiet"])?;
    match out.code {
        0 => Ok(false),
        1 => Ok(true),
        code => Err(GitError::Failed {
            code,
            message: sanitize_git_text(&out.stderr),
        }),
    }
}

pub fn commit_staged(vault: &Path, message: &str) -> Result<Option<String>, GitError> {
    if !has_staged_changes(vault)? {
        return Ok(None);
    }
    run_ok(
        vault,
        &[
            "-c",
            "user.name=Coffer",
            "-c",
            "user.email=coffer@local",
            "commit",
            "-S",
            "-m",
            message,
        ],
    )?;
    Ok(head_commit(vault))
}

#[allow(clippy::too_many_arguments)]
pub fn commit_tree(
    vault: &Path,
    tree: &str,
    parents: &[String],
    message: &str,
) -> Result<String, GitError> {
    let mut args = vec![
        "-c".to_owned(),
        "user.name=Coffer".to_owned(),
        "-c".to_owned(),
        "user.email=coffer@local".to_owned(),
        "commit-tree".to_owned(),
        "-S".to_owned(),
        tree.to_owned(),
    ];
    for parent in parents {
        args.push("-p".to_owned());
        args.push(parent.clone());
    }
    args.push("-m".to_owned());
    args.push(message.to_owned());
    let out = run_vec(vault, &args)?;
    if !out.status.success() {
        return Err(failed(
            out.status.code().unwrap_or(-1),
            &out.stderr,
            &out.stdout,
        ));
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if sha.is_empty() {
        Err(GitError::EmptyOutput("commit-tree".to_owned()))
    } else {
        Ok(sha)
    }
}
