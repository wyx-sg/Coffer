use super::*;

#[test]
fn public_key_fingerprint_matches_ssh_format() {
    let base = std::env::temp_dir().join(format!("axrel-ident-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let identity = ensure_identity(&AxrelPaths::new(base.clone())).unwrap();
    assert!(identity.pubkey_openssh.starts_with("ssh-ed25519 "));
    let fp = ssh_pubkey_fingerprint(&identity.pubkey_openssh).unwrap();
    assert!(fp.starts_with("SHA256:"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn deterministic_signing_key_is_not_rewritten_and_seeds_are_separated() {
    let base = std::env::temp_dir().join(format!("axrel-ident-det-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    let first = ensure_identity(&paths).unwrap();
    let text = fs::read_to_string(&first.signing_key_path).unwrap();
    let second = ensure_identity(&paths).unwrap();
    assert_eq!(text, fs::read_to_string(&second.signing_key_path).unwrap());
    assert_ne!(first.signing_seed_bytes(), first.pairing_seed_bytes());
    assert_eq!(first.pubkey_openssh, second.pubkey_openssh);
    assert_eq!(first.pairing_pubkey_b64, second.pairing_pubkey_b64);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&first.signing_key_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn pairing_key_is_independent_of_plaintext_device_seed() {
    let base =
        std::env::temp_dir().join(format!("axrel-ident-pairing-indep-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    let first = ensure_identity(&paths).unwrap();
    let device_seed_raw = fs::read_to_string(paths.sync_dir().join("device.seed")).unwrap();
    let device_seed = crate::master_key::decode_hex_key(&device_seed_raw).unwrap();
    let legacy_derived = hkdf_sha256(&*device_seed, b"axrel/device-pairing-key/v1").unwrap();
    assert_ne!(
        first.pairing_seed_bytes(),
        legacy_derived.as_ref(),
        "pairing private key must NOT be derivable from plaintext device.seed"
    );
    // Replacing device.seed rotates only the SSH signing key, leaving the Keychain/local pairing key intact.
    fs::remove_file(paths.sync_dir().join("device.seed")).unwrap();
    let after = ensure_identity(&paths).unwrap();
    assert_ne!(first.pubkey_openssh, after.pubkey_openssh);
    assert_eq!(first.pairing_pubkey_b64, after.pairing_pubkey_b64);
    assert_eq!(first.pairing_seed_bytes(), after.pairing_seed_bytes());
    let _ = fs::remove_dir_all(&base);
}
