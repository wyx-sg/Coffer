//! `global.md` controlled-block delivery to host instruction files.

use std::fs;
use std::path::Path;

use coffer_domain::global_block::{
    BlockStatus, GlobalDeliveryMode, global_block_status, inject_global_block, remove_global_block,
    render_global_block,
};
use coffer_ipc::GlobalMdStatus;

use crate::agent_config_io::{ConfigFileStore, Priors};
use crate::agent_manifest::HostManifest;
use crate::paths::CofferPaths;

pub const GLOBAL_MD_MAX_LINES: usize = 80;

pub fn read_global_md(paths: &CofferPaths) -> Option<String> {
    let path = paths.vault_dir().join("instructions").join("global.md");
    fs::read_to_string(path)
        .ok()
        .filter(|content| !content.trim().is_empty())
}

#[must_use]
pub fn global_md_status(paths: &CofferPaths) -> GlobalMdStatus {
    let path = paths.vault_dir().join("instructions").join("global.md");
    let exists = path.exists();
    let mtime = fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let content = fs::read_to_string(&path).unwrap_or_default();
    let line_count = content.lines().count();
    let too_long = line_count > GLOBAL_MD_MAX_LINES;
    GlobalMdStatus {
        path: path.display().to_string(),
        exists,
        line_count,
        too_long,
        warning: too_long.then(|| {
            format!(
                "global_md_too_long: global.md has {line_count} lines (recommended <= {GLOBAL_MD_MAX_LINES})"
            )
        }),
        mtime,
        hosts: Vec::new(),
    }
}

/// Compute the Claude Code reference line from the actual vault path relative to user home.
#[must_use]
pub fn reference_path_line(paths: &CofferPaths, user_home: &Path) -> String {
    let vault = paths.vault_dir();
    if let Ok(rel) = vault.strip_prefix(user_home) {
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        if !rel_text.is_empty() {
            return format!("@~/{rel_text}/instructions/global.md");
        }
    }
    if cfg!(debug_assertions) {
        "@~/.coffer-v2/vault/instructions/global.md".to_owned()
    } else {
        "@~/.coffer/vault/instructions/global.md".to_owned()
    }
}

#[must_use]
pub fn expected_global_block(
    paths: &CofferPaths,
    user_home: &Path,
    mode: GlobalDeliveryMode,
) -> Option<String> {
    match mode {
        GlobalDeliveryMode::Unsupported => None,
        GlobalDeliveryMode::Reference => Some(render_global_block(
            GlobalDeliveryMode::Reference,
            &reference_path_line(paths, user_home),
        )),
        GlobalDeliveryMode::InlineCopy => {
            let content = read_global_md(paths)?;
            Some(render_global_block(
                GlobalDeliveryMode::InlineCopy,
                &content,
            ))
        }
    }
}

#[must_use]
pub fn inspect_host_global(
    paths: &CofferPaths,
    user_home: &Path,
    host: &HostManifest,
) -> (String, Option<String>) {
    let Some(target) = host.global_instructions_path(user_home) else {
        return ("unsupported".to_owned(), None);
    };
    let path_text = target.display().to_string();
    if host.global_mode == GlobalDeliveryMode::Unsupported {
        return ("unsupported".to_owned(), Some(path_text));
    }
    let existing = fs::read_to_string(&target).ok();
    let Some(expected) = expected_global_block(paths, user_home, host.global_mode) else {
        let has_managed = existing.as_deref().is_some_and(|c| {
            c.contains(coffer_domain::global_block::GLOBAL_START)
                || c.contains(coffer_domain::global_block::GLOBAL_END)
        });
        let status = if has_managed { "outdated" } else { "synced" };
        return (status.to_owned(), Some(path_text));
    };
    let status = match global_block_status(&expected, existing.as_deref()) {
        BlockStatus::Synced => "synced",
        BlockStatus::Missing => "missing",
        BlockStatus::Outdated => "outdated",
        BlockStatus::Malformed => "malformed",
    };
    (status.to_owned(), Some(path_text))
}

#[derive(Debug, Clone)]
pub struct GlobalSyncOutcome {
    pub host_id: String,
    pub path: Option<String>,
    pub status: String,
    pub changed: bool,
    pub warning: Option<String>,
    pub hint: Option<String>,
}

