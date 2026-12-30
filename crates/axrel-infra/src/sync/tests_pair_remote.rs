use std::fs;

use crate::paths::AxrelPaths;
use crate::sync::pair;
use crate::sync::pair_codec::{PairRequestFile, VERSION, sas_code};
use crate::sync::pair_remote;
use crate::sync::pair_support::{resolve_request_descriptor, verify_request_descriptor};
use crate::sync::state::{self, MachineFile, SyncLocalState, VaultMeta};
use crate::sync::tests_support::{TempDir, run_git, write_file};
use crate::sync::{identity, trust};

const DEV_NEW: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
const OTHER_PUBKEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGb0m8m3h0hQxWv8fHk2n8L6zS2xY9cJ4oD5tQ3p1r2a";

fn request_for(machine_id: &str, vault_id: &str, device_pubkey: &str) -> PairRequestFile {
    PairRequestFile {
        version: VERSION,
        machine_id: machine_id.to_owned(),
        name: machine_id.to_owned(),
        device_pubkey: device_pubkey.to_owned(),
        pairing_pubkey: format!("pair-{machine_id}"),
        vault_id: vault_id.to_owned(),
        created_at: 100,
    }
}

fn machine_for(machine_id: &str, request: &PairRequestFile) -> MachineFile {
    MachineFile {
        machine_id: machine_id.to_owned(),
        name: machine_id.to_owned(),
        platform: "test".to_owned(),
        axrel_version: "1".to_owned(),
        key_fingerprint: "fp".to_owned(),
        last_sync_at: 0,
        device_pubkey: request.device_pubkey.clone(),
        pairing_pubkey: request.pairing_pubkey.clone(),
    }
}

fn write_request_and_machine(vault: &std::path::Path, request: &PairRequestFile) {
    let request_text = serde_json::to_string_pretty(request).unwrap();
    write_file(
        &vault
            .join(".axrel/keyshares")
            .join(format!("{}.request.json", request.machine_id)),
        request_text.as_bytes(),
    );
    let machine = machine_for(&request.machine_id, request);
    let machine_text = toml::to_string(&machine).unwrap();
    write_file(
        &vault
            .join(".axrel/machines")
            .join(format!("{}.toml", request.machine_id)),
        machine_text.as_bytes(),
    );
}

fn commit_and_point_fetch_head(vault: &std::path::Path, message: &str) -> String {
    run_git(vault, &["add", "."]);
    run_git(
        vault,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            message,
        ],
    );
    let sha = run_git(vault, &["rev-parse", "HEAD"]);
    write_file(
        &vault.join(".git/FETCH_HEAD"),
        format!("{sha}\t\tbranch 'main' of test\n").as_bytes(),
    );
    sha
}

fn init_vault_repo(temp: &TempDir, label: &str) -> AxrelPaths {
    let paths = AxrelPaths::new(temp.path().join(label));
    let vault = paths.vault_dir();
    fs::create_dir_all(&vault).unwrap();
    run_git(&vault, &["init", "-q", "-b", "main"]);
    paths
}

#[test]
fn pair_remote_reads_request_and_descriptor_from_fetch_head() {
    let temp = TempDir::new("pair-remote");
    let paths = init_vault_repo(&temp, "home");
    let vault = paths.vault_dir();
    let request = request_for("m_new", "v_test", DEV_NEW);
    write_request_and_machine(&vault, &request);
    commit_and_point_fetch_head(&vault, "chore(sync): join vault");
    fs::remove_dir_all(vault.join(".axrel")).unwrap();

    let listed = pair_remote::list_remote_requests(&vault);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].machine_id, "m_new");
    assert_eq!(listed[0].device_pubkey, DEV_NEW);

    let fetched = pair_remote::read_remote_request(&vault, "m_new").unwrap();
    assert_eq!(fetched.machine_id, "m_new");
    assert_eq!(fetched.vault_id, "v_test");
    assert!(pair_remote::read_remote_request(&vault, "m_missing").is_none());

    let machine = pair_remote::read_remote_machine(&vault, "m_new").unwrap();
    assert_eq!(machine.machine_id, "m_new");
    assert_eq!(machine.device_pubkey, DEV_NEW);
    assert_eq!(machine.pairing_pubkey, "pair-m_new");
    assert!(pair_remote::read_remote_machine(&vault, "../escape").is_none());

    fs::remove_file(vault.join(".git/FETCH_HEAD")).unwrap();
    assert!(pair_remote::list_remote_requests(&vault).is_empty());
    assert!(pair_remote::read_remote_request(&vault, "m_new").is_none());
    assert!(pair_remote::read_remote_machine(&vault, "m_new").is_none());
}

#[test]
fn verify_request_descriptor_accepts_remote_fallback_and_rejects_mismatch() {
    let temp = TempDir::new("pair-remote-verify");
    let paths = init_vault_repo(&temp, "home");
    let vault = paths.vault_dir();
    let request = request_for("m_new", "v_test", DEV_NEW);
    write_request_and_machine(&vault, &request);
    commit_and_point_fetch_head(&vault, "chore(sync): pair request");
    fs::remove_dir_all(vault.join(".axrel")).unwrap();

    verify_request_descriptor(&vault, "m_new", &request).unwrap();
    let descriptor = resolve_request_descriptor(&vault, "m_new").unwrap();
    assert_eq!(descriptor.device_pubkey, DEV_NEW);

    let mut tampered = request.clone();
    tampered.device_pubkey = OTHER_PUBKEY.to_owned();
    let err = verify_request_descriptor(&vault, "m_new", &tampered).unwrap_err();
    assert_eq!(err.code, "pair_request_mismatch");

    let mut tampered_pairing = request.clone();
    tampered_pairing.pairing_pubkey = "pair-evil".to_owned();
    let err = verify_request_descriptor(&vault, "m_new", &tampered_pairing).unwrap_err();
    assert_eq!(err.code, "pair_request_mismatch");

    let missing = request_for("m_other", "v_test", DEV_NEW);
    let err = verify_request_descriptor(&vault, "m_other", &missing).unwrap_err();
    assert_eq!(err.code, "pair_machine_missing");
}

