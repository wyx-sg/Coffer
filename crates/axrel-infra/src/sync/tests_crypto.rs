use std::fs;

use base64::Engine as _;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as KemTrait, Serializable};

use crate::bindings_store::{BindingsStore, SecretBindingsDocument};
use crate::master_key::encode_hex_key;
use crate::paths::AxrelPaths;
use crate::policy_store::PolicyStore;
use crate::secret_store::SecretStore;
use crate::sync::identity;
use crate::sync::pair_codec::{PairRequestFile, VERSION, open_with, pair_aad, sas_code, seal_for};
use crate::sync::pair_support::verify_request_descriptor;
use crate::sync::state::{self, MachineFile};
use crate::sync::tests_support::{TempDir, run_git, write_file};
use crate::sync::{rotate, trust, verify};

fn hpke_pub_b64(seed: &[u8; 32]) -> String {
    let private = <X25519HkdfSha256 as KemTrait>::PrivateKey::from_bytes(seed).unwrap();
    let public = X25519HkdfSha256::sk_to_pk(&private);
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(public.to_bytes())
}

#[test]
fn sas_code_binds_device_pubkeys_and_hpke_authenticates_sender() {
    let base = sas_code(
        "v1",
        "m_a",
        "ssh-ed25519 DEV_A",
        "pair_a",
        "m_b",
        "ssh-ed25519 DEV_B",
        "pair_b",
    );
    let symmetric = sas_code(
        "v1",
        "m_b",
        "ssh-ed25519 DEV_B",
        "pair_b",
        "m_a",
        "ssh-ed25519 DEV_A",
        "pair_a",
    );
    assert_eq!(base, symmetric);
    let changed_device = sas_code(
        "v1",
        "m_a",
        "ssh-ed25519 EVIL",
        "pair_a",
        "m_b",
        "ssh-ed25519 DEV_B",
        "pair_b",
    );
    assert_ne!(base, changed_device);
    let changed_pairing = sas_code(
        "v1",
        "m_a",
        "ssh-ed25519 DEV_A",
        "pair_evil",
        "m_b",
        "ssh-ed25519 DEV_B",
        "pair_b",
    );
    assert_ne!(base, changed_pairing);
    assert_ne!(
        pair_aad("v1", "m_a", "DEV_A", "PAIR_A", "m_b", "DEV_B", "PAIR_B"),
        pair_aad("v1", "m_a", "EVIL", "PAIR_A", "m_b", "DEV_B", "PAIR_B")
    );

    let sender_seed = [8u8; 32];
    let recipient_seed = [7u8; 32];
    let recipient_pub = hpke_pub_b64(&recipient_seed);
    let sender_pub = hpke_pub_b64(&sender_seed);
    let master_key = [9u8; 32];
    let info = pair_aad(
        "v1", "m_sender", "DEV_S", "PAIR_S", "m_recv", "DEV_R", "PAIR_R",
    );
    let (enc, ct) = seal_for(&sender_seed, &recipient_pub, &master_key, &info).unwrap();
    let opened = open_with(&recipient_seed, &sender_pub, &enc, &ct, &info).unwrap();
    assert_eq!(&*opened, &master_key);
    assert!(open_with(&recipient_seed, &hpke_pub_b64(&[6u8; 32]), &enc, &ct, &info).is_err());
    assert!(open_with(&recipient_seed, &sender_pub, &enc, &ct, b"other-info").is_err());
}

#[test]
fn approve_rejects_request_id_machine_id_mismatch() {
    let request = PairRequestFile {
        version: VERSION,
        machine_id: "m_real".to_owned(),
        name: "Other".to_owned(),
        device_pubkey: "ssh-ed25519 AAAA".to_owned(),
        pairing_pubkey: "pair".to_owned(),
        vault_id: "v1".to_owned(),
        created_at: 0,
    };
    let err =
        verify_request_descriptor(std::path::Path::new("."), "m_other", &request).unwrap_err();
    assert_eq!(err.code, "pair_request_mismatch");
}

