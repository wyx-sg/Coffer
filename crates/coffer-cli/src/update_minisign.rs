//! Strict minisign parsing and manifest-signature checks for `coffer update check`.
//!
//! The CLI only checks the manifest metadata (not the downloaded archive), so it
//! verifies the minisign structure, key id, the Ed25519 global signature over the
//! trusted comment, and the exact `version:<version>` token recorded there.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};

const MINISIGN_KEY_LEN: usize = 42;
const MINISIGN_SIG_LEN: usize = 74;
const GLOBAL_SIG_LEN: usize = 64;
const TRUSTED_COMMENT_PREFIX: &str = "trusted comment: ";
const UNTRUSTED_COMMENT_PREFIX: &str = "untrusted comment: ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSignature {
    key_id: [u8; 8],
    signature: [u8; 64],
    trusted_comment: String,
    global_signature: [u8; 64],
}

fn decode_base64(raw: &str, label: &str) -> Result<Vec<u8>, String> {
    STANDARD
        .decode(raw.trim())
        .map_err(|_| format!("{label} is not valid base64"))
}

pub fn parse_signature(signature_b64: &str) -> Result<ParsedSignature, String> {
    let decoded = decode_base64(signature_b64, "updater signature")?;
    let text = String::from_utf8(decoded)
        .map_err(|_| "updater signature is not valid UTF-8".to_owned())?;
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != 4 {
        return Err("updater signature must contain 4 minisign lines".to_owned());
    }
    let untrusted = lines
        .first()
        .copied()
        .ok_or_else(|| "updater signature has no untrusted comment".to_owned())?;
    if !untrusted.starts_with(UNTRUSTED_COMMENT_PREFIX) {
        return Err("updater signature untrusted comment is malformed".to_owned());
    }
    let payload_b64 = lines
        .get(1)
        .copied()
        .ok_or_else(|| "updater signature payload is missing".to_owned())?;
    let payload = decode_base64(payload_b64, "updater signature payload")?;
    if payload.len() != MINISIGN_SIG_LEN {
        return Err("updater signature payload must be 74 bytes".to_owned());
    }
    let (algorithm, rest) = payload
        .split_first_chunk::<2>()
        .ok_or_else(|| "updater signature algorithm is missing".to_owned())?;
    if !matches!(*algorithm, [0x45, 0x64] | [0x45, 0x44]) {
        return Err("updater signature algorithm is unsupported".to_owned());
    }
    let (key_id, signature) = rest
        .split_first_chunk::<8>()
        .ok_or_else(|| "updater signature key id is missing".to_owned())?;
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| "updater signature payload must be 74 bytes".to_owned())?;
    let trusted_line = lines
        .get(2)
        .copied()
        .ok_or_else(|| "updater signature trusted comment is missing".to_owned())?;
    let trusted_comment = trusted_line
        .strip_prefix(TRUSTED_COMMENT_PREFIX)
        .ok_or_else(|| "updater signature trusted comment is malformed".to_owned())?
        .to_owned();
    let global_b64 = lines
        .get(3)
        .copied()
        .ok_or_else(|| "updater signature global signature is missing".to_owned())?;
    let global_raw = decode_base64(global_b64, "updater signature global signature")?;
    if global_raw.len() != GLOBAL_SIG_LEN {
        return Err("updater signature global signature must be 64 bytes".to_owned());
    }
    let global_signature: [u8; GLOBAL_SIG_LEN] = global_raw
        .try_into()
        .map_err(|_| "updater signature global signature must be 64 bytes".to_owned())?;
    Ok(ParsedSignature {
        key_id: *key_id,
        signature,
        trusted_comment,
        global_signature,
    })
}

fn decode_public_key(pubkey_b64: &str) -> Result<([u8; 8], [u8; 32]), String> {
    let decoded = decode_base64(pubkey_b64, "updater public key")?;
    let raw = if decoded.len() == MINISIGN_KEY_LEN {
        decoded
    } else {
        let text = String::from_utf8(decoded)
            .map_err(|_| "updater public key is not valid UTF-8".to_owned())?;
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with(UNTRUSTED_COMMENT_PREFIX))
            .ok_or_else(|| "updater public key has no key line".to_owned())?;
        decode_base64(line, "updater public key")?
    };
    if raw.len() != MINISIGN_KEY_LEN {
        return Err("updater public key must be 42 bytes".to_owned());
    }
    let (algorithm, rest) = raw
        .split_first_chunk::<2>()
        .ok_or_else(|| "updater public key algorithm is missing".to_owned())?;
    if !matches!(*algorithm, [0x45, 0x64] | [0x45, 0x44]) {
        return Err("updater public key algorithm is unsupported".to_owned());
    }
    let (key_id, key) = rest
        .split_first_chunk::<8>()
        .ok_or_else(|| "updater public key id is missing".to_owned())?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "updater public key must be 42 bytes".to_owned())?;
    Ok((*key_id, key))
}

/// Read the exact `version:<value>` field from a trusted comment body.
pub fn trusted_comment_version(trusted_comment: &str) -> Option<&str> {
    let mut found = None;
    for field in trusted_comment.split('\t') {
        if let Some(value) = field.strip_prefix("version:") {
            if found.is_some() {
                return None;
            }
            found = Some(value);
        }
    }
    found
}

