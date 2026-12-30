//! Read-only v1 `~/.axrel` → v2 target migration orchestrator.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use axrel_app::migration::{
    MigrationNote, MigrationTargetError, assign_secret_names, validate_migration_targets,
};
use axrel_domain::{KeySet, SecretRef};

use crate::migrate_v1_channels::{convert_channels, copy_http_tools};
use crate::migrate_v1_copy::{copy_tree_clean, copy_tree_exact, copy_whitelist};
use crate::migrate_v1_fernet::FernetKey;
use crate::migrate_v1_inputs::{absolute_lexical, decrypt_all_secrets, load_notes};
use crate::migrate_v1_provider_mcp::{convert_mcp, convert_providers};
use crate::migrate_v1_reach::read_reach;
use crate::migrate_v1_runsdb::init_and_import;
pub use crate::migrate_v1_types::{MigrateError, MigrateOptions};
use crate::migrate_v1_types::{MigrationCounts, MigrationReport, SecretMapping};
use crate::migrate_v1_write::{
    build_report, count_files, count_json_files, count_skill_dirs, set_mode, verify_references,
    write_master_key, write_secret,
};

const WHITELIST: &[&str] = &[
    "instructions",
    "adapters",
    "shared",
    "tools",
    "evals",
    "backup",
    ".gitignore",
];

const SKIP_CANDIDATES: &[&str] = &[
    "vault/memory",
    "vault/machines",
    "vault/manifest.json",
    "vault/state",
    "vault/resources/skill",
    "vault/resources/knowledge",
    "local/secret/proxy-token",
    "local/secret-boundary",
    "local/resources/scheduled_task",
    "local/sync",
    "local/curation.json",
    "local/engine.json",
    "local/knowledge-originals",
    "derived",
    "content",
    "upstream-pids",
    "tmp",
    "daemon-config.json",
];

fn source_vault(source: &Path) -> PathBuf {
    source.join("vault")
}

fn dry_run_counts(source_abs: &Path, secret_count: usize) -> MigrationCounts {
    MigrationCounts {
        secrets: secret_count,
        providers: count_json_files(&source_abs.join("vault/resources/provider")),
        mcp_servers: count_json_files(&source_abs.join("vault/resources/mcp_server")),
        channels: count_json_files(&source_abs.join("local/resources/channel")),
        channel_peers: 0,
        skills: count_skill_dirs(&source_abs.join("vault/skills")),
        knowledge_docs: count_files(&source_abs.join("vault/knowledge"), "md"),
        http_tools: count_files(&source_abs.join("vault/http-tools"), "toml"),
        active_threads_imported: 0,
    }
}

fn validate_targets(
    opts: &MigrateOptions,
    source_abs: &Path,
    target_abs: &Path,
) -> Result<(), MigrateError> {
    let home = crate::reconciler::user_home_dir();
    let non_empty = target_abs.exists()
        && fs::read_dir(target_abs)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
    validate_migration_targets(
        source_abs,
        target_abs,
        &home,
        non_empty,
        opts.force_empty_target,
    )
    .map_err(|err| match err {
        MigrationTargetError::UnsafeTarget(path) => MigrateError::UnsafeTarget(path),
        MigrationTargetError::TargetOverlapsSource(target, source) => {
            MigrateError::TargetOverlapsSource(target, source)
        }
        MigrationTargetError::TargetNotEmpty(path) => MigrateError::TargetNotEmpty(path),
    })
}

fn load_source_key(opts: &MigrateOptions, source_abs: &Path) -> Result<FernetKey, MigrateError> {
    let source_key_path = opts
        .source_key_file
        .clone()
        .unwrap_or_else(|| source_abs.join("master.key"));
    if !source_key_path.is_file() {
        return Err(MigrateError::MissingSourceKey);
    }
    let raw = fs::read_to_string(&source_key_path)
        .map_err(|e| MigrateError::InvalidSourceKey(e.to_string()))?;
    FernetKey::from_base64(&raw).map_err(MigrateError::InvalidSourceKey)
}

fn plan_mappings(
    decrypted: &[(String, zeroize::Zeroizing<String>)],
    notes: &BTreeMap<String, MigrationNote>,
) -> (Vec<SecretMapping>, BTreeMap<String, String>) {
    let old_refs: Vec<String> = decrypted.iter().map(|(r, _)| r.clone()).collect();
    let map = assign_secret_names(&old_refs, notes);
    let mappings: Vec<SecretMapping> = decrypted
        .iter()
        .map(|(old_ref, _)| {
            let new_name = map.get(old_ref).cloned().unwrap_or_default();
            let note = notes.get(old_ref);
            SecretMapping {
                old_ref: old_ref.clone(),
                new_ref: format!("{}{new_name}", SecretRef::SCHEME),
                label: note.map(|n| n.label.clone()).unwrap_or_default(),
                description: note.map(|n| n.description.clone()).unwrap_or_default(),
            }
        })
        .collect();
    (mappings, map)
}

