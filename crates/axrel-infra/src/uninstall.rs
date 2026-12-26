//! Clean uninstall orchestration: stop daemon, unsync supported hosts, remove machine residue,
//! preserve vault/master key by default or purge with explicit option.

use std::fs;
use std::path::{Path, PathBuf};

use axrel_domain::global_block::GLOBAL_START;
use axrel_ipc::AgentsUnsyncRequest;

use crate::agent_manifest::{HOST_MANIFESTS, default_axrel_bin};
use crate::paths::AxrelPaths;
use crate::provider_projector::HostProviderProjector;

pub const PATH_MARKER: &str = "# Added by Axrel installer";

#[derive(Debug, Clone, Default)]
pub struct UninstallOptions {
    pub dry_run: bool,
    pub purge_vault: bool,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct UninstallReport {
    pub dry_run: bool,
    pub purge_vault: bool,
    pub actions: Vec<String>,
    pub preserved: Vec<String>,
}

fn host_skills_dirs(user_home: &Path) -> Vec<(String, PathBuf)> {
    let mut dirs = Vec::new();
    for manifest in HOST_MANIFESTS {
        for dir in manifest.scan_skills_dirs(user_home) {
            if !dirs.iter().any(|(_, d)| d == &dir) {
                dirs.push((manifest.id.to_owned(), dir));
            }
        }
    }
    dirs
}

fn axrel_links(paths: &AxrelPaths, user_home: &Path) -> Vec<PathBuf> {
    let vault_skills = paths.vault_dir().join("skills");
    let mut links = Vec::new();
    for (_, dir) in host_skills_dirs(user_home) {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            if let Ok(target) = fs::read_link(&path) {
                let resolved = if target.is_absolute() {
                    target
                } else {
                    dir.join(target)
                };
                if resolved.starts_with(&vault_skills)
                    || resolved
                        .parent()
                        .is_some_and(|p| p.ends_with("derived/skills"))
                {
                    links.push(path);
                }
            }
        }
    }
    links
}

fn shell_profiles(user_home: &Path) -> Vec<PathBuf> {
    [
        ".zshrc",
        ".zprofile",
        ".bash_profile",
        ".bashrc",
        ".profile",
    ]
    .iter()
    .map(|name| user_home.join(name))
    .filter(|path| path.is_file())
    .collect()
}

fn request_daemon_shutdown(paths: &AxrelPaths) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::{Read, Write};
        let sock = if paths.admin_sock().exists() {
            paths.admin_sock()
        } else {
            paths.daemon_sock()
        };
        if !sock.exists() {
            return Ok(());
        }
        if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&sock) {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(800)));
            let req = "POST /v1/admin/shutdown HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            stream
                .write_all(req.as_bytes())
                .map_err(|err| format!("failed to send shutdown request to daemon: {err}"))?;
            let mut buf = [0u8; 512];
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                return Err(
                    "daemon did not acknowledge shutdown request; stop Axrel daemon first"
                        .to_owned(),
                );
            }
            let head = String::from_utf8_lossy(buf.get(..n).unwrap_or(&[]));
            let code = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            if code == 403 {
                return Err("daemon refused shutdown from unsigned CLI; quit Axrel.app or uninstall from Axrel.app Settings first".to_owned());
            }
            if code != 0 && !(200..300).contains(&code) {
                return Err(format!(
                    "daemon shutdown returned HTTP {code}; stop Axrel daemon first"
                ));
            }
        }
        for _ in 0..20 {
            if !sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if sock.exists() && std::os::unix::net::UnixStream::connect(&sock).is_ok() {
            return Err(
                "daemon is still running after shutdown request; stop Axrel daemon first"
                    .to_owned(),
            );
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = paths;
        Ok(())
    }
}

