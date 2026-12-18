use super::*;

#[test]
fn trusted_file_roundtrips_with_mode() {
    let base = std::env::temp_dir().join(format!("coffer-trust-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = CofferPaths::new(base.clone());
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
        std::env::temp_dir().join(format!("coffer-trust-allowed-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = CofferPaths::new(base.clone());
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