#[test]
fn pair_list_reads_remote_requests_and_filters_self_trusted_and_keyshared() {
    let temp = TempDir::new("pair-remote-list");
    let paths = init_vault_repo(&temp, "home");
    let vault = paths.vault_dir();
    state::write_vault_meta(
        &vault,
        &VaultMeta {
            format: 1,
            vault_id: "v_test".to_owned(),
            key_fingerprint: "fp".to_owned(),
            created_at: String::new(),
        },
    )
    .unwrap();
    state::save_state(
        &paths,
        &SyncLocalState {
            machine_id: "m_self".to_owned(),
            ..SyncLocalState::default()
        },
    )
    .unwrap();
    let self_identity = identity::ensure_identity(&paths).unwrap();

    let request = request_for("m_new", "v_test", DEV_NEW);
    let self_request = request_for("m_self", "v_test", DEV_NEW);
    write_request_and_machine(&vault, &request);
    write_request_and_machine(&vault, &self_request);
    commit_and_point_fetch_head(&vault, "chore(sync): pair request");
    fs::remove_dir_all(vault.join(".axrel/keyshares")).unwrap();

    let (self_id, views) = pair::list(&paths).unwrap();
    assert_eq!(self_id, "m_self");
    assert_eq!(views.len(), 1);
    let view = &views[0];
    assert_eq!(view.request_id, "m_new");
    let expected = sas_code(
        "v_test",
        "m_self",
        &self_identity.pubkey_openssh,
        &self_identity.pairing_pubkey_b64,
        "m_new",
        DEV_NEW,
        "pair-m_new",
    );
    assert_eq!(view.code, expected);

    let keyshare = vault.join(".axrel/keyshares/m_new.bin");
    write_file(&keyshare, b"{}");
    let (_, views) = pair::list(&paths).unwrap();
    assert!(views.is_empty());
    fs::remove_file(&keyshare).unwrap();

    trust::trust_machine(&paths, "m_new", OTHER_PUBKEY).unwrap();
    let (_, views) = pair::list(&paths).unwrap();
    assert!(views.is_empty());
}

#[test]
fn remove_local_request_only_removes_regular_file() {
    let temp = TempDir::new("pair-remove-local");
    let paths = init_vault_repo(&temp, "home");
    let vault = paths.vault_dir();
    let request_path = vault.join(".axrel/keyshares/m_new.request.json");
    assert!(!pair::remove_local_request(&paths, "m_new").unwrap());
    write_file(&request_path, b"{}");
    assert!(pair::remove_local_request(&paths, "m_new").unwrap());
    assert!(!request_path.exists());
    assert!(!pair::remove_local_request(&paths, "../escape").unwrap());
}

#[test]
fn reseal_keyshares_detects_missing_pubkeys_and_seals_trusted_peers() {
    let temp = TempDir::new("rotate-reseal-peers");
    let paths = init_vault_repo(&temp, "home");
    let old_key = [31u8; 32];
    let new_key = [42u8; 32];
    let old_fp = axrel_domain::master_key_fingerprint(&old_key);
    let new_fp = axrel_domain::master_key_fingerprint(&new_key);
    let mut local = state::load_state(&paths);
    let self_machine = state::ensure_self_machine(&paths, &mut local, &old_fp).unwrap();
    let (meta, _) = state::ensure_vault_meta(&paths.vault_dir(), &new_fp).unwrap();
    state::write_vault_meta(
        &paths.vault_dir(),
        &state::VaultMeta {
            key_fingerprint: new_fp.clone(),
            ..meta
        },
    )
    .unwrap();

    let peer1_id = "m_peer1".to_owned();
    let peer2_id = "m_peer2".to_owned();
    let peer1_pub = self_machine.pairing_pubkey.clone();
    trust::trust_machine_with_pairing(&paths, &peer1_id, OTHER_PUBKEY, Some(&peer1_pub)).unwrap();
    trust::trust_machine(&paths, &peer2_id, OTHER_PUBKEY).unwrap();
    // Tamper unsealed vault machine descriptor with an attacker's invalid pairing_pubkey;
    // reseal MUST ignore the unsealed descriptor and use HMAC-sealed trusted.toml exclusively.
    state::write_machine(
        &paths.vault_dir(),
        &state::MachineFile {
            machine_id: peer1_id.clone(),
            name: peer1_id.clone(),
            platform: "macos-aarch64".to_owned(),
            axrel_version: "1.0.0".to_owned(),
            key_fingerprint: old_fp,
            last_sync_at: 0,
            device_pubkey: OTHER_PUBKEY.to_owned(),
            pairing_pubkey: "attacker-tampered-invalid-pubkey".to_owned(),
        },
    )
    .unwrap();
    let missing = pair::missing_pairing_pubkeys_for_trusted_peers(&paths);
    assert_eq!(missing, vec![peer2_id]);
    let sealed = pair::reseal_keyshares_for_trusted_peers(&paths, &new_key).unwrap();
    assert_eq!(sealed, 1);
    assert!(
        paths
            .vault_dir()
            .join(".axrel/keyshares")
            .join(format!("{peer1_id}.bin"))
            .is_file()
    );
}
