//! Hold listing and local decisions (plaintext whitelist, deletion restore/apply/keep).

use std::fs;
use std::path::Path;

use coffer_ipc::{SyncHoldActionResponse, SyncHoldsResponse, SyncStatusResponse};

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::records;
use crate::sync::{SyncError, git, state, status};

pub fn list(paths: &CofferPaths) -> SyncHoldsResponse {
    SyncHoldsResponse {
        holds: records::list_holds(paths),
    }
}

fn push_unique(target: &mut Vec<String>, paths: &[String]) {
    for path in paths {
        if !target.contains(path) {
            target.push(path.clone());
        }
    }
}

fn restore_files(vault: &Path, paths: &[String]) -> Result<(), SyncError> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut args: Vec<String> = vec!["checkout".to_owned(), "HEAD".to_owned(), "--".to_owned()];
    args.extend(paths.iter().cloned());
    let out = git::run_args(vault, &args).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err.message(),
            "Check ~/.coffer/vault with Git",
        )
    })?;
    if !out.success {
        return Err(SyncError::new(
            "sync_restore_failed",
            out.stderr,
            "Restore files manually with `git checkout HEAD -- <paths>`",
        ));
    }
    Ok(())
}

/// Apply a hold action (`apply`, `restore`, `allow`) and persist local state.
pub fn action(
    paths: &CofferPaths,
    id: &str,
    action_name: &str,
    local_key_fingerprint: &str,
) -> Result<SyncHoldActionResponse, SyncError> {
    let hold = records::read_hold(paths, id).ok_or_else(|| {
        SyncError::new(
            "hold_not_found",
            format!("Hold {id} was already handled or removed"),
            "Refresh the Sync page",
        )
    })?;
    let mut state = state::load_state(paths);
    let vault = paths.vault_dir();
    let action = action_name.trim().to_ascii_lowercase();
    match (hold.kind.as_str(), action.as_str()) {
        ("plaintext", "allow") => {
            if let Some(blob) = hold.blob.as_deref().filter(|v| !v.is_empty()) {
                if !state.plaintext_allow_hashes.iter().any(|h| h == blob) {
                    state.plaintext_allow_hashes.push(blob.to_owned());
                }
            }
        }
        ("outbound_deletion", "restore") => {
            restore_files(&vault, &hold.paths)?;
        }
        ("outbound_deletion", "apply") => {
            push_unique(&mut state.deletion_allow_outbound, &hold.paths);
        }
        ("inbound_deletion", "apply") => {
            push_unique(&mut state.deletion_allow_inbound, &hold.paths);
        }
        ("inbound_deletion", "restore") => {
            push_unique(&mut state.keep_local_inbound, &hold.paths);
        }
        _ => {
            return Err(SyncError::new(
                "invalid_hold_action",
                format!("Action `{action}` is not valid for a {} hold", hold.kind),
                "Reload the Sync page and choose an available action",
            ));
        }
    }
    records::remove_hold(paths, id).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })?;
    state::save_state(paths, &state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let status = status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncHoldActionResponse {
        ok: true,
        hold_id: id.to_owned(),
        action,
        status,
    })
}

fn extract_toml_string_value(line: &str) -> Option<(String, char, String)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let eq = trimmed.find('=')?;
    let (left, right) = trimmed.split_at(eq);
    let after = right.strip_prefix('=')?.trim();
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = after.strip_prefix(quote)?;
    let end = inner.find(quote)?;
    let value = inner.get(..end)?.to_owned();
    let rest = inner.get(end + quote.len_utf8()..).unwrap_or("");
    Some((
        format!("{left}="),
        quote,
        format!(
            "{value}{}|{rest}",
            after
                .get(..after.len() - inner.len() - quote.len_utf8())
                .unwrap_or("")
        ),
    ))
}