fn machine_descriptor(vault: &std::path::Path, machine_id: &str, pubkey: &str) {
    let machine = MachineFile {
        machine_id: machine_id.to_owned(),
        name: machine_id.to_owned(),
        platform: "test".to_owned(),
        axrel_version: "1".to_owned(),
        key_fingerprint: "fp".to_owned(),
        last_sync_at: 0,
        device_pubkey: pubkey.to_owned(),
        pairing_pubkey: "pair-key".to_owned(),
    };
    state::write_machine(vault, &machine).unwrap();
}

#[test]
fn verify_rejects_untrusted_signed_join_commit_without_trusting_it() {
    let temp = TempDir::new("tofu-join");
    let victim_paths = AxrelPaths::new(temp.path().join("victim"));
    let attacker_paths = AxrelPaths::new(temp.path().join("attacker"));
    let vault = victim_paths.vault_dir();
    fs::create_dir_all(&vault).unwrap();
    run_git(&vault, &["init", "-q", "-b", "main"]);
    let victim_identity = identity::ensure_identity(&victim_paths).unwrap();
    trust::ensure_self(&victim_paths, "m_victim", &victim_identity.pubkey_openssh).unwrap();
    let attacker_identity = identity::ensure_identity(&attacker_paths).unwrap();
    machine_descriptor(&vault, "m_attacker", &attacker_identity.pubkey_openssh);
    write_file(&vault.join("knowledge/team/evil.md"), b"evil\n");
    identity::configure_git_signing(&vault, &attacker_identity).unwrap();
    run_git(&vault, &["add", "."]);
    run_git(
        &vault,
        &[
            "-c",
            "user.name=Mallory",
            "-c",
            "user.email=mallory@example.com",
            "commit",
            "-S",
            "-m",
            "chore(sync): join vault\n\nAxrel-Machine: m_attacker\nAxrel-Round: r1\nAxrel-Actor: attacker",
        ],
    );
    let trusted_before = fs::read_to_string(victim_paths.sync_trusted_path()).unwrap();
    let err = verify::verify_remote_commits(&victim_paths, None, "HEAD").unwrap_err();
    assert_eq!(err.code, "unverified_changes");
    let trusted_after = fs::read_to_string(victim_paths.sync_trusted_path()).unwrap();
    assert_eq!(trusted_before, trusted_after);
    assert!(!trusted_after.contains("m_attacker"));
    let allowed = fs::read_to_string(victim_paths.sync_dir().join("allowed_signers")).unwrap();
    assert!(!allowed.contains(&attacker_identity.pubkey_openssh));
}

#[test]
fn verify_accepts_trusted_signed_commit() {
    let temp = TempDir::new("trusted-signed");
    let paths = AxrelPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    fs::create_dir_all(&vault).unwrap();
    run_git(&vault, &["init", "-q", "-b", "main"]);
    let identity = identity::ensure_identity(&paths).unwrap();
    trust::ensure_self(&paths, "m_self", &identity.pubkey_openssh).unwrap();
    identity::configure_git_signing(&vault, &identity).unwrap();
    write_file(&vault.join("note.md"), b"ok\n");
    run_git(&vault, &["add", "."]);
    run_git(
        &vault,
        &[
            "-c",
            "user.name=Axrel",
            "-c",
            "user.email=axrel@local",
            "commit",
            "-S",
            "-m",
            "chore(sync): local changes\n\nAxrel-Machine: m_self\nAxrel-Round: r1\nAxrel-Actor: test",
        ],
    );
    verify::verify_remote_commits(&paths, None, "HEAD").unwrap();
}

#[test]
fn rotate_reseals_policy_and_bindings_under_new_key() {
    let temp = TempDir::new("reseal");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [11u8; 32];
    let new_key = [12u8; 32];
    let policy = PolicyStore::new(paths.policy_dir(), &old_key).unwrap();
    let policy_doc = axrel_domain::PolicyDocument::default();
    policy.save(&policy_doc).unwrap();
    let bindings = BindingsStore::new(paths.policy_dir(), &old_key).unwrap();
    let mut bindings_doc = SecretBindingsDocument::default();
    bindings_doc.grant("db", "local_process");
    bindings.save(&bindings_doc).unwrap();
    rotate::reseal_local_stores(&paths, &old_key, &new_key).unwrap();
    assert_eq!(
        PolicyStore::new(paths.policy_dir(), &new_key)
            .unwrap()
            .load()
            .unwrap(),
        policy_doc
    );
    assert!(
        PolicyStore::new(paths.policy_dir(), &old_key)
            .unwrap()
            .load()
            .is_err()
    );
    assert_eq!(
        BindingsStore::new(paths.policy_dir(), &new_key)
            .unwrap()
            .load()
            .unwrap(),
        bindings_doc
    );
    assert!(
        BindingsStore::new(paths.policy_dir(), &old_key)
            .unwrap()
            .load()
            .is_err()
    );
}

