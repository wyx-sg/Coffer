use super::*;

#[test]
fn backup_roundtrips_preview_and_rejects_bad_passphrase_or_tamper() {
    let key = b"0123456789abcdef0123456789abcdef";
    let params = Argon2Params::lightweight_for_tests();
    let encoded = create_backup(key, "correct-horse", &params).unwrap();
    let preview = preview_backup(&encoded).unwrap();
    assert_eq!(preview.file_fingerprint, master_key_fingerprint(key));
    assert!(preview.protected);

    let recovered = decrypt_backup(&encoded, "correct-horse").unwrap();
    assert_eq!(recovered.as_slice(), key.as_slice());

    assert!(matches!(
        decrypt_backup(&encoded, "wrong-horse"),
        Err(BackupError::DecryptFailed)
    ));

    let mut value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    value["fingerprint"] = serde_json::Value::String("000000000000".to_owned());
    assert!(decrypt_backup(&value.to_string(), "correct-horse").is_err());
}

#[test]
fn rejects_weak_passphrase_and_oversized_kdf() {
    let key = [7u8; 32];
    assert!(matches!(
        create_backup(&key, "short", &Argon2Params::lightweight_for_tests()),
        Err(BackupError::WeakPassphrase)
    ));
    let params = Argon2Params {
        m_cost_kib: MAX_M_COST_KIB + 1,
        t_cost: 1,
        p_cost: 1,
    };
    assert!(create_backup(&key, "long-enough-pass", &params).is_err());
    assert!(
        Argon2Params::production()
            .validate_production_floor()
            .is_ok()
    );
    assert!(
        Argon2Params::lightweight_for_tests()
            .validate_production_floor()
            .is_err()
    );
}

#[test]
fn rejects_tampered_kdf_params_and_preserves_legacy_aad_compat() {
    let key = b"abcdef0123456789abcdef0123456789";
    let params = Argon2Params::lightweight_for_tests();
    let encoded = create_backup(key, "correct-horse", &params).unwrap();
    let mut tampered: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    tampered["kdf"]["t_cost"] = serde_json::json!(2);
    assert!(decrypt_backup(&tampered.to_string(), "correct-horse").is_err());

    let mut bad_salt: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    bad_salt["kdf"]["salt_b64"] = serde_json::json!(STANDARD.encode([1u8; 8]));
    assert!(decrypt_backup(&bad_salt.to_string(), "correct-horse").is_err());

    let salt = [9u8; SALT_LEN];
    let nonce = [4u8; NONCE_LEN];
    let fp = master_key_fingerprint(key);
    let derived = derive_key("correct-horse", &salt, &params).unwrap();
    let cipher = XChaCha20Poly1305::new(&Key::from(*derived));
    let ct = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: key,
                aad: &aad_for(&fp),
            },
        )
        .unwrap();
    let legacy_env = BackupEnvelope {
        coffer_master_key_backup: BACKUP_VERSION,
        fingerprint: fp,
        kdf: KdfSpec {
            name: "argon2id".to_owned(),
            salt_b64: STANDARD.encode(salt),
            m_cost_kib: params.m_cost_kib,
            t_cost: params.t_cost,
            p_cost: params.p_cost,
        },
        cipher: "xchacha20-poly1305".to_owned(),
        nonce_b64: STANDARD.encode(nonce),
        ciphertext_b64: STANDARD.encode(ct),
    };
    let legacy_json = serde_json::to_string(&legacy_env).unwrap();
    let recovered = decrypt_backup(&legacy_json, "correct-horse").unwrap();
    assert_eq!(recovered.as_slice(), key.as_slice());
}
