//! Unit tests for sync layout validation helpers.

use super::*;

#[test]
fn areas_sizes_and_binary_probe() {
    assert_eq!(area_of("knowledge/acct/a.md"), "knowledge");
    assert_eq!(area_of("mcp.toml"), "root-config");
    assert_eq!(area_of(".coffer/conflicts/c.toml"), "metadata");
    assert_eq!(parse_size_bytes("10MB"), Some(10 * 1024 * 1024));
    assert_eq!(parse_size_bytes("512 kb"), Some(512 * 1024));
    assert_eq!(parse_size_bytes("oops"), None);
    assert!(is_binary_bytes(b"abc\0def"));
    assert!(!is_binary_bytes(b"plain text"));
}

#[test]
fn validates_and_displays_remote_urls() {
    assert!(validate_remote_url("git@github.com:me/vault.git").is_ok());
    assert!(validate_remote_url("ssh://git@host/me/vault.git").is_ok());
    assert!(validate_remote_url("https://github.com/me/vault.git").is_ok());
    assert!(validate_remote_url("/tmp/remote.git").is_ok());
    assert!(validate_remote_url("https://user:token@github.com/me/vault.git").is_err());
    assert!(validate_remote_url("https://ghp_secret@github.com/me/vault.git").is_err());
    assert!(validate_remote_url("").is_err());
    assert!(validate_remote_url(" https://github.com/me/vault.git").is_err());
    assert!(validate_remote_url("https://github.com/me/vault .git").is_err());
    assert!(validate_remote_url("-u./payload").is_err());
    assert!(validate_remote_url("--upload-pack=evil").is_err());
    assert!(validate_remote_url("ext::sh -c evil").is_err());
    assert!(validate_remote_url("fd::3").is_err());
    assert!(validate_remote_url("file:///tmp/remote.git").is_err());
    assert!(validate_remote_url("relative/path.git").is_err());
    assert_eq!(
        display_remote_url("https://user:token@github.com/me/vault.git"),
        "https://github.com/me/vault.git"
    );
    assert_eq!(
        display_remote_url("git@github.com:me/vault.git"),
        "github.com/me/vault.git"
    );
}

#[test]
fn rejects_unsafe_branch_names() {
    assert!(validate_branch_name("main").is_ok());
    assert!(validate_branch_name("feature/sync-fix_1").is_ok());
    assert!(validate_branch_name("-upload-pack=evil").is_err());
    assert!(validate_branch_name(":bad").is_err());
    assert!(validate_branch_name("bad..range").is_err());
    assert!(validate_branch_name("bad branch").is_err());
    assert!(validate_branch_name(" main").is_err());
    assert!(validate_branch_name("bad\nname").is_err());
    assert!(validate_branch_name("bad:ref").is_err());
}

#[test]
fn rejects_escaping_and_absolute_symlink_targets() {
    assert!(validate_symlink_target("knowledge/a.md", "../skills/b.md").is_ok());
    assert!(validate_symlink_target("knowledge/a.md", "../../outside").is_err());
    assert!(validate_symlink_target("knowledge/a.md", "/etc/passwd").is_err());
    assert!(validate_symlink_target("knowledge/a.md", "").is_err());
    assert!(validate_symlink_target("a.md", "../b.md").is_err());
    assert!(validate_symlink_target("knowledge/a.md", "..").is_err());
    assert!(validate_symlink_target("knowledge/a.md", "sub/..").is_err());
    assert!(validate_symlink_target("knowledge/a.md", "../.GIT/config").is_err());
}

#[test]
fn rejects_case_folded_and_obfuscated_git_segments() {
    assert!(validate_sync_rel_path("knowledge/note.md").is_ok());
    assert!(validate_sync_rel_path(".coffer/vault.toml").is_ok());
    for bad in [
        ".git/config",
        ".GIT/config",
        "sub/.Git/hooks/pre-commit",
        ".git./config",
        ".git /config",
        ".git\u{200c}/config",
        ".g\u{feff}it/config",
        ".GITMODULES",
        ".gitattributes.",
        ".Trash/x",
        "../outside",
        "/abs/path",
        "a\\b",
    ] {
        assert!(
            validate_sync_rel_path(bad).is_err(),
            "expected forbidden sync path to be rejected: {bad:?}"
        );
    }
}