/// Validate the manifest signature structure, key id, Ed25519 global signature
/// over the trusted comment, and exact version token.
pub fn verify_manifest_signature(
    manifest_version: &str,
    signature_b64: &str,
    pubkey_b64: &str,
) -> Result<(), String> {
    let parsed = parse_signature(signature_b64)?;
    let (key_id, key_bytes) = decode_public_key(pubkey_b64)?;
    if key_id != parsed.key_id {
        return Err("updater signature key id does not match public key".to_owned());
    }
    let verifying_key = VerifyingKey::from_bytes(&key_bytes)
        .map_err(|_| "updater ed25519 public key is invalid".to_owned())?;
    let signature = Signature::from_bytes(&parsed.global_signature);
    let mut message = Vec::with_capacity(parsed.signature.len() + parsed.trusted_comment.len());
    message.extend_from_slice(&parsed.signature);
    message.extend_from_slice(parsed.trusted_comment.as_bytes());
    verifying_key
        .verify(&message, &signature)
        .map_err(|_| "updater minisign global signature is invalid".to_owned())?;
    match trusted_comment_version(&parsed.trusted_comment) {
        Some(signed_version) if signed_version == manifest_version => Ok(()),
        Some(signed_version) => Err(format!(
            "updater signature version {signed_version:?} does not match manifest version {manifest_version:?}"
        )),
        None => Err("updater signature trusted comment has no exact version token".to_owned()),
    }
}

#[cfg(test)]
pub(crate) fn test_material(trusted_version: &str) -> (String, String) {
    test_material_with_untrusted(
        trusted_version,
        &format!("signature for version {trusted_version}"),
    )
}

#[cfg(test)]
pub(crate) fn test_material_with_untrusted(
    trusted_version: &str,
    untrusted_comment: &str,
) -> (String, String) {
    use ed25519_dalek::{Signer, SigningKey};

    let signing = SigningKey::from_bytes(&[9u8; 32]);
    let verifying = signing.verifying_key();
    let key_id: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    let mut raw_key = Vec::with_capacity(MINISIGN_KEY_LEN);
    raw_key.extend_from_slice(b"Ed");
    raw_key.extend_from_slice(&key_id);
    raw_key.extend_from_slice(verifying.as_bytes());
    let pubkey_text = format!(
        "untrusted comment: minisign public key\n{}\n",
        STANDARD.encode(&raw_key)
    );
    let pubkey_b64 = STANDARD.encode(pubkey_text.as_bytes());

    let archive_sig = [0x2au8; 64];
    let mut payload = Vec::with_capacity(MINISIGN_SIG_LEN);
    payload.extend_from_slice(b"Ed");
    payload.extend_from_slice(&key_id);
    payload.extend_from_slice(&archive_sig);
    let trusted_comment = format!("timestamp:1\tfile:app.tar.gz\tversion:{trusted_version}");
    let mut global_message = Vec::with_capacity(archive_sig.len() + trusted_comment.len());
    global_message.extend_from_slice(&archive_sig);
    global_message.extend_from_slice(trusted_comment.as_bytes());
    let global_sig = signing.sign(&global_message).to_bytes();
    let sig_text = format!(
        "untrusted comment: {untrusted_comment}\n{}\n{TRUSTED_COMMENT_PREFIX}{trusted_comment}\n{}\n",
        STANDARD.encode(payload),
        STANDARD.encode(global_sig)
    );
    let sig_b64 = STANDARD.encode(sig_text.as_bytes());
    (pubkey_b64, sig_b64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_exact_version_signature() {
        let (pubkey, sig) = test_material("1.0.0-alpha.2");
        assert!(verify_manifest_signature("1.0.0-alpha.2", &sig, &pubkey).is_ok());
    }

    #[test]
    fn rejects_prefix_version_and_untrusted_comment_spoof() {
        let (pubkey, sig) = test_material("1.0.0");
        assert!(verify_manifest_signature("1.0.0-alpha.1", &sig, &pubkey).is_err());
        let (pubkey, spoofed) = test_material_with_untrusted("1.0.0", "version:1.0.0-alpha.1");
        assert!(verify_manifest_signature("1.0.0-alpha.1", &spoofed, &pubkey).is_err());
    }

    #[test]
    fn rejects_tampered_global_signature_and_wrong_key_id() {
        let (pubkey, sig) = test_material("1.0.0");
        let decoded = STANDARD.decode(&sig).unwrap();
        let text = String::from_utf8(decoded).unwrap();
        let tampered = text.replace("trusted comment: ", "trusted comment: tampered ");
        let tampered_b64 = STANDARD.encode(tampered.as_bytes());
        assert!(verify_manifest_signature("1.0.0", &tampered_b64, &pubkey).is_err());
        let key_text = format!("untrusted comment: key\n{}\n", STANDARD.encode([0u8; 42]));
        let wrong_pubkey = STANDARD.encode(key_text.as_bytes());
        assert!(verify_manifest_signature("1.0.0", &sig, &wrong_pubkey).is_err());
    }
}
