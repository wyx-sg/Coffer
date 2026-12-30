//! Target-side writers and closure verification for v1 → v2 migration.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use axrel_domain::{KeySet, NONCE_LEN, SecretRef, encrypt_secret_v2};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::migrate_v1_types::{
    MigrateError, MigrateOptions, MigrationCounts, MigrationReport, SecretMapping,
};
use crate::secret_store::SecretStore;
use crate::sqlite_backup::format_rfc3339;

fn now_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_report(
    opts: &MigrateOptions,
    source_abs: &Path,
    target_abs: &Path,
    mappings: Vec<SecretMapping>,
    counts: MigrationCounts,
    whitelist: Vec<String>,
    skipped: Vec<String>,
    started: Instant,
) -> MigrationReport {
    let old_to_new: BTreeMap<String, String> = mappings
        .iter()
        .map(|m| (m.old_ref.clone(), m.new_ref.clone()))
        .collect();
    let mut hasher = Sha256::new();
    for m in &mappings {
        hasher.update(m.old_ref.as_bytes());
        hasher.update(b"->");
        hasher.update(m.new_ref.as_bytes());
    }
    hasher.update(counts.secrets.to_string().as_bytes());
    let checksum = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    MigrationReport {
        dry_run: opts.dry_run,
        source: source_abs.display().to_string(),
        target: target_abs.display().to_string(),
        target_key_mode: opts.target_key_mode.clone(),
        migrated_at: format_rfc3339(now_epoch()),
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        secret_mappings: mappings.clone(),
        secrets: mappings,
        old_to_new,
        counts: counts.clone(),
        providers: counts.providers,
        mcp_servers: counts.mcp_servers,
        channels: counts.channels,
        channel_peers: counts.channel_peers,
        skills: counts.skills,
        knowledge_docs: counts.knowledge_docs,
        http_tools: counts.http_tools,
        active_threads_imported: counts.active_threads_imported,
        whitelist,
        skipped,
        checksum,
    }
}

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
    if opts.target_key_mode == "keychain"
        && opts.target_key_file.is_some()
        && !cfg!(debug_assertions)
    {
        return Err(MigrateError::Failed(
            "--target-key-file is forbidden with --target-key-mode keychain in release builds"
                .to_owned(),
        ));
    }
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
    match opts.target_key_mode.as_str() {
        "keychain" => {
            #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
            {
                if !cfg!(debug_assertions) {
                    let expected = crate::paths::AxrelPaths::default_for_build()
                        .home()
                        .to_path_buf();
                    let target_canon =
                        fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
                    let expected_canon = fs::canonicalize(&expected).unwrap_or(expected);
                    if target_canon != expected_canon {
                        return Err(MigrateError::Failed(
                            "keychain migration target must match the default Axrel home in release builds"
                                .to_owned(),
                        ));
                    }
                    match crate::platform_security::evaluate_hardware_presence(
                        "Authorize Axrel v1 migration to store vault master key in Keychain",
                    ) {
                        crate::platform_security::PresenceOutcome::Approved => {}
                        crate::platform_security::PresenceOutcome::Denied => {
                            return Err(MigrateError::Failed(
                                "human presence verification denied".to_owned(),
                            ));
                        }
                        crate::platform_security::PresenceOutcome::TimedOut => {
                            return Err(MigrateError::Failed(
                                "human presence verification timed out".to_owned(),
                            ));
                        }
                        crate::platform_security::PresenceOutcome::Unavailable(reason) => {
                            return Err(MigrateError::Failed(format!(
                                "human presence unavailable: {reason}"
                            )));
                        }
                    }
                }
                let existing = crate::macos_keychain::load_master_key_optional().map_err(|e| {
                    MigrateError::KeychainUnavailable(format!("keychain read failed: {e}"))
                })?;
                if existing.is_some() {
                    return Err(MigrateError::KeychainKeyExists);
                }
                let paths = crate::paths::AxrelPaths::new(target.to_path_buf());
                crate::master_key::store_master_key(&paths, &key, None)
                    .map_err(|e| MigrateError::Failed(format!("keychain store failed: {e}")))?;
                Ok(key)
            }
            #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
            {
                Err(MigrateError::KeychainUnavailable(
                    "keychain mode requires signed Axrel.app on macOS".to_owned(),
                ))
            }
        }
        "file" => {
            let key_path = local.join("master.key");
            write_private_new(
                &key_path,
                crate::master_key::encode_hex_key(&key).as_bytes(),
            )
            .map_err(|e| MigrateError::Failed(e.to_string()))?;
            Ok(key)
        }
        other => Err(MigrateError::Failed(format!(
            "unknown target_key_mode: {other}"
        ))),
    }
}

fn write_private_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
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
    write_private_new(&path, encoded.as_bytes()).map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrate_v1::prepare_target;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("axrel-mig-{name}-{}", std::process::id()))
    }

    #[test]
    fn keychain_exists_is_checked_before_forced_target_cleanup() {
        let target = temp_dir("ordering");
        let _ = fs::remove_dir_all(&target);
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("marker.txt"), "keep").unwrap();
        let err = prepare_target(&target, true, true).unwrap_err();
        assert!(matches!(err, MigrateError::KeychainKeyExists));
        assert!(target.join("marker.txt").exists());
        prepare_target(&target, true, false).unwrap();
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&target);
    }

    #[test]
    fn unknown_target_key_mode_is_rejected_without_plaintext_master_key() {
        let base = temp_dir("unknown-mode");
        let _ = fs::remove_dir_all(&base);
        let opts = MigrateOptions {
            source: base.join("src"),
            target: base.clone(),
            source_key_file: None,
            target_key_mode: "bogus".to_owned(),
            import_active_threads: false,
            dry_run: false,
            force_empty_target: false,
            target_key_file: None,
            allow_keychain: false,
        };
        let err = write_master_key(&base, &opts).unwrap_err();
        assert!(matches!(err, MigrateError::Failed(_)));
        assert!(!base.join("local/master.key").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