fn keychain_has_master_key(opts: &MigrateOptions) -> Result<bool, MigrateError> {
    if opts.target_key_mode != "keychain" {
        return Ok(false);
    }
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        crate::macos_keychain::load_master_key_optional()
            .map(|key| key.is_some())
            .map_err(|e| MigrateError::KeychainUnavailable(format!("keychain read failed: {e}")))
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        Err(MigrateError::KeychainUnavailable(
            "keychain mode requires signed Axrel.app on macOS".to_owned(),
        ))
    }
}

pub(crate) fn prepare_target(
    target_abs: &Path,
    force_empty_target: bool,
    keychain_present: bool,
) -> Result<(), MigrateError> {
    if keychain_present {
        return Err(MigrateError::KeychainKeyExists);
    }
    if target_abs.exists() && force_empty_target {
        fs::remove_dir_all(target_abs).map_err(|e| MigrateError::Failed(e.to_string()))?;
    }
    Ok(())
}

fn execute_migration(
    opts: &MigrateOptions,
    source_abs: &Path,
    target_abs: &Path,
    decrypted: &[(String, zeroize::Zeroizing<String>)],
    map: &BTreeMap<String, String>,
    mut skipped: Vec<String>,
) -> Result<(MigrationCounts, Vec<String>, Vec<String>), MigrateError> {
    let keychain_present = keychain_has_master_key(opts)?;
    prepare_target(target_abs, opts.force_empty_target, keychain_present)?;
    let target_vault = target_abs.join("vault");
    let target_local = target_abs.join("local");
    fs::create_dir_all(&target_vault).map_err(|e| MigrateError::Failed(e.to_string()))?;
    fs::create_dir_all(&target_local).map_err(|e| MigrateError::Failed(e.to_string()))?;
    set_mode(&target_local, 0o700);
    let master_key = write_master_key(target_abs, opts)?;
    let keys =
        KeySet::derive(master_key.as_slice()).map_err(|e| MigrateError::Failed(e.to_string()))?;
    let secrets_dir = target_vault.join("secrets");
    for (old_ref, value) in decrypted {
        let Some(name) = map.get(old_ref) else {
            continue;
        };
        write_secret(&keys, &secrets_dir, name, value.as_bytes()).map_err(MigrateError::Failed)?;
    }
    let reach = read_reach(source_abs);
    let (providers, skip_p) = convert_providers(source_abs, &target_vault, map, reach.as_ref())
        .map_err(MigrateError::Failed)?;
    let (mcp_servers, exported_http_tools, skip_m) =
        convert_mcp(source_abs, &target_vault, map, reach.as_ref())
            .map_err(MigrateError::Failed)?;
    let (channels, channel_peers) =
        convert_channels(source_abs, &target_local, map).map_err(MigrateError::Failed)?;
    let http_tools = copy_http_tools(&source_vault(source_abs), &target_vault, map)
        .map_err(MigrateError::Failed)?
        + exported_http_tools;
    skipped.extend(skip_p);
    skipped.extend(skip_m);
    let source_vault_root = source_vault(source_abs);
    let _ = copy_tree_clean(
        &source_vault_root.join("skills"),
        &target_vault.join("skills"),
        &source_vault_root,
    )
    .map_err(|e| MigrateError::Failed(e.to_string()))?;
    copy_tree_clean(
        &source_vault_root.join("knowledge"),
        &target_vault.join("knowledge"),
        &source_vault_root,
    )
    .map_err(|e| MigrateError::Failed(e.to_string()))?;
    let skills = count_skill_dirs(&target_vault.join("skills"));
    let _ = crate::kb_migrate::rewrite_legacy_verified_dir(&target_vault.join("knowledge"));
    let knowledge_docs = count_files(&target_vault.join("knowledge"), "md");
    let whitelist = copy_whitelist(&source_vault_root, &target_vault, WHITELIST)
        .map_err(|e| MigrateError::Failed(e.to_string()))?;
    let backup_dir = target_vault.join("backup");
    if let Ok(entries) = fs::read_dir(&backup_dir) {
        let dest_dir = target_local.join("backup");
        for entry in entries.flatten() {
            let src = entry.path();
            if src.is_file() && src.extension().and_then(|s| s.to_str()) == Some("sql") {
                fs::create_dir_all(&dest_dir).map_err(|e| MigrateError::Failed(e.to_string()))?;
                let file_name = entry.file_name();
                let dest = dest_dir.join(&file_name);
                fs::copy(&src, &dest).map_err(|e| MigrateError::Failed(e.to_string()))?;
                set_mode(&dest, 0o600);
                fs::remove_file(&src).map_err(|e| MigrateError::Failed(e.to_string()))?;
                skipped.push(format!("vault/backup/{}", file_name.to_string_lossy()));
            }
        }
    }
    let git_src = source_vault_root.join(".git");
    if git_src.is_dir() {
        copy_tree_exact(&git_src, &target_vault.join(".git"), &source_vault_root)
            .map_err(|e| MigrateError::Failed(e.to_string()))?;
    }
    let sdk_src = source_abs.join("vendor/seatalk_oapi_sdk");
    if sdk_src.is_dir() {
        copy_tree_clean(
            &sdk_src,
            &target_abs.join("vendor/seatalk_oapi_sdk"),
            source_abs,
        )
        .map_err(|e| MigrateError::Failed(e.to_string()))?;
    }
    let active_threads_imported = init_and_import(
        &source_abs.join("runs.db"),
        &target_abs.join("runs.db"),
        opts.import_active_threads,
    )
    .map_err(MigrateError::Failed)?;
    if !target_local.join("experiments.toml").exists() {
        let exp_path = target_local.join("experiments.toml");
        fs::write(&exp_path, "[flags]\n").map_err(|e| MigrateError::Failed(e.to_string()))?;
        set_mode(&exp_path, 0o600);
    }
    verify_references(target_abs, &secrets_dir, &master_key)?;
    let counts = MigrationCounts {
        secrets: decrypted.len(),
        providers,
        mcp_servers,
        channels,
        channel_peers,
        skills,
        knowledge_docs,
        http_tools,
        active_threads_imported,
    };
    Ok((counts, whitelist, skipped))
}

