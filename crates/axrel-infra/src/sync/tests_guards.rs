use std::fs;

use axrel_ipc::{SyncConflictSide, SyncHoldView, SyncResolveRequest, SyncRestoreRequest};

use crate::paths::AxrelPaths;
use crate::secret_store::SecretStore;
use crate::sync::git;
use crate::sync::tests_support::{TempDir, run_git, write_file};
use crate::sync::{conflicts, holds, records, restore};

fn conflict_side(blob: &str) -> SyncConflictSide {
    SyncConflictSide {
        machine: "m".to_owned(),
        commit: "commit".to_owned(),
        blob: blob.to_owned(),
        at: 1,
        deleted: false,
    }
}

#[test]
fn sensitive_conflicts_reject_edited_delete_export_and_prompt() {
    let temp = TempDir::new("sensitive-conflict");
    let paths = AxrelPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    for (path, kind) in [
        ("secrets/api.enc", "both_changed"),
        ("knowledge/logo.png", "binary"),
    ] {
        let kept_sha = git::hash_object(&vault, b"kept").unwrap();
        let other_sha = git::hash_object(&vault, b"other").unwrap();
        let record = records::create_conflict_record(
            path,
            kind,
            conflict_side(&kept_sha),
            conflict_side(&other_sha),
            None,
            "r",
        );
        records::write_conflict(&vault, &record).unwrap();
        for choice in ["edited", "delete"] {
            let err = conflicts::resolve(
                &paths,
                &record.id,
                &SyncResolveRequest {
                    choice: choice.to_owned(),
                    expected_head: None,
                },
            )
            .unwrap_err();
            assert_eq!(err.code, "conflict_choice_unsupported");
        }
        assert_eq!(
            conflicts::export_other(&paths, &record.id)
                .unwrap_err()
                .code,
            "conflict_export_unsupported"
        );
        assert_eq!(
            conflicts::conflict_prompt(&paths, &record.id)
                .unwrap_err()
                .code,
            "conflict_prompt_unsupported"
        );
    }
}

#[test]
fn conflict_undo_rejects_changed_worktree_file() {
    let temp = TempDir::new("conflict-undo");
    let paths = AxrelPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    write_file(&vault.join("knowledge/doc.md"), b"kept\n");
    let kept_sha = git::hash_object(&vault, b"kept\n").unwrap();
    let other_sha = git::hash_object(&vault, b"other\n").unwrap();
    let record = records::create_conflict_record(
        "knowledge/doc.md",
        "both_changed",
        conflict_side(&kept_sha),
        conflict_side(&other_sha),
        None,
        "r",
    );
    records::write_conflict(&vault, &record).unwrap();
    conflicts::resolve(
        &paths,
        &record.id,
        &SyncResolveRequest {
            choice: "other".to_owned(),
            expected_head: None,
        },
    )
    .unwrap();
    assert_eq!(
        fs::read(vault.join("knowledge/doc.md")).unwrap(),
        b"other\n"
    );
    write_file(&vault.join("knowledge/doc.md"), b"user edited\n");
    let err = conflicts::undo(&paths, &record.id).unwrap_err();
    assert_eq!(err.code, "conflict_undo_stale");
    assert_eq!(
        fs::read(vault.join("knowledge/doc.md")).unwrap(),
        b"user edited\n"
    );
}

#[test]
fn move_to_secret_rejects_stale_hash_before_writing_secret() {
    let temp = TempDir::new("hold-move-stale");
    let paths = AxrelPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    write_file(
        &vault.join("config.toml"),
        b"api_key = \"plaintext-value\"\n",
    );
    let store = SecretStore::new(paths.secrets_dir(), b"test-key-32-bytes-ok").unwrap();
    let hold = records::upsert_hold(
        &paths,
        SyncHoldView {
            id: String::new(),
            kind: "plaintext".to_owned(),
            paths: vec!["config.toml".to_owned()],
            message: "holds plaintext".to_owned(),
            detail: String::new(),
            created_at: 0,
            line: Some(1),
            blob: Some(records::content_hash_hex(b"different content")),
            area: None,
            count: 1,
        },
    )
    .unwrap();
    let err = holds::move_to_secret(&paths, &store, &hold.id, "moved", "fp").unwrap_err();
    assert_eq!(err.code, "hold_stale");
    assert!(store.get("moved").is_err());
    assert_eq!(
        fs::read_to_string(vault.join("config.toml")).unwrap(),
        "api_key = \"plaintext-value\"\n"
    );
}

#[test]
fn restore_refuses_dirty_worktree_and_excludes_vault_metadata_on_full_restore() {
    let temp = TempDir::new("restore-guard");
    let paths = AxrelPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    write_file(&vault.join(".axrel/vault.toml"), b"v1\n");
    write_file(&vault.join("knowledge/a.md"), b"old\n");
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
            "first",
        ],
    );
    let first_sha = run_git(&vault, &["rev-parse", "HEAD"]);
    write_file(&vault.join(".axrel/vault.toml"), b"v2\n");
    write_file(&vault.join("knowledge/a.md"), b"new\n");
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
            "second",
        ],
    );
    let store = SecretStore::new(paths.secrets_dir(), b"test-key-32-bytes-ok").unwrap();
    write_file(&vault.join("knowledge/a.md"), b"dirty\n");
    let err = restore::restore(
        &paths,
        &store,
        "fp",
        &SyncRestoreRequest {
            sha: first_sha.clone(),
            paths: Vec::new(),
            dry_run: false,
        },
        "ui",
    )
    .unwrap_err();
    assert_eq!(err.code, "worktree_dirty");
    write_file(&vault.join("knowledge/a.md"), b"new\n");
    restore::restore(
        &paths,
        &store,
        "fp",
        &SyncRestoreRequest {
            sha: first_sha,
            paths: Vec::new(),
            dry_run: false,
        },
        "ui",
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(vault.join("knowledge/a.md")).unwrap(),
        "old\n"
    );
    assert_eq!(
        fs::read_to_string(vault.join(".axrel/vault.toml")).unwrap(),
        "v2\n"
    );
}

#[test]
fn run_round_refuses_while_rotation_in_progress_and_recovers_apply_stash() {
    let temp = TempDir::new("sync-rotation-stash");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    fs::create_dir_all(paths.policy_dir()).unwrap();
    fs::create_dir_all(paths.vault_dir().join("secrets")).unwrap();

    // 1. rotation-in-progress.json blocks sync fail-closed.
    fs::write(crate::sync::rotate::rotation_marker_path(&paths), b"{}").unwrap();
    let secrets = crate::secret_store::SecretStore::new(
        paths.secrets_dir(),
        b"test-key-32-bytes-12345678901234",
    )
    .unwrap();
    let err = crate::sync::round::run_round(
        &paths,
        &secrets,
        "000000000000",
        &axrel_ipc::SyncRunRequest::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "rotation_in_progress");

    // 2. Leftover apply-stash pre-image is restored (with 0600 on secrets/*) and cleaned up.
    let stash = paths.sync_stash_dir().join("r_crash/secrets");
    fs::create_dir_all(&stash).unwrap();
    fs::write(stash.join("api.enc"), b"pre-image").unwrap();
    fs::write(paths.secrets_dir().join("api.enc"), b"half-applied").unwrap();
    let restored = crate::sync::records::recover_aborted_apply_stash(&paths).unwrap();
    assert_eq!(restored, 1);
    assert_eq!(
        fs::read(paths.secrets_dir().join("api.enc")).unwrap(),
        b"pre-image"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(paths.secrets_dir().join("api.enc"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(!paths.sync_stash_dir().join("r_crash").exists());
}
