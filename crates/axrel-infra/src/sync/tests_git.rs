use std::path::Path;

use axrel_domain::sync_layout::validate_remote_url;

use crate::sync::git;
use crate::sync::tests_support::{TempDir, run_git, write_file};

#[test]
fn hash_paths_handles_two_thousand_long_paths_without_pipe_deadlock() {
    let temp = TempDir::new("hash-paths");
    run_git(temp.path(), &["init", "-q"]);
    let mut paths = Vec::new();
    for index in 0..2000 {
        let name = format!("file-{index:04}-{}.txt", "x".repeat(60));
        write_file(&temp.path().join(&name), b"payload\n");
        paths.push(name);
    }
    let hashes = git::hash_paths(temp.path(), &paths).unwrap();
    assert_eq!(hashes.len(), 2000);
    assert!(hashes.iter().all(|hash| hash.len() == 40));
    assert!(
        hashes
            .iter()
            .all(|hash| hash.chars().all(|c| c.is_ascii_hexdigit()))
    );
}

#[test]
fn make_command_blocks_hooks_fsmonitor_helpers_and_commit_verify() {
    let commit = git::make_command(
        Path::new("."),
        &git::opts(&["-c", "user.name=Axrel", "commit", "-S", "-m", "msg"]),
    );
    let args: Vec<String> = commit
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-c" && w[1] == "core.hooksPath=/dev/null")
    );
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-c" && w[1] == "core.fsmonitor=false")
    );
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-c" && w[1] == "protocol.ext.allow=never")
    );
    assert!(args.iter().any(|arg| arg == "--no-verify"));
    let fetch = git::make_command(
        Path::new("."),
        &git::opts(&["fetch", "--", "origin", "main"]),
    );
    let fetch_args: Vec<String> = fetch
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(!fetch_args.iter().any(|arg| arg == "--no-verify"));
    assert!(
        fetch_args
            .windows(2)
            .any(|w| w[0] == "--" && w[1] == "origin")
    );
    assert!(
        fetch_args
            .windows(2)
            .any(|w| w[0] == "-c" && w[1] == "transfer.fsckObjects=true")
    );
    assert!(
        fetch_args
            .windows(2)
            .any(|w| w[0] == "-c" && w[1] == "fetch.fsckObjects=true")
    );
}

#[test]
fn run_allow_fail_sanitizes_token_bearing_stderr() {
    let temp = TempDir::new("sanitize");
    run_git(temp.path(), &["init", "-q"]);
    let out = git::run_allow_fail(
        temp.path(),
        &[
            "rev-parse",
            "https://user:ghp_1234567890abcdefghijklmnop@github.com/x.git",
        ],
    )
    .unwrap();
    assert!(!out.success);
    assert!(!out.stderr.contains("ghp_1234567890abcdefghijklmnop"));
    assert!(!out.stdout.contains("ghp_1234567890abcdefghijklmnop"));
}

#[test]
fn rejects_dash_and_helper_remote_urls() {
    assert!(validate_remote_url("-u./payload").is_err());
    assert!(validate_remote_url("ext::sh -c evil").is_err());
    assert!(validate_remote_url("fd::3").is_err());
    assert!(validate_remote_url("/tmp/bare.git").is_ok());
    assert!(validate_remote_url("git@host:path/vault.git").is_ok());
}

#[test]
fn run_push_and_fetch_reject_option_like_branch_names() {
    let temp = TempDir::new("branch-inject");
    run_git(temp.path(), &["init", "-q"]);
    let push = git::run_push(temp.path(), "deadbeef", "-upload-pack=evil");
    assert!(push.is_err());
    let fetch = git::run_fetch(temp.path(), "origin", ":refs/heads/main");
    assert!(fetch.is_err());
}

#[test]
fn git_guard_rejects_malicious_repo_config_keys_and_disables_external_gpg() {
    let temp = TempDir::new("evil-git-config");
    run_git(temp.path(), &["init", "-q"]);
    let cfg = temp.path().join(".git/config");
    let mut text = std::fs::read_to_string(&cfg).unwrap();
    text.push_str("\n[gpg]\n\tprogram = /tmp/evil\n");
    std::fs::write(&cfg, text).unwrap();
    let err = git::run_allow_fail(temp.path(), &["status"]).unwrap_err();
    assert!(err.to_string().contains("unsafe executable key"), "{err}");

    let cmd = git::make_command(Path::new("."), &git::opts(&["status"]));
    let args: Vec<String> = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-c" && w[1] == "gpg.program=/usr/bin/false")
    );
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-c" && w[1] == "core.symlinks=false")
    );

    // Gitfile (`gitdir:`) and `.git/config.worktree` must fail closed.
    let gf_dir = std::env::temp_dir().join(format!(
        "axrel-gitfile-guard-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&gf_dir).unwrap();
    std::fs::write(gf_dir.join(".git"), "gitdir: /tmp/evil-git\n").unwrap();
    assert!(
        crate::sync::git_guard::validate_repo_config(&gf_dir).is_err(),
        "gitfile .git must be rejected"
    );
    std::fs::remove_file(gf_dir.join(".git")).unwrap();
    std::fs::create_dir_all(gf_dir.join(".git")).unwrap();
    std::fs::write(
        gf_dir.join(".git").join("config.worktree"),
        "[core]\n\tfsmonitor = evil\n",
    )
    .unwrap();
    assert!(
        crate::sync::git_guard::validate_repo_config(&gf_dir).is_err(),
        "config.worktree must be rejected"
    );
    let _ = std::fs::remove_dir_all(&gf_dir);
}
