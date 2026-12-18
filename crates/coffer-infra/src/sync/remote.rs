//! Remote URL checks, start/stop syncing, pause/resume.

use std::fs;

use coffer_domain::sync_layout::{display_remote_url, validate_branch_name, validate_remote_url};
use coffer_ipc::{
    SyncOkResponse, SyncPauseRequest, SyncRemoteCheckResponse, SyncRemoteInfo,
    SyncSetRemoteResponse,
};

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::round_remote::classify_failure;
use crate::sync::state::{self, VaultMeta};
use crate::sync::{SyncError, git, round, round_settle::git_err};

fn failure_info(url: &str, err: &SyncError) -> SyncRemoteInfo {
    let auth = err.code == "sync_auth_failed";
    let offline = err.code == "sync_offline";
    SyncRemoteInfo {
        display_url: display_remote_url(url),
        reachable: Some(if offline { false } else { !auth }),
        auth_ok: Some(!auth),
        repo_kind: None,
        branch: None,
        vault_id: None,
        machines: None,
        detail: Some(err.message.clone()),
        error_code: Some(err.code.to_owned()),
        next_action: Some(err.next_action.clone()),
    }
}

pub(crate) fn choose_branch(heads: &[(String, String)]) -> Option<(String, String)> {
    for (refname, branch_name) in [("refs/heads/main", "main"), ("refs/heads/master", "master")] {
        if validate_branch_name(branch_name).is_err() {
            continue;
        }
        if let Some((sha, _)) = heads.iter().find(|(_, name)| name == refname) {
            return Some((branch_name.to_owned(), sha.clone()));
        }
    }
    for (sha, name) in heads {
        let candidate = name.strip_prefix("refs/heads/").unwrap_or(name);
        if validate_branch_name(candidate).is_ok() {
            return Some((candidate.to_owned(), sha.clone()));
        }
    }
    None
}

fn inspect_repo(paths: &CofferPaths, url: &str, branch: &str) -> Result<SyncRemoteInfo, SyncError> {
    let temp = std::env::temp_dir().join(format!(
        "coffer-sync-check-{}-{}",
        std::process::id(),
        state::random_id("t")
    ));
    fs::create_dir_all(&temp).map_err(|err| {
        SyncError::new(
            "sync_check_failed",
            err.to_string(),
            "Check temporary directory permissions",
        )
    })?;
    let result = (|| -> Result<SyncRemoteInfo, SyncError> {
        let init = git::run_args(&temp, &["init".to_owned(), "-q".to_owned()]).map_err(git_err)?;
        if !init.success {
            return Err(SyncError::new(
                "sync_check_failed",
                init.stderr,
                "Check git is installed",
            ));
        }
        let fetch = git::run_allow_fail(
            &temp,
            &["fetch", "--no-tags", "--depth=1", "--", url, branch],
        )?;
        if !fetch.success {
            let err = classify_failure(&format!("{}\n{}", fetch.stderr, fetch.stdout));
            return Err(err);
        }
        let Some(rev) = git::rev_parse(&temp, "FETCH_HEAD") else {
            return Err(SyncError::new(
                "sync_fetch_failed",
                "Could not resolve fetched remote commit",
                "Retry remote check",
            ));
        };
        let entries = git::ls_tree(&temp, &rev).map_err(git_err)?;
        let mut info = SyncRemoteInfo {
            display_url: display_remote_url(url),
            reachable: Some(true),
            auth_ok: Some(true),
            repo_kind: None,
            branch: Some(branch.to_owned()),
            vault_id: None,
            machines: None,
            detail: None,
            error_code: None,
            next_action: None,
        };
        let machines = entries
            .iter()
            .filter(|e| e.path.starts_with(".coffer/machines/") && e.path.ends_with(".toml"))
            .count();
        info.machines = Some(machines);
        if let Some(meta_entry) = entries.iter().find(|e| e.path == ".coffer/vault.toml") {
            let bytes = git::cat_blob(&temp, &meta_entry.sha).map_err(git_err)?;
            let meta: VaultMeta =
                toml::from_str(&String::from_utf8_lossy(&bytes)).map_err(|_| {
                    SyncError::new(
                        "remote_vault_meta_invalid",
                        "Remote .coffer/vault.toml is malformed",
                        "Inspect the remote vault repository",
                    )
                })?;
            info.vault_id = Some(meta.vault_id.clone());
            let local_meta = state::read_vault_meta(&paths.vault_dir());
            info.repo_kind = Some(match local_meta {
                Some(local) if local.vault_id == meta.vault_id => "same_vault".to_owned(),
                Some(_) => "other_vault".to_owned(),
                None => "coffer_vault".to_owned(),
            });
        } else if entries.iter().any(|e| e.path == "manifest.json") {
            info.repo_kind = Some("v1_repo".to_owned());
        } else {
            info.repo_kind = Some("not_coffer".to_owned());
        }
        Ok(info)
    })();
    let _ = fs::remove_dir_all(&temp);
    result
}

