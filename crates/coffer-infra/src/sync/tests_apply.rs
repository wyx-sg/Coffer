use std::fs;

use crate::paths::CofferPaths;
use crate::sync::git::{self, TreeEntry};
use crate::sync::round_remote::fetch_remote;
use crate::sync::round_settle::Preflight;
use crate::sync::round_settle_secrets::unstage_secret_changes;
use crate::sync::state::{MachineFile, SyncLocalState, VaultMeta, VaultSyncConfig};
use crate::sync::tests_support::{TempDir, run_git, write_file};
use crate::sync::{join_local, round_toml_merge, scan};

fn preflight(remote: &str) -> Preflight {
    Preflight {
        meta: VaultMeta {
            format: 2,
            vault_id: "v1".to_owned(),
            key_fingerprint: "fp".to_owned(),
            created_at: String::new(),
        },
        config: VaultSyncConfig::default(),
        machine: MachineFile {
            machine_id: "m_self".to_owned(),
            name: "Self".to_owned(),
            platform: "test".to_owned(),
            coffer_version: "1".to_owned(),
            key_fingerprint: "fp".to_owned(),
            last_sync_at: 0,
            device_pubkey: String::new(),
            pairing_pubkey: String::new(),
        },
        key_state: "same".to_owned(),
        branch: "main".to_owned(),
        remote: remote.to_owned(),
    }
}

#[test]
fn write_remote_entry_rejects_unsafe_symlink_targets() {
    let temp = TempDir::new("join-symlink");
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    let sha = git::hash_object(&vault, b"/etc/passwd").unwrap();
    let entry = TreeEntry {
        mode: "120000".to_owned(),
        sha: sha.clone(),
        path: "knowledge/evil-link".to_owned(),
    };
    let err = join_local::write_remote_entry(&vault, &entry).unwrap_err();
    assert_eq!(err.code, "sync_unsafe_symlink");
    assert!(fs::symlink_metadata(vault.join("knowledge/evil-link")).is_err());
    let escape_sha = git::hash_object(&vault, b"../../outside").unwrap();
    let escape = TreeEntry {
        mode: "120000".to_owned(),
        sha: escape_sha,
        path: "knowledge/escape-link".to_owned(),
    };
    assert_eq!(
        join_local::write_remote_entry(&vault, &escape)
            .unwrap_err()
            .code,
        "sync_unsafe_symlink"
    );
    let safe_sha = git::hash_object(&vault, b"../skills/b.md").unwrap();
    let safe = TreeEntry {
        mode: "120000".to_owned(),
        sha: safe_sha,
        path: "knowledge/link.md".to_owned(),
    };
    join_local::write_remote_entry(&vault, &safe).unwrap();
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(vault.join("knowledge/link.md")).unwrap(),
        std::path::PathBuf::from("../skills/b.md")
    );

    // APFS case-folding / Unicode obfuscated .GIT/config must be rejected.
    let cfg_sha = git::hash_object(&vault, b"[core]\nfsmonitor = evil\n").unwrap();
    for evil_path in [".GIT/config", ".git\u{200c}/config", ".git./config"] {
        let evil = TreeEntry {
            mode: "100644".to_owned(),
            sha: cfg_sha.clone(),
            path: evil_path.to_owned(),
        };
        assert_eq!(
            join_local::write_remote_entry(&vault, &evil)
                .unwrap_err()
                .code,
            "sync_unsafe_path",
            "expected rejection for {evil_path:?}"
        );
    }

    // Chained symlink (symlink pointing to another symlink) must be rejected.
    let chain_sha = git::hash_object(&vault, b"link.md").unwrap();
    let chain = TreeEntry {
        mode: "120000".to_owned(),
        sha: chain_sha,
        path: "knowledge/chain.md".to_owned(),
    };
    assert_eq!(
        join_local::write_remote_entry(&vault, &chain)
            .unwrap_err()
            .code,
        "sync_unsafe_symlink"
    );

    // cat_blob must reject non-hex OIDs / argument injection.
    assert!(git::cat_blob(&vault, "--batch").is_err());
    assert!(git::cat_blob(&vault, "HEAD:secrets/a.enc").is_err());
}

#[cfg(unix)]
#[test]
fn scan_walks_skip_symlink_loops_node_modules_and_target() {
    let temp = TempDir::new("scan-loop");
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    write_file(&vault.join("knowledge/a.md"), b"plain text\n");
    write_file(&vault.join("node_modules/big.bin"), &vec![b'x'; 1024]);
    write_file(&vault.join("target/big.bin"), &vec![b'x'; 1024]);
    std::os::unix::fs::symlink(".", vault.join("loop")).unwrap();
    std::os::unix::fs::symlink("..", vault.join("knowledge/up")).unwrap();
    let large = scan::list_large_files(&vault, 100, &[]).unwrap();
    assert!(large.is_empty(), "unexpected large files: {large:?}");
    let store =
        crate::secret_store::SecretStore::new(paths.secrets_dir(), b"test-key-32-bytes").unwrap();
    let (findings, scanned) = scan::scan_working_tree(&paths, &store).unwrap();
    assert!(findings.is_empty());
    assert_eq!(scanned, 1);
    assert!(scan::vault_mtime_ns(&vault) > 0);
}

