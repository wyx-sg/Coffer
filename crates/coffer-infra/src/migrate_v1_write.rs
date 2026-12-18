//! Target-side writers and closure verification for v1 → v2 migration.

use std::fs;
use std::path::Path;

use coffer_domain::{KeySet, NONCE_LEN, SecretRef, encrypt_secret_v2};
use rand::RngCore;
use zeroize::Zeroizing;

use crate::migrate_v1_types::{MigrateError, MigrateOptions};
use crate::secret_store::SecretStore;

pub fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

pub fn write_master_key(
    target: &Path,
    opts: &MigrateOptions,
) -> Result<Zeroizing<[u8; 32]>, MigrateError> {
    let key = if let Some(path) = opts.target_key_file.as_ref() {
        let raw = fs::read_to_string(path)
            .map_err(|e| MigrateError::InvalidSourceKey(format!("read target key file: {e}")))?;
        crate::master_key::decode_hex_key(&raw)
            .map_err(|e| MigrateError::InvalidSourceKey(e.to_string()))?
    } else {
        let mut key = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(key.as_mut_slice());
        key
    };
    let local = target.join("local");
    fs::create_dir_all(&local).map_err(|e| MigrateError::Failed(e.to_string()))?;
    set_mode(&local, 0o700);
    if opts.target_key_mode == "keychain" {
        #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
        {
            let existing = crate::macos_keychain::load_master_key_optional().map_err(|e| {
                MigrateError::KeychainUnavailable(format!("keychain read failed: {e}"))
            })?;
            if existing.is_some() {
                return Err(MigrateError::KeychainKeyExists);
            }
            let paths = crate::paths::CofferPaths::new(target.to_path_buf());
            crate::master_key::store_master_key(&paths, &key, None)
                .map_err(|e| MigrateError::Failed(format!("keychain store failed: {e}")))?;
            return Ok(key);
        }
        #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
        {
            return Err(MigrateError::KeychainUnavailable(
                "keychain mode requires signed Coffer.app on macOS".to_owned(),
            ));
        }
    }
    let key_path = local.join("master.key");
    fs::write(&key_path, crate::master_key::encode_hex_key(&key))
        .map_err(|e| MigrateError::Failed(e.to_string()))?;
    set_mode(&key_path, 0o600);
    Ok(key)
}

pub fn write_secret(
    keys: &KeySet,
    secrets_dir: &Path,
    name: &str,
    value: &[u8],
) -> Result<(), String> {
    let secret_ref = SecretRef::from_name(name).map_err(|e| e.to_string())?;
    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let frame = encrypt_secret_v2(keys, &secret_ref, &nonce, value).map_err(|e| e.to_string())?;
    let encoded = format!(
        "{}\n",
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, &frame)
    );
    fs::create_dir_all(secrets_dir).map_err(|e| e.to_string())?;
    let path = secrets_dir.join(format!("{name}.enc"));
    fs::write(&path, encoded).map_err(|e| e.to_string())?;
    set_mode(&path, 0o600);
    Ok(())
}

pub fn verify_references(
    target: &Path,
    secrets_dir: &Path,
    key: &[u8; 32],
) -> Result<(), MigrateError> {
    let store = SecretStore::new(secrets_dir.to_path_buf(), key)
        .map_err(|e| MigrateError::Failed(e.to_string()))?;
    for name in store
        .list()
        .map_err(|e| MigrateError::Failed(e.to_string()))?
    {
        let bare = name.strip_prefix(SecretRef::SCHEME).unwrap_or(&name);
        store
            .get(bare)
            .map_err(|e| MigrateError::Failed(format!("target secret unreadable {name}: {e}")))?;
    }
    let mut files = vec![
        target.join("vault/providers.toml"),
        target.join("vault/mcp.toml"),
        target.join("local/channels.toml"),
    ];
    if let Ok(entries) = fs::read_dir(target.join("vault/http-tools")) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                files.push(entry.path());
            }
        }
    }
    for file in files {
        let Ok(content) = fs::read_to_string(&file) else {
            continue;
        };
        let mut rest = content.as_str();
        while let Some(idx) = rest.find(SecretRef::SCHEME) {
            let after = rest.get(idx + SecretRef::SCHEME.len()..).unwrap_or("");
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
                .unwrap_or(after.len());
            let name = after.get(..end).unwrap_or("");
            if SecretRef::from_name(name).is_err() {
                return Err(MigrateError::Failed(format!(
                    "unresolved secret reference in {}: secret://{name}",
                    file.display()
                )));
            }
            store.get(name).map_err(|e| {
                MigrateError::Failed(format!(
                    "unresolved secret reference in {}: secret://{name} ({e})",
                    file.display()
                ))
            })?;
            rest = after.get(end..).unwrap_or("");
        }
    }
    Ok(())
}

pub fn count_skill_dirs(skills_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(skills_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().join("SKILL.md").is_file())
        .count()
}

pub fn count_files(dir: &Path, extension: &str) -> usize {
    let mut total = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += count_files(&path, extension);
        } else if path.extension().and_then(|s| s.to_str()) == Some(extension) {
            total += 1;
        }
    }
    total
}

pub fn count_json_files(dir: &Path) -> usize {
    count_files(dir, "json")
}
