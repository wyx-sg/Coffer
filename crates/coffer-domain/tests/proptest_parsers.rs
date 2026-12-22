//! Property-based tests (`proptest`) for untrusted-input parsers and security primitives
//! in `coffer-domain`. Bounded to 64 cases per property to keep `make verify-fast` fast.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use coffer_domain::sync_toml_merge::{TomlMergeResult, merge_toml_config};
use coffer_domain::{
    KeySet, NONCE_LEN, SecretRef, SseUsageAccumulator, StreamMasker, decrypt_backup,
    decrypt_secret_v2, encrypt_secret_v2, mini_yaml, preview_backup, render_path_template,
};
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
    fn stream_masker_never_leaks_secret_across_arbitrary_chunk_splits(
        secret in "[A-Za-z0-9+/=_-]{8,32}",
        prefix in "[a-z0-9 ]{0,40}",
        suffix in "[a-z0-9 ]{0,40}",
        split_points in prop::collection::vec(0usize..120, 1..8),
    ) {
        let full = format!("{prefix}{secret}{suffix}");
        let bytes = full.as_bytes();
        let mut splits: Vec<usize> = split_points
            .into_iter()
            .map(|p| p % (bytes.len().max(1)))
            .collect();
        splits.sort_unstable();
        splits.dedup();

        let mut masker = StreamMasker::new(&[secret.as_bytes().to_vec()]);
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
        prop_assert!(!text.contains(&secret), "secret leaked in: {text}");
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
    fn sync_toml_merge_is_idempotent_and_safe_on_garbage(
        garbage_local in "\\PC{0,128}",
        garbage_remote in "\\PC{0,128}",
        server_name in "[a-z][a-z0-9_-]{1,12}",
    ) {
        // Arbitrary malformed TOML never panics and returns Invalid or Conflict safely.
        let _ = merge_toml_config("mcp.toml", None, &garbage_local, &garbage_remote);

        // Valid identical local & remote is always idempotent.
        let doc = format!(
            "[[server]]\nname = \"{server_name}\"\ntransport = \"stdio\"\ncommand = \"echo\"\n"
        );
        match merge_toml_config("mcp.toml", Some(&doc), &doc, &doc) {
            TomlMergeResult::Merged(merged) => {
                prop_assert!(merged.contains(&server_name));
            }
            other => prop_assert!(false, "expected Merged, got {other:?}"),
        }
    }
}