pub fn check_remote(paths: &CofferPaths, url: &str) -> Result<SyncRemoteCheckResponse, SyncError> {
    let trimmed = url.trim();
    validate_remote_url(trimmed).map_err(|msg| {
        SyncError::new(
            "invalid_remote_url",
            msg,
            "Use an SSH URL like git@github.com:me/coffer-vault.git or an HTTPS URL without credentials",
        )
    })?;
    let heads = match git::ls_remote_heads(trimmed) {
        Ok(heads) => heads,
        Err(err) => {
            let sync_err = classify_failure(&err.message());
            return Ok(SyncRemoteCheckResponse {
                ok: false,
                remote: failure_info(trimmed, &sync_err),
            });
        }
    };
    if heads.is_empty() {
        return Ok(SyncRemoteCheckResponse {
            ok: true,
            remote: SyncRemoteInfo {
                display_url: display_remote_url(trimmed),
                reachable: Some(true),
                auth_ok: Some(true),
                repo_kind: Some("empty".to_owned()),
                branch: Some("main".to_owned()),
                vault_id: None,
                machines: Some(0),
                detail: Some("Repository is empty".to_owned()),
                error_code: None,
                next_action: None,
            },
        });
    }
    let Some((branch, _sha)) = choose_branch(&heads) else {
        return Ok(SyncRemoteCheckResponse {
            ok: false,
            remote: failure_info(
                trimmed,
                &SyncError::new(
                    "sync_check_failed",
                    "No branches found",
                    "Try another repository",
                ),
            ),
        });
    };
    match inspect_repo(paths, trimmed, &branch) {
        Ok(info) => Ok(SyncRemoteCheckResponse {
            ok: true,
            remote: info,
        }),
        Err(err) => Ok(SyncRemoteCheckResponse {
            ok: false,
            remote: failure_info(trimmed, &err),
        }),
    }
}

pub(crate) fn ensure_origin_url(vault: &std::path::Path, url: &str) -> Result<(), SyncError> {
    let current = git::run_allow_fail(vault, &["remote", "get-url", "origin"]).map_err(git_err)?;
    let out = if current.success {
        if current.stdout.trim() == url {
            return Ok(());
        }
        git::run_allow_fail(vault, &["remote", "set-url", "origin", "--", url]).map_err(git_err)?
    } else {
        git::run_allow_fail(vault, &["remote", "add", "origin", "--", url]).map_err(git_err)?
    };
    if out.success {
        Ok(())
    } else {
        Err(SyncError::new(
            "sync_remote_config_failed",
            out.stderr,
            "Check the vault git remote configuration",
        ))
    }
}