fn remove_shell_path_lines(path: &Path) -> bool {
    let Ok(content) = fs::read_to_string(path) else {
        return false;
    };
    if !content.contains(PATH_MARKER) {
        return false;
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut skip_next_path = false;
    for line in content.lines() {
        if line.contains(PATH_MARKER) {
            skip_next_path = !(line.contains("PATH") && line.contains(".axrel"));
            continue;
        }
        if skip_next_path && line.contains("PATH") && line.contains(".axrel") {
            skip_next_path = false;
            continue;
        }
        skip_next_path = false;
        kept.push(line);
    }
    let mut updated = kept.join("\n");
    if !updated.is_empty() {
        updated.push('\n');
    }
    let mode = fs::metadata(path).ok().map(|m| m.permissions());
    let tmp = path.with_extension("axrel-tmp");
    if fs::write(&tmp, updated).is_err() {
        return false;
    }
    if let Some(perms) = mode {
        let _ = fs::set_permissions(&tmp, perms);
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}
fn plan_actions(paths: &AxrelPaths, user_home: &Path, opts: &UninstallOptions) -> UninstallReport {
    let mut actions = Vec::new();
    let mut preserved = Vec::new();
    if paths.admin_sock().exists() || paths.daemon_sock().exists() {
        let active = if paths.admin_sock().exists() {
            paths.admin_sock()
        } else {
            paths.daemon_sock()
        };
        actions.push(format!("stop daemon ({})", active.display()));
    }
    let spec = crate::launch_agent::spec(paths, user_home, None);
    if spec.plist_path.exists() {
        actions.push(format!("remove LaunchAgent {}", spec.plist_path.display()));
    }
    for link in axrel_links(paths, user_home) {
        actions.push(format!("unlink {}", link.display()));
    }
    for manifest in HOST_MANIFESTS {
        if let Some((mcp_path, _)) = manifest.mcp_config_path(user_home)
            && let Ok(content) = fs::read_to_string(&mcp_path)
            && (content.contains("\"axrel\"") || content.contains("[mcp_servers.axrel]"))
        {
            let entry = format!("remove Axrel MCP entry from {}", mcp_path.display());
            actions.push(entry);
        }
        if let Some(global_path) = manifest.global_instructions_path(user_home)
            && let Ok(content) = fs::read_to_string(&global_path)
            && content.contains(GLOBAL_START)
        {
            let entry = format!("remove managed global block from {}", global_path.display());
            actions.push(entry);
        }
    }
    for profile in shell_profiles(user_home) {
        if fs::read_to_string(&profile).is_ok_and(|c| c.contains(PATH_MARKER)) {
            let entry = format!("remove Axrel PATH lines from {}", profile.display());
            actions.push(entry);
        }
    }
    let home = paths.home();
    for dir in ["bin", "run", "logs", "local"] {
        let path = home.join(dir);
        if path.exists() {
            actions.push(format!("clean {}", path.display()));
        }
    }
    if opts.purge_vault {
        actions.push(format!("purge {}", home.display()));
        #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
        actions.push("delete macOS Keychain master key".to_owned());
    } else {
        preserved.push(home.join("vault").display().to_string());
        let master = home.join("local").join("master.key");
        if master.exists() {
            preserved.push(master.display().to_string());
        }
    }
    let dry_run = opts.dry_run;
    let purge_vault = opts.purge_vault;
    UninstallReport {
        dry_run,
        purge_vault,
        actions,
        preserved,
    }
}

fn clean_local_preserving_key(local_dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    let master_key = local_dir.join("master.key");
    let keep_key = master_key.exists();
    let Ok(entries) = fs::read_dir(local_dir) else {
        return removed;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep_key && path == master_key {
            continue;
        }
        if path.is_dir() {
            if fs::remove_dir_all(&path).is_ok() {
                removed.push(path.display().to_string());
            }
        } else if fs::remove_file(&path).is_ok() {
            removed.push(path.display().to_string());
        }
    }
    removed
}

/// Delete the macOS Data Protection Keychain primary master key and all rotation
/// backup items natively via `SecItemDelete`.
#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
fn purge_keychain_master_key(actions: &mut Vec<String>) -> Result<(), String> {
    let service = crate::platform_security::keychain_service_name();
    let deleted = crate::macos_keychain::delete_all_master_keys()
        .map_err(|e| format!("keychain master key cleanup failed: {e}"))?;
    if deleted > 0 {
        actions.push(format!(
            "delete {deleted} Keychain master key item(s) ({service})"
        ));
    } else {
        actions.push("Keychain master key already absent".to_owned());
    }
    Ok(())
}

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
fn purge_keychain_master_key(actions: &mut Vec<String>) -> Result<(), String> {
    #[cfg(all(target_os = "macos", not(any(debug_assertions, feature = "e2e"))))]
    {
        let _ = actions;
        Err(
            "zero-Keychain `axrel` CLI cannot delete the macOS Data Protection Keychain master key; \
             run Uninstall with Purge Vault from Axrel.app (Settings -> Uninstall)"
                .to_owned(),
        )
    }
    #[cfg(not(all(target_os = "macos", not(any(debug_assertions, feature = "e2e")))))]
    {
        actions.push(
            "removed local file master key (no Keychain entitlement in this build)".to_owned(),
        );
        Ok(())
    }
}

fn preflight_purge_keychain() -> Result<(), String> {
    if cfg!(all(
        target_os = "macos",
        not(feature = "macos-privileged"),
        not(any(debug_assertions, feature = "e2e"))
    )) {
        return Err("zero-Keychain `axrel` CLI cannot delete the macOS Data Protection Keychain master key; run Uninstall with Purge Vault from Axrel.app".to_owned());
    }
    Ok(())
}

pub fn execute(
    paths: &AxrelPaths,
    user_home: &Path,
    opts: &UninstallOptions,
) -> Result<UninstallReport, String> {
    let mut report = plan_actions(paths, user_home, opts);
    if opts.dry_run {
        return Ok(report);
    }
    if opts.purge_vault {
        preflight_purge_keychain()?;
    }
    request_daemon_shutdown(paths)?;
    let _ = crate::launch_agent::uninstall(paths, user_home);
    let _ = crate::agent_sync::agents_unsync(
        paths,
        user_home,
        &AgentsUnsyncRequest { agent: None },
        &default_axrel_bin(),
    );
    let projector = HostProviderProjector::new(user_home.to_path_buf(), paths.local_dir());
    if let Ok(outcomes) =
        axrel_app::provider_projector::ProviderProjector::deproject_all(&projector)
    {
        for outcome in outcomes {
            for file in outcome.files {
                let entry = format!("restored provider config {file}");
                report.actions.push(entry);
            }
        }
    }
    for profile in shell_profiles(user_home) {
        if remove_shell_path_lines(&profile) {
            let entry = format!("cleaned PATH in {}", profile.display());
            report.actions.push(entry);
        }
    }
    let home = paths.home();
    let bin_dir = home.join("bin");
    if bin_dir.exists() && bin_dir.parent() == Some(home) {
        let _ = fs::remove_dir_all(&bin_dir);
    }
    for dir in ["run", "logs"] {
        let path = home.join(dir);
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
        }
    }
    if opts.purge_vault {
        if home.exists() {
            fs::remove_dir_all(home).map_err(|e| e.to_string())?;
        }
        purge_keychain_master_key(&mut report.actions)?;
        report.preserved.clear();
    } else {
        let local = home.join("local");
        if local.exists() {
            let removed = clean_local_preserving_key(&local);
            for r in removed {
                report.actions.push(format!("removed {r}"));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
#[path = "uninstall_tests.rs"]
mod tests;
