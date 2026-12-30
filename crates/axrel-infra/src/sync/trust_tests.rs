use super::*;

#[test]
fn trusted_file_roundtrips_with_mode() {
    let base = std::env::temp_dir().join(format!("axrel-trust-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    let pubkey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    trust_machine(&paths, "m_test", pubkey).unwrap();
    assert_eq!(
        load_machines(&paths).get("m_test").map(String::as_str),
        Some(pubkey)
    );
    untrust_machine(&paths, "m_test").unwrap();
    assert!(load_machines(&paths).is_empty());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn allowed_signers_only_includes_trusted_keys() {
    let base =
        std::env::temp_dir().join(format!("axrel-trust-allowed-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    let trusted_key =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    let mut trusted = BTreeMap::new();
    trusted.insert("m_self".to_owned(), trusted_key.to_owned());
    let allowed = write_allowed_signers(&paths, &trusted).unwrap();
    let content = fs::read_to_string(&allowed).unwrap();
    assert!(
        content.contains("AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl")
    );
    assert_eq!(content.lines().count(), 1);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn tampered_trusted_toml_or_deleted_mac_fails_closed_when_master_key_exists() {
    let base = std::env::temp_dir().join(format!("axrel-trust-tamper-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    fs::create_dir_all(paths.local_dir()).unwrap();
    let key_hex = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
    fs::write(paths.local_dir().join("master.key"), key_hex).unwrap();

    let pubkey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    trust_machine(&paths, "m_legit", pubkey).unwrap();
    assert!(sync_trusted_mac_path(&paths).exists());
    assert_eq!(
        load_machines_verified(&paths)
            .unwrap()
            .get("m_legit")
            .map(String::as_str),
        Some(pubkey)
    );

    // Same-UID tampering of trusted.toml must fail closed.
    let mut tampered = fs::read_to_string(paths.sync_trusted_path()).unwrap();
    tampered.push_str(&format!("\nm_evil = \"{pubkey}\"\n"));
    fs::write(paths.sync_trusted_path(), tampered).unwrap();
    let err = load_machines_verified(&paths).expect_err("tampered trusted.toml must fail closed");
    assert_eq!(err.code, "sync_trust_tampered");
    assert!(load_machines(&paths).is_empty());

    // Restoring valid content and deleting trusted.mac must also fail closed.
    let _ = fs::remove_file(paths.sync_trusted_path());
    let _ = fs::remove_file(sync_trusted_mac_path(&paths));
    trust_machine(&paths, "m_legit", pubkey).unwrap();
    fs::remove_file(sync_trusted_mac_path(&paths)).unwrap();
    let err2 = load_machines_verified(&paths).expect_err("deleted trusted.mac must fail closed");
    assert_eq!(err2.code, "sync_trust_tampered");

    // Deleting trusted.toml while trusted.mac remains must also fail closed.
    let _ = fs::remove_file(paths.sync_trusted_path());
    let _ = fs::remove_file(sync_trusted_mac_path(&paths));
    trust_machine(&paths, "m_legit", pubkey).unwrap();
    record_retired_fingerprint(&paths, "aabbccddeeff").unwrap();
    assert!(is_fingerprint_retired(&paths, "aabbccddeeff").unwrap());
    fs::remove_file(paths.sync_trusted_path()).unwrap();
    let err3 = load_machines_verified(&paths).expect_err("deleted trusted.toml must fail closed");
    assert_eq!(err3.code, "sync_trust_tampered");

    let _ = fs::remove_dir_all(&base);
}