#[test]
fn structured_merge_validates_merged_output_with_domain_parser() {
    let temp = TempDir::new("toml-validate");
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    let base =
        "[[server]]\nname = \"base\"\ntransport = \"http\"\nurl = \"https://base.invalid/mcp\"\n";
    let local = format!("{base}\n[[server]]\nname = \"bad\"\ntransport = \"http\"\n");
    let remote = format!(
        "{base}\n[[server]]\nname = \"remote\"\ntransport = \"http\"\nurl = \"https://remote.invalid/mcp\"\n"
    );
    let entry = |path: &str, text: &str| TreeEntry {
        mode: "100644".to_owned(),
        sha: git::hash_object(&vault, text.as_bytes()).unwrap(),
        path: path.to_owned(),
    };
    let base_entry = entry("mcp.toml", base);
    let left_entry = entry("mcp.toml", &local);
    let right_entry = entry("mcp.toml", &remote);
    let invalid = round_toml_merge::structured_merge(
        &vault,
        "mcp.toml",
        Some(&base_entry),
        &left_entry,
        &right_entry,
    )
    .unwrap();
    assert!(
        invalid.is_none(),
        "schema-invalid merge must fall back to conflict"
    );
    let valid_local = format!(
        "{base}\n[[server]]\nname = \"local\"\ntransport = \"http\"\nurl = \"https://local.invalid/mcp\"\n"
    );
    let left_valid = entry("mcp.toml", &valid_local);
    let merged = round_toml_merge::structured_merge(
        &vault,
        "mcp.toml",
        Some(&base_entry),
        &left_valid,
        &right_entry,
    )
    .unwrap()
    .unwrap();
    assert!(merged.contains("local"));
    assert!(merged.contains("remote"));
}

#[cfg(unix)]
#[test]
fn fetch_remote_treats_branch_missing_as_rewritten_and_missing_meta_as_error() {
    let temp = TempDir::new("remote-guards");
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    run_git(temp.path(), &["init", "-q", "--bare", "remote.git"]);
    let remote = temp.path().join("remote.git");
    let remote_str = remote.to_string_lossy().into_owned();
    run_git(&vault, &["remote", "add", "origin", &remote_str]);
    let pre = preflight(&remote_str);
    let mut local_state = SyncLocalState {
        last_seen_remote_tip: Some("deadbeef".to_owned()),
        branch: "main".to_owned(),
        ..SyncLocalState::default()
    };
    let err = fetch_remote(&paths, &mut local_state, &pre, "local-tip").unwrap_err();
    assert_eq!(err.code, "remote_rewritten");

    let work = temp.path().join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&work, &["init", "-q", "-b", "main"]);
    write_file(&work.join("note.md"), b"no vault meta\n");
    run_git(&work, &["add", "."]);
    run_git(
        &work,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-m",
            "init",
        ],
    );
    run_git(&work, &["remote", "add", "origin", &remote_str]);
    run_git(&work, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let tip = run_git(&work, &["rev-parse", "HEAD"]);
    let mut state = SyncLocalState {
        last_seen_remote_tip: Some(tip),
        branch: "main".to_owned(),
        ..SyncLocalState::default()
    };
    let err = fetch_remote(&paths, &mut state, &pre, "local-tip").unwrap_err();
    assert_eq!(err.code, "remote_vault_meta_missing");
}

#[test]
fn key_differs_unstages_and_restores_deleted_secret_from_base() {
    let temp = TempDir::new("secret-restore");
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    write_file(&vault.join("secrets/a.enc"), b"ciphertext-base");
    run_git(&vault, &["add", "."]);
    run_git(
        &vault,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "--no-verify",
            "-m",
            "init",
        ],
    );
    let base: std::collections::BTreeMap<String, TreeEntry> = git::ls_tree(&vault, "HEAD")
        .unwrap()
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    fs::remove_file(vault.join("secrets/a.enc")).unwrap();
    git::add_all_excluding(&vault, &[]).unwrap();
    let staged = git::staged_entries(&vault).unwrap();
    unstage_secret_changes(&vault, &base, &staged).unwrap();
    assert_eq!(
        fs::read(vault.join("secrets/a.enc")).unwrap(),
        b"ciphertext-base"
    );
    let staged_after = git::staged_entries(&vault).unwrap();
    assert_eq!(
        staged_after
            .get("secrets/a.enc")
            .map(|entry| entry.sha.as_str()),
        base.get("secrets/a.enc").map(|entry| entry.sha.as_str())
    );
}