/// Execute (or dry-run) the v1 → v2 migration.
pub fn run_migration(opts: &MigrateOptions) -> Result<MigrationReport, MigrateError> {
    let started = Instant::now();
    if !opts.source.is_dir() {
        return Err(MigrateError::InvalidSource(format!(
            "source directory not found: {}",
            opts.source.display()
        )));
    }
    let source_abs =
        fs::canonicalize(&opts.source).map_err(|e| MigrateError::InvalidSource(e.to_string()))?;
    let target_abs = absolute_lexical(&opts.target);
    validate_targets(opts, &source_abs, &target_abs)?;
    if opts.target_key_mode == "keychain" && !opts.allow_keychain {
        return Err(MigrateError::KeychainUnavailable(
            "keychain mode must run from signed /Applications/Axrel.app/Contents/MacOS/Axrel"
                .to_owned(),
        ));
    }
    let fernet = load_source_key(opts, &source_abs)?;
    let decrypted = decrypt_all_secrets(&source_abs, &fernet)?;
    let notes = load_notes(&source_abs);
    let (mappings, map) = plan_mappings(&decrypted, &notes);
    let mut skipped: Vec<String> = SKIP_CANDIDATES
        .iter()
        .filter(|rel| source_abs.join(rel).exists())
        .map(|rel| (*rel).to_owned())
        .collect();
    if source_vault(&source_abs).join("backup/work.sql").is_file() {
        skipped.push("vault/backup/work.sql".to_owned());
    }
    let whitelist_present: Vec<String> = WHITELIST
        .iter()
        .filter(|rel| source_vault(&source_abs).join(rel).exists())
        .map(|rel| (*rel).to_owned())
        .collect();
    if opts.dry_run {
        let counts = dry_run_counts(&source_abs, decrypted.len());
        return Ok(build_report(
            opts,
            &source_abs,
            &target_abs,
            mappings,
            counts,
            whitelist_present,
            skipped,
            started,
        ));
    }
    let (counts, whitelist, mut final_skipped) =
        execute_migration(opts, &source_abs, &target_abs, &decrypted, &map, skipped)?;
    final_skipped.sort();
    final_skipped.dedup();
    let report = build_report(
        opts,
        &source_abs,
        &target_abs,
        mappings,
        counts,
        whitelist,
        final_skipped,
        started,
    );
    let meta: BTreeMap<String, crate::secret_meta::SecretMetaEntry> = report
        .secret_mappings
        .iter()
        .filter(|mapping| !mapping.label.is_empty() || !mapping.description.is_empty())
        .map(|mapping| {
            (
                mapping
                    .new_ref
                    .strip_prefix("secret://")
                    .unwrap_or(&mapping.new_ref)
                    .to_owned(),
                crate::secret_meta::SecretMetaEntry {
                    label: mapping.label.clone(),
                    description: mapping.description.clone(),
                },
            )
        })
        .collect();
    if !meta.is_empty() {
        let _ = crate::secret_meta::save_secret_meta(&target_abs.join("local"), &meta);
    }
    let report_path = target_abs.join("local/v1-migration-report.json");
    let encoded =
        serde_json::to_vec_pretty(&report).map_err(|e| MigrateError::Failed(e.to_string()))?;
    fs::write(&report_path, encoded).map_err(|e| MigrateError::Failed(e.to_string()))?;
    set_mode(&report_path, 0o600);
    Ok(report)
}

#[cfg(test)]
#[path = "migrate_v1_tests.rs"]
mod tests;