pub fn set_remote(
    paths: &CofferPaths,
    secrets: &SecretStore,
    local_key_fingerprint: &str,
    url: &str,
    actor: &str,
) -> Result<SyncSetRemoteResponse, SyncError> {
    let trimmed = url.trim();
    let checked = check_remote(paths, trimmed)?;
    if !checked.ok {
        let info = &checked.remote;
        return Err(SyncError::new(
            "sync_remote_unreachable",
            info.detail
                .clone()
                .unwrap_or_else(|| "Remote is not reachable".to_owned()),
            info.next_action
                .as_deref()
                .unwrap_or("Check the URL and your Git credentials"),
        ));
    }
    let kind = checked.remote.repo_kind.as_deref().unwrap_or("not_coffer");
    match kind {
        "empty" | "same_vault" => {}
        "coffer_vault" | "other_vault" => {
            return Err(SyncError::new(
                "remote_not_empty",
                "This repository already contains a Coffer vault",
                "Join the existing vault instead, or use an empty private repository to start syncing",
            ));
        }
        "v1_repo" => {
            return Err(SyncError::new(
                "v1_sync_unsupported",
                "This repository uses the v1 Coffer sync format",
                "Stop v1 sync on all machines, then join again with v2",
            ));
        }
        _ => {
            return Err(SyncError::new(
                "remote_not_coffer",
                "This repository is not an empty repository or a Coffer vault",
                "Use an empty private repository to start, or join an existing Coffer vault",
            ));
        }
    }
    let vault = paths.vault_dir();
    if !git::is_repo(&vault) {
        git::init_repo(&vault).map_err(git_err)?;
    }
    let _ = state::ensure_vault_meta(&vault, local_key_fingerprint).map_err(|err| {
        SyncError::new(
            "sync_vault_meta_failed",
            err,
            "Check ~/.coffer/vault/.coffer permissions",
        )
    })?;
    ensure_origin_url(&vault, trimmed)?;
    let mut local_state = state::load_state(paths);
    state::ensure_machine_id(paths, &mut local_state);
    local_state.remote = Some(trimmed.to_owned());
    local_state.branch = checked
        .remote
        .branch
        .clone()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| "main".to_owned());
    local_state.auto_sync = true;
    local_state.paused = false;
    local_state.paused_until = None;
    local_state.last_seen_remote_tip = None;
    local_state.behind = 0;
    local_state.last_error_code = None;
    local_state.last_error_detail = None;
    local_state.remote_check = Some(checked.remote.clone());
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let request = coffer_ipc::SyncRunRequest {
        dry_run: false,
        actor: Some(actor.to_owned()),
        trigger: Some("setup".to_owned()),
    };
    let result = round::run_round(paths, secrets, local_key_fingerprint, &request)?;
    Ok(SyncSetRemoteResponse {
        ok: result.ok,
        round: Some(result.round),
        status: result.status,
    })
}

pub fn stop_remote(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<SyncOkResponse, SyncError> {
    let mut local_state = state::load_state(paths);
    local_state.remote = None;
    local_state.remote_check = None;
    local_state.auto_sync = false;
    local_state.paused = false;
    local_state.paused_until = None;
    local_state.behind = 0;
    local_state.last_error_code = None;
    local_state.last_error_detail = None;
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let status = crate::sync::status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncOkResponse { ok: true, status })
}

pub fn pause(
    paths: &CofferPaths,
    req: &SyncPauseRequest,
    local_key_fingerprint: &str,
) -> Result<SyncOkResponse, SyncError> {
    let mut local_state = state::load_state(paths);
    let until = req.until.or_else(|| {
        req.for_seconds
            .map(|secs| state::now_epoch().saturating_add(secs))
    });
    local_state.paused = until.is_none();
    local_state.paused_until = until;
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let status = crate::sync::status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncOkResponse { ok: true, status })
}

pub fn resume(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<SyncOkResponse, SyncError> {
    let mut local_state = state::load_state(paths);
    local_state.paused = false;
    local_state.paused_until = None;
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let status = crate::sync::status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncOkResponse { ok: true, status })
}