#[test]
fn reencrypt_secrets_commits_new_ciphertexts_and_master_key() {
    let temp = TempDir::new("rotate-ok");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [3u8; 32];
    let new_key = [4u8; 32];
    fs::create_dir_all(paths.local_dir()).unwrap();
    let store = SecretStore::new(paths.secrets_dir(), &old_key).unwrap();
    store.set("alpha", b"secret-alpha").unwrap();
    store.set("beta", b"secret-beta").unwrap();
    let count = rotate::reencrypt_secrets(&paths, &store, &old_key, &new_key).unwrap();
    assert_eq!(count, 2);
    let new_store = SecretStore::new(paths.secrets_dir(), &new_key).unwrap();
    assert_eq!(new_store.get("alpha").unwrap().as_slice(), b"secret-alpha");
    assert_eq!(new_store.get("beta").unwrap().as_slice(), b"secret-beta");
    assert!(store.get("alpha").is_err());
    let master = fs::read_to_string(paths.local_dir().join("master.key")).unwrap();
    assert_eq!(master.trim(), encode_hex_key(&new_key));
}

#[test]
fn reencrypt_secrets_leaves_old_ciphertexts_untouched_when_key_store_fails() {
    let temp = TempDir::new("rotate-rollback");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [5u8; 32];
    let new_key = [6u8; 32];
    let store = SecretStore::new(paths.secrets_dir(), &old_key).unwrap();
    store.set("alpha", b"secret-alpha").unwrap();
    store.set("beta", b"secret-beta").unwrap();
    let alpha_before = fs::read(paths.secrets_dir().join("alpha.enc")).unwrap();
    let beta_before = fs::read(paths.secrets_dir().join("beta.enc")).unwrap();
    write_file(&paths.local_dir(), b"block local dir creation");
    let err = rotate::reencrypt_secrets(&paths, &store, &old_key, &new_key).unwrap_err();
    assert_eq!(err.code, "master_key_store_failed");
    assert_eq!(
        fs::read(paths.secrets_dir().join("alpha.enc")).unwrap(),
        alpha_before
    );
    assert_eq!(
        fs::read(paths.secrets_dir().join("beta.enc")).unwrap(),
        beta_before
    );
    assert_eq!(store.get("alpha").unwrap().as_slice(), b"secret-alpha");
    let leftovers: Vec<_> = fs::read_dir(paths.secrets_dir())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".rotate-tmp-")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn reencrypt_secrets_aborts_before_staging_on_corrupt_secret() {
    let temp = TempDir::new("rotate-corrupt");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [7u8; 32];
    let new_key = [8u8; 32];
    fs::create_dir_all(paths.local_dir()).unwrap();
    let store = SecretStore::new(paths.secrets_dir(), &old_key).unwrap();
    store.set("alpha", b"secret-alpha").unwrap();
    let alpha_before = fs::read(paths.secrets_dir().join("alpha.enc")).unwrap();
    write_file(&paths.secrets_dir().join("bad.enc"), b"not-valid-base64");
    let err = rotate::reencrypt_secrets(&paths, &store, &old_key, &new_key).unwrap_err();
    assert_eq!(err.code, "rotate_secret_failed");
    assert_eq!(
        fs::read(paths.secrets_dir().join("alpha.enc")).unwrap(),
        alpha_before
    );
    assert_eq!(
        fs::read(paths.secrets_dir().join("bad.enc")).unwrap(),
        b"not-valid-base64"
    );
    assert!(!paths.local_dir().join("master.key").exists());
    let leftovers: Vec<_> = fs::read_dir(paths.secrets_dir())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".rotate-tmp-")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn recover_interrupted_rotation_reencrypts_remaining_secrets_and_clears_marker() {
    let temp = TempDir::new("rotate-recover");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [11u8; 32];
    let new_key = [22u8; 32];
    fs::create_dir_all(paths.local_dir()).unwrap();
    fs::create_dir_all(paths.policy_dir()).unwrap();

    // Simulate crash mid-rotation: master key already rotated (old key preserved as .prev.<fp>),
    // `alpha` already on new_key, `beta` still on old_key, rotation marker still present.
    let old_store = SecretStore::new(paths.secrets_dir(), &old_key).unwrap();
    let new_store = SecretStore::new(paths.secrets_dir(), &new_key).unwrap();
    new_store.set("alpha", b"val-alpha").unwrap();
    old_store.set("beta", b"val-beta").unwrap();
    crate::master_key::store_master_key(&paths, &new_key, Some(&old_key)).unwrap();

    let marker = rotate::RotationMarker {
        old_fingerprint: axrel_domain::master_key_fingerprint(&old_key),
        new_fingerprint: axrel_domain::master_key_fingerprint(&new_key),
        started_at: 1_700_000_000,
        secrets: vec!["alpha".to_owned(), "beta".to_owned()],
    };
    rotate::write_rotation_marker(&paths, &marker, &old_key, &new_key).unwrap();
    assert!(rotate::read_rotation_marker(&paths).is_some());

    let outcome = rotate::recover_interrupted_rotation(&paths, &new_key).unwrap();
    assert!(outcome.recovered);
    assert_eq!(outcome.reencrypted_count, 1);
    assert_eq!(outcome.already_current_count, 1);
    assert!(rotate::read_rotation_marker(&paths).is_none());
    assert_eq!(new_store.get("alpha").unwrap().as_slice(), b"val-alpha");
    assert_eq!(new_store.get("beta").unwrap().as_slice(), b"val-beta");

    // Second recovery call is a safe no-op.
    let again = rotate::recover_interrupted_rotation(&paths, &new_key).unwrap();
    assert!(!again.recovered);
}

