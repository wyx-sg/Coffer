//! Property-based tests (`proptest`) for untrusted-input parsers and security primitives
//! in `axrel-domain`. Bounded to 64 cases per property to keep `make verify-fast` fast.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use axrel_domain::key_backup::{MIN_M_COST_KIB, MIN_T_COST};
use axrel_domain::sync_toml_merge::{TomlMergeResult, merge_toml_config};
use axrel_domain::{
    Argon2Params, Bm25Document, KeySet, NONCE_LEN, SecretRef, SseUsageAccumulator, StreamMasker,
    create_backup, decrypt_backup, decrypt_secret_v2, encrypt_secret_v2, mini_yaml, preview_backup,
    rank_bm25, render_path_template,
};
use base64::Engine as _;
use proptest::prelude::*;
use serde_json::json;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn crypto_roundtrip_and_single_bit_tamper_rejection(
        ikm in prop::collection::vec(any::<u8>(), 16..64),
        nonce_vec in prop::collection::vec(any::<u8>(), NONCE_LEN..=NONCE_LEN),
        payload in prop::collection::vec(any::<u8>(), 0..512),
        name in "[a-zA-Z0-9._-]{1,32}",
        flip_idx in any::<usize>(),
        flip_bit in 0u8..8,
    ) {
        let keys = KeySet::derive(&ikm).unwrap();
        let secret_ref = SecretRef::from_name(&name).unwrap();
        let mut nonce = [0u8; NONCE_LEN];
        nonce.copy_from_slice(&nonce_vec);
        let mut frame = encrypt_secret_v2(&keys, &secret_ref, &nonce, &payload).unwrap();
        let plain = decrypt_secret_v2(&keys, &secret_ref, &frame).unwrap();
        prop_assert_eq!(plain, payload);

        // Any single-bit flip anywhere in the authenticated frame MUST fail decryption.
        let idx = flip_idx % frame.len();
        frame[idx] ^= 1u8 << flip_bit;
        prop_assert!(decrypt_secret_v2(&keys, &secret_ref, &frame).is_err());
    }

    #[test]
    fn key_backup_arbitrary_input_never_panics(
        raw in "\\PC{0,256}",
        passphrase in "\\PC{0,32}",
    ) {
        let _ = preview_backup(&raw);
        let _ = decrypt_backup(&raw, &passphrase);
    }

    #[test]
    fn mini_yaml_arbitrary_input_never_panics(input in "\\PC{0,512}") {
        let _ = mini_yaml::parse_yaml(&input);
        let _ = mini_yaml::split_frontmatter(&input);
    }

    #[test]
    fn http_render_path_param_blocks_traversal_and_raw_slashes(param in "\\PC{0,128}") {
        let args = json!({ "id": param });
        if let Ok(rendered) = render_path_template("/items/{id}/detail", &args) {
            let segment = rendered
                .strip_prefix("/items/")
                .and_then(|s| s.strip_suffix("/detail"))
                .unwrap_or(&rendered);
            prop_assert!(!segment.contains('/'));
            prop_assert!(!segment.contains('\\'));
            prop_assert_ne!(segment, ".");
            prop_assert_ne!(segment, "..");
        }
    }

    #[test]
    fn stream_masker_never_leaks_secret_or_encoded_variants_across_chunk_splits(
        secret in "[A-Za-z0-9+/=_-]{8,24}",
        prefix in "[a-z0-9 ]{0,24}",
        suffix in "[a-z0-9 ]{0,24}",
        split_points in prop::collection::vec(0usize..240, 1..10),
    ) {
        let b64 = base64::engine::general_purpose::STANDARD.encode(secret.as_bytes());
        let json_secret = format!("a\"b\\{secret}");
        let json_escaped = json_secret.replace('\\', "\\\\").replace('"', "\\\"");
        let full = format!("{prefix}{secret} {b64} {json_escaped}{suffix}");
        let bytes = full.as_bytes();
        let mut splits: Vec<usize> = split_points
            .into_iter()
            .map(|p| p % (bytes.len().max(1)))
            .collect();
        splits.sort_unstable();
        splits.dedup();

        let mut masker = StreamMasker::new(&[secret.as_bytes().to_vec(), json_secret.as_bytes().to_vec()]);
        let mut out = Vec::new();
        let mut start = 0usize;
        for end in splits {
            if end > start {
                out.extend(masker.feed(&bytes[start..end]));
                start = end;
            }
        }
        out.extend(masker.feed(&bytes[start..]));
        out.extend(masker.flush());

        let text = String::from_utf8_lossy(&out);
        prop_assert!(!text.contains(&secret), "raw secret leaked in: {text}");
        prop_assert!(!text.contains(&b64), "base64 secret leaked in: {text}");
        prop_assert!(!text.contains(&json_escaped), "json-escaped secret leaked in: {text}");
    }

    #[test]
    fn bm25_index_is_deterministic_finite_and_bounded(
        docs in prop::collection::vec(("[a-z0-9_]{1,12}", "\\PC{1,64}"), 1..16),
        query in "\\PC{1,48}",
        limit in 1usize..12,
    ) {
        let bm_docs: Vec<Bm25Document> = docs
            .into_iter()
            .enumerate()
            .map(|(i, (id, text))| Bm25Document {
                id: format!("{id}_{i}"),
                text,
            })
            .collect();
        let a = rank_bm25(&bm_docs, &query, limit);
        let b = rank_bm25(&bm_docs, &query, limit);
        prop_assert_eq!(&a, &b);
        prop_assert!(a.len() <= limit);
        for hit in &a {
            prop_assert!(hit.score.is_finite() && hit.score >= 0.0);
        }
        for pair in a.windows(2) {
            prop_assert!(pair[0].score >= pair[1].score);
        }
    }

    #[test]
    fn sse_usage_accumulator_never_panics_on_arbitrary_chunked_bytes(
        chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..256), 1..12),
    ) {
        let mut acc = SseUsageAccumulator::default();
        for chunk in chunks {
            acc.push_chunk(&chunk);
        }
        acc.finish();
        prop_assert!(acc.usage.input_tokens >= 0);
        prop_assert!(acc.usage.output_tokens >= 0);
        prop_assert!(acc.usage.cache_read_tokens >= 0);
    }

    #[test]
    fn sync_toml_merge_preserves_disjoint_additions_and_is_safe_on_garbage(
        garbage_local in "\\PC{0,128}",
        garbage_remote in "\\PC{0,128}",
        base_srv in "[a-z][a-z0-9]{1,8}",
        local_srv in "[a-z][a-z0-9]{1,8}",
        remote_srv in "[a-z][a-z0-9]{1,8}",
    ) {
        // Arbitrary malformed TOML never panics and returns Invalid or Conflict safely.
        let _ = merge_toml_config("mcp.toml", None, &garbage_local, &garbage_remote);

        // Disjoint 3-way server additions preserve both sides as valid TOML.
        let b_name = format!("b_{base_srv}");
        let l_name = format!("l_{local_srv}");
        let r_name = format!("r_{remote_srv}");
        let entry = |name: &str| {
            format!("[[server]]\nname = \"{name}\"\ntransport = \"stdio\"\ncommand = \"echo\"\n")
        };
        let base_doc = entry(&b_name);
        let local_doc = format!("{base_doc}\n{}", entry(&l_name));
        let remote_doc = format!("{base_doc}\n{}", entry(&r_name));
        match merge_toml_config("mcp.toml", Some(&base_doc), &local_doc, &remote_doc) {
            TomlMergeResult::Merged(merged) => {
                prop_assert!(merged.contains(&b_name));
                prop_assert!(merged.contains(&l_name));
                prop_assert!(merged.contains(&r_name));
                prop_assert!(toml::from_str::<toml::Value>(&merged).is_ok());
            }
            other => prop_assert!(false, "expected Merged, got {other:?}"),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4))]

    #[test]
    fn cfk_v2_backup_roundtrip_and_tamper_rejection(
        master_key in prop::collection::vec(any::<u8>(), 32..=32),
        passphrase in "[A-Za-z0-9!@#%_-]{8,24}",
    ) {
        let mut key_arr = [0u8; 32];
        key_arr.copy_from_slice(&master_key);
        let params = Argon2Params {
            m_cost_kib: MIN_M_COST_KIB,
            t_cost: MIN_T_COST,
            p_cost: 1,
        };
        let envelope_json = create_backup(&key_arr, &passphrase, &params).unwrap();
        let preview = preview_backup(&envelope_json).unwrap();
        prop_assert!(preview.protected);
        let decrypted = decrypt_backup(&envelope_json, &passphrase).unwrap();
        prop_assert_eq!(decrypted.as_slice(), &key_arr);
        let wrong_pass = format!("{passphrase}x");
        prop_assert!(decrypt_backup(&envelope_json, &wrong_pass).is_err());

        // Tampering the fingerprint (AAD) must reject decryption.
        let mut val: serde_json::Value = serde_json::from_str(&envelope_json).unwrap();
        val["fingerprint"] = json!("0000000000000000");
        prop_assert!(decrypt_backup(&val.to_string(), &passphrase).is_err());
    }
}