fn replace_line_value(line: &str, secret_uri: &str) -> Option<String> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let newline = line.get(trimmed.len()..).unwrap_or("");
    let eq = trimmed.find('=')?;
    let (left, right) = trimmed.split_at(eq);
    let after = right.strip_prefix('=')?;
    let ws_len = after.len().saturating_sub(after.trim_start().len());
    let ws = after.get(..ws_len).unwrap_or(" ");
    let tail = after.trim_start();
    let quote = tail.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = tail.strip_prefix(quote)?;
    let end = inner.find(quote)?;
    let rest = inner.get(end + quote.len_utf8()..)?;
    Some(format!(
        "{left}={ws}{quote}{secret_uri}{quote}{rest}{newline}"
    ))
}

/// Move a plaintext TOML assignment into an encrypted secret and replace it with `secret://`.
pub fn move_to_secret(
    paths: &CofferPaths,
    secrets: &SecretStore,
    id: &str,
    secret_name: &str,
    local_key_fingerprint: &str,
) -> Result<SyncStatusResponse, SyncError> {
    let hold = records::read_hold(paths, id).ok_or_else(|| {
        SyncError::new(
            "hold_not_found",
            format!("Hold {id} was already handled or removed"),
            "Refresh the Sync page",
        )
    })?;
    if hold.kind != "plaintext" {
        return Err(SyncError::new(
            "invalid_hold_action",
            "Move to secret is only available for plaintext holds",
            "Use another action for this hold",
        ));
    }
    let path = hold.paths.first().cloned().ok_or_else(|| {
        SyncError::new(
            "hold_not_found",
            "Hold has no path",
            "Refresh the Sync page",
        )
    })?;
    if !path.ends_with(".toml") {
        return Err(SyncError::new(
            "move_to_secret_unsupported",
            "Move to secret is only available for TOML assignments",
            "Open the file in your editor and replace the value with secret://",
        ));
    }
    let full = {
        let mut out = paths.vault_dir();
        for comp in Path::new(&path).components() {
            match comp {
                std::path::Component::Normal(part) => out.push(part),
                _ => {
                    return Err(SyncError::new(
                        "sync_unsafe_path",
                        "Unsafe hold path",
                        "Inspect ~/.coffer/vault with Git",
                    ));
                }
            }
        }
        out
    };
    let content = fs::read_to_string(&full).map_err(|err| {
        SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
    })?;
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let line_no = hold.line.unwrap_or(1) as usize;
    let Some(line) = line_no.checked_sub(1).and_then(|idx| lines.get(idx)) else {
        return Err(SyncError::new(
            "hold_line_missing",
            "The held line no longer exists in this file",
            "Open the file and resolve the plaintext secret manually",
        ));
    };
    let _ = extract_toml_string_value(line);
    let value = {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let eq = trimmed.find('=').ok_or_else(|| {
            SyncError::new(
                "move_to_secret_unsupported",
                "Held line is not a simple TOML assignment",
                "Replace the literal value with secret:// manually",
            )
        })?;
        let after = trimmed.get(eq + 1..).unwrap_or("").trim();
        let quote = after.chars().next().unwrap_or('"');
        let inner = after.trim_start_matches(['"', '\'']);
        let end = inner.find(quote).unwrap_or(inner.len());
        inner.get(..end).unwrap_or("").to_owned()
    };
    if value.is_empty() {
        return Err(SyncError::new(
            "move_to_secret_unsupported",
            "Could not read a literal string value on the held line",
            "Replace the literal value with secret:// manually",
        ));
    }
    let uri = format!("secret://{}", secret_name.trim());
    secrets
        .set(secret_name.trim(), value.as_bytes())
        .map_err(|err| {
            SyncError::new(
                "secret_set_failed",
                err.to_string(),
                "Use ASCII letters, digits, '-', '_' or '.' for the secret name",
            )
        })?;
    let Some(replaced) = replace_line_value(line, &uri) else {
        return Err(SyncError::new(
            "move_to_secret_unsupported",
            "Held line is not a simple quoted TOML assignment",
            "Replace the literal value with secret:// manually",
        ));
    };
    let mut updated = String::new();
    for (idx, current) in lines.iter().enumerate() {
        if idx + 1 == line_no {
            updated.push_str(&replaced);
        } else {
            updated.push_str(current);
        }
    }
    fs::write(&full, updated).map_err(|err| {
        SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
    })?;
    let _ = records::remove_hold(paths, id);
    status::compute_status(paths, local_key_fingerprint)
}