#[test]
fn rotate_reseals_approvals_file_and_recovery_rejects_tampered_marker() {
    let temp = TempDir::new("rotate-approvals-seal");
    let paths = AxrelPaths::new(temp.path().to_path_buf());
    let old_key = [31u8; 32];
    let new_key = [32u8; 32];
    fs::create_dir_all(paths.policy_dir()).unwrap();
    let old_ks = axrel_domain::KeySet::derive(&old_key).unwrap();
    let payload = br#"{"consumed":{"apr-1":999999},"pending_macs":{"apr-2":["deadbeef",999999]}}"#;
    let mac = axrel_domain::seal_bytes(&old_ks, "axrel-approvals-seal/v1", payload).unwrap();
    let to_hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let from_hex = |s: &str| {
        s.as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect::<Vec<u8>>()
    };
    let sealed = serde_json::json!({
        "version": 1,
        "payload_b64": to_hex(payload),
        "mac_hex": to_hex(&mac),
    });
    let approvals_path = paths.policy_dir().join("approvals.sealed.json");
    fs::write(&approvals_path, serde_json::to_vec(&sealed).unwrap()).unwrap();

    rotate::reseal_local_stores(&paths, &old_key, &new_key).unwrap();
    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&approvals_path).unwrap()).unwrap();
    let after_payload = from_hex(after["payload_b64"].as_str().unwrap());
    let after_mac = from_hex(after["mac_hex"].as_str().unwrap());
    let new_ks = axrel_domain::KeySet::derive(&new_key).unwrap();
    axrel_domain::verify_seal(
        &new_ks,
        "axrel-approvals-seal/v1",
        &after_payload,
        &after_mac,
    )
    .unwrap();
    assert!(String::from_utf8_lossy(&after_payload).contains("apr-1"));
    assert!(!String::from_utf8_lossy(&after_payload).contains("deadbeef"));

    // Corrupt/forged rotation-in-progress.json must fail closed.
    fs::write(rotate::rotation_marker_path(&paths), r#"{"forged":true}"#).unwrap();
    let err = rotate::recover_interrupted_rotation(&paths, &new_key).unwrap_err();
    assert_eq!(err.code, "rotation_marker_tampered");
}