pub fn sync_host_global(
    paths: &CofferPaths,
    user_home: &Path,
    host: &HostManifest,
    store: &ConfigFileStore,
    dry_run: bool,
) -> Result<GlobalSyncOutcome, String> {
    let Some(target) = host.global_instructions_path(user_home) else {
        return Ok(GlobalSyncOutcome {
            host_id: host.id.to_owned(),
            path: None,
            status: "unsupported".to_owned(),
            changed: false,
            warning: None,
            hint: None,
        });
    };
    let path_text = target.display().to_string();
    let snapshot = store.read(&target).map_err(|e| e.to_string())?;
    let existing = if snapshot.existed {
        Some(snapshot.content.as_str())
    } else {
        None
    };
    let Some(expected) = expected_global_block(paths, user_home, host.global_mode) else {
        if !snapshot.existed {
            return Ok(GlobalSyncOutcome {
                host_id: host.id.to_owned(),
                path: Some(path_text),
                status: "synced".to_owned(),
                changed: false,
                warning: None,
                hint: None,
            });
        }
        let (remaining, changed) = match remove_global_block(existing) {
            Ok((rem, changed)) => (rem, changed),
            Err(err) => {
                return Ok(GlobalSyncOutcome {
                    host_id: host.id.to_owned(),
                    path: Some(path_text),
                    status: "malformed".to_owned(),
                    changed: false,
                    warning: Some(err.to_string()),
                    hint: Some(
                        "Fix the damaged managed markers manually before syncing".to_owned(),
                    ),
                });
            }
        };
        if changed && !dry_run {
            let mut priors = Priors::default();
            match remaining {
                Some(content) => {
                    let _ = store.write_if_changed(&snapshot, &content, &mut priors);
                }
                None => {
                    let _ = store.delete_if_exists(&snapshot, &mut priors);
                }
            }
        }
        return Ok(GlobalSyncOutcome {
            host_id: host.id.to_owned(),
            path: Some(path_text),
            status: "removed".to_owned(),
            changed,
            warning: None,
            hint: None,
        });
    };
    match inject_global_block(existing, &expected) {
        Ok((content, changed)) => {
            if changed && !dry_run {
                let mut priors = Priors::default();
                store
                    .write_if_changed(&snapshot, &content, &mut priors)
                    .map_err(|e| e.to_string())?;
            }
            Ok(GlobalSyncOutcome {
                host_id: host.id.to_owned(),
                path: Some(path_text),
                status: "synced".to_owned(),
                changed,
                warning: None,
                hint: None,
            })
        }
        Err(err) => Ok(GlobalSyncOutcome {
            host_id: host.id.to_owned(),
            path: Some(path_text),
            status: "malformed".to_owned(),
            changed: false,
            warning: Some(err.to_string()),
            hint: Some("Managed global markers are damaged; refusing to overwrite".to_owned()),
        }),
    }
}

pub fn unsync_host_global(
    user_home: &Path,
    host: &HostManifest,
    store: &ConfigFileStore,
) -> Result<(Option<String>, bool), String> {
    let Some(target) = host.global_instructions_path(user_home) else {
        return Ok((None, false));
    };
    let snapshot = store.read(&target).map_err(|e| e.to_string())?;
    if !snapshot.existed {
        return Ok((None, false));
    }
    let (remaining, changed) = match remove_global_block(Some(snapshot.content.as_str())) {
        Ok(pair) => pair,
        Err(err) => return Err(err.to_string()),
    };
    if changed {
        let mut priors = Priors::default();
        match remaining {
            Some(content) => {
                store
                    .write_if_changed(&snapshot, &content, &mut priors)
                    .map_err(|e| e.to_string())?;
            }
            None => {
                store
                    .delete_if_exists(&snapshot, &mut priors)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok((Some(target.display().to_string()), changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_manifest::manifest_by_id;

    #[test]
    fn delivers_reference_and_inline_blocks_with_malformed_protection() {
        let base = std::env::temp_dir().join(format!("coffer-global-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let user_home = base.join("home");
        let paths = CofferPaths::new(user_home.join(".coffer-v2"));
        fs::create_dir_all(paths.vault_dir().join("instructions")).unwrap();
        fs::write(
            paths.vault_dir().join("instructions/global.md"),
            "line one\nline two\n",
        )
        .unwrap();
        fs::create_dir_all(user_home.join(".claude")).unwrap();
        fs::create_dir_all(user_home.join(".codex")).unwrap();
        let store = ConfigFileStore::new(paths.local_dir().join("config-backups"));
        let claude = manifest_by_id("claude").unwrap();
        let out = sync_host_global(&paths, &user_home, claude, &store, false).unwrap();
        assert_eq!(out.status, "synced");
        let claude_file = user_home.join(".claude/CLAUDE.md");
        let text = fs::read_to_string(&claude_file).unwrap();
        assert!(text.contains("@~/.coffer-v2/vault/instructions/global.md"));
        assert_eq!(inspect_host_global(&paths, &user_home, claude).0, "synced");
        // Second sync is idempotent.
        let again = sync_host_global(&paths, &user_home, claude, &store, false).unwrap();
        assert!(!again.changed);

        // Preserve user content around inline copy.
        let codex = HostManifest {
            id: "codex-test",
            display_name: "Codex test",
            root_rel: ".codex",
            shared_skills: true,
            skills_sub: "",
            legacy_skills_rel: &[],
            provider_path: crate::agent_manifest::ProviderPathKind::CodexConfig,
            mcp_kind: crate::agent_manifest::McpConfigKind::CodexToml,
            global_mode: GlobalDeliveryMode::InlineCopy,
            global_file: Some("AGENTS.md"),
        };
        let codex = &codex;
        let codex_file = user_home.join(".codex/AGENTS.md");
        fs::write(&codex_file, "my instructions\n").unwrap();
        sync_host_global(&paths, &user_home, codex, &store, false).unwrap();
        let codex_text = fs::read_to_string(&codex_file).unwrap();
        assert!(codex_text.starts_with("my instructions\n"));
        assert!(codex_text.contains("line two"));
        // Corrupt markers must refuse overwrite.
        let broken = "user\n<!-- coffer:global:start -->\nmissing end\n";
        fs::write(&codex_file, broken).unwrap();
        let out = sync_host_global(&paths, &user_home, codex, &store, false).unwrap();
        assert_eq!(out.status, "malformed");
        assert_eq!(fs::read_to_string(&codex_file).unwrap(), broken);
        let _ = fs::remove_dir_all(&base);
    }
}
