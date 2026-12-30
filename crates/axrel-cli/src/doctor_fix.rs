//! Deterministic, safe self-healing for `axrel doctor --fix [--dry-run] [--json]`.

use std::fs;
use std::path::{Path, PathBuf};

use axrel_infra::AxrelPaths;
use axrel_infra::skill_drift::{detect_drift, repair_drift};
use axrel_ipc::AgentErrorEnvelope;
use serde::Serialize;

use crate::term_style;

#[derive(Debug, Clone, Serialize)]
pub struct FixAction {
    pub kind: String,
    pub target: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorFixReport {
    pub ok: bool,
    pub dry_run: bool,
    pub fixed_count: usize,
    pub actions: Vec<FixAction>,
}

fn check_and_fix_mode(path: &Path, desired: u32, dry_run: bool, actions: &mut Vec<FixAction>) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = fs::symlink_metadata(path) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let current = meta.permissions().mode() & 0o777;
        if current == desired {
            return;
        }
        let kind = if meta.is_dir() {
            "dir_permissions"
        } else {
            "file_permissions"
        };
        if dry_run {
            actions.push(FixAction {
                kind: kind.to_owned(),
                target: path.display().to_string(),
                status: "would_fix".to_owned(),
                detail: format!("chmod {current:04o} -> {desired:04o}"),
            });
        } else {
            match fs::set_permissions(path, fs::Permissions::from_mode(desired)) {
                Ok(()) => actions.push(FixAction {
                    kind: kind.to_owned(),
                    target: path.display().to_string(),
                    status: "fixed".to_owned(),
                    detail: format!("chmod {current:04o} -> {desired:04o}"),
                }),
                Err(err) => actions.push(FixAction {
                    kind: kind.to_owned(),
                    target: path.display().to_string(),
                    status: "failed".to_owned(),
                    detail: err.to_string(),
                }),
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, desired, dry_run, actions);
    }
}

fn collect_sensitive_files(paths: &AxrelPaths) -> Vec<PathBuf> {
    let mut files = vec![
        paths.runs_db(),
        paths.home().join("runs.db-wal"),
        paths.home().join("runs.db-shm"),
        paths.local_dir().join("tool-envs.json"),
        paths.local_dir().join("proxy.json"),
        paths.local_dir().join("proxy-tokens.json"),
        paths.local_dir().join("experiments.toml"),
        paths.local_dir().join("channels.toml"),
        paths.local_dir().join("channel-peers.json"),
        paths.sync_dir().join("device_signing_key"),
        paths.sync_dir().join("hpke_secret_key"),
        paths.sync_dir().join("trusted.toml"),
        paths.sync_dir().join("trusted.mac"),
        paths.sync_dir().join("state.toml"),
        paths.home().join("logs").join("daemon.log"),
    ];
    for (dir, ext) in [
        (paths.policy_dir(), Some("json")),
        (paths.secrets_dir(), Some("enc")),
        (paths.tool_outputs_dir(), Some("json")),
        (paths.local_dir().join("proxy-tokens"), None),
    ] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Some(expected_ext) = ext {
                    if p.extension().and_then(|e| e.to_str()) == Some(expected_ext) {
                        files.push(p);
                    }
                } else if p.is_file() {
                    files.push(p);
                }
            }
        }
    }
    files
}

fn fix_stale_sockets(paths: &AxrelPaths, dry_run: bool, actions: &mut Vec<FixAction>) {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let sockets = [
            paths.admin_sock(),
            paths.agent_sock(),
            paths.group_sock(),
            paths.daemon_sock(),
        ];
        let any_live = sockets.iter().any(|s| UnixStream::connect(s).is_ok());
        if any_live {
            return;
        }
        for sock in sockets {
            if fs::symlink_metadata(&sock).is_err() {
                continue;
            }
            if dry_run {
                actions.push(FixAction {
                    kind: "stale_socket".to_owned(),
                    target: sock.display().to_string(),
                    status: "would_fix".to_owned(),
                    detail: "remove unowned stale UDS socket".to_owned(),
                });
            } else {
                match fs::remove_file(&sock) {
                    Ok(()) => actions.push(FixAction {
                        kind: "stale_socket".to_owned(),
                        target: sock.display().to_string(),
                        status: "fixed".to_owned(),
                        detail: "removed unowned stale UDS socket".to_owned(),
                    }),
                    Err(err) => actions.push(FixAction {
                        kind: "stale_socket".to_owned(),
                        target: sock.display().to_string(),
                        status: "failed".to_owned(),
                        detail: err.to_string(),
                    }),
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (paths, dry_run, actions);
    }
}

fn fix_agent_symlinks(
    paths: &AxrelPaths,
    user_home: &Path,
    dry_run: bool,
    actions: &mut Vec<FixAction>,
) {
    if dry_run {
        for item in detect_drift(paths, user_home) {
            if item.blocked {
                continue;
            }
            actions.push(FixAction {
                kind: format!("agent_symlink:{}", item.kind),
                target: item.path,
                status: "would_fix".to_owned(),
                detail: item.repair.unwrap_or_else(|| "repair".to_owned()),
            });
        }
        return;
    }
    let (items, _repaired) = repair_drift(paths, user_home);
    for item in items {
        if item.repair.as_deref() == Some("repaired") {
            actions.push(FixAction {
                kind: format!("agent_symlink:{}", item.kind),
                target: item.path,
                status: "fixed".to_owned(),
                detail: "repaired agent skill symlink".to_owned(),
            });
        }
    }
}

/// Run safe, deterministic repairs on local permissions, stale sockets, and broken agent links.
#[must_use]
pub fn execute_doctor_fix(paths: &AxrelPaths, user_home: &Path, dry_run: bool) -> DoctorFixReport {
    let mut actions = Vec::new();
    for dir in [
        paths.home().to_path_buf(),
        paths.local_dir(),
        paths.policy_dir(),
        paths.run_dir(),
        paths.sync_dir(),
        paths.local_dir().join("proxy-tokens"),
        paths.local_dir().join("tmp"),
        paths.tool_outputs_dir(),
        paths.home().join("logs"),
        paths.home().join("backups"),
    ] {
        check_and_fix_mode(&dir, 0o700, dry_run, &mut actions);
    }
    for file in collect_sensitive_files(paths) {
        check_and_fix_mode(&file, 0o600, dry_run, &mut actions);
    }
    fix_stale_sockets(paths, dry_run, &mut actions);
    fix_agent_symlinks(paths, user_home, dry_run, &mut actions);

    let ok = !actions.iter().any(|a| a.status == "failed");
    let fixed_count = actions
        .iter()
        .filter(|a| matches!(a.status.as_str(), "fixed" | "would_fix"))
        .count();
    DoctorFixReport {
        ok,
        dry_run,
        fixed_count,
        actions,
    }
}

pub fn cmd_doctor_fix(
    paths: &AxrelPaths,
    dry_run: bool,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let user_home = axrel_infra::reconciler::user_home_dir();
    let report = execute_doctor_fix(paths, &user_home, dry_run);
    if json {
        println!(
            "{}",
            serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_owned())
        );
    } else {
        let color = term_style::stdout_color_enabled(false);
        if report.actions.is_empty() {
            println!(
                "{}",
                term_style::ok_text("doctor --fix: nothing to repair", color)
            );
        } else {
            for action in &report.actions {
                let tag = match action.status.as_str() {
                    "fixed" => term_style::ok_text("[fixed]", color),
                    "would_fix" => term_style::warn_text("[dry-run]", color),
                    _ => term_style::err_text("[failed]", color),
                };
                println!("{tag} {} {}: {}", action.kind, action.target, action.detail);
            }
        }
    }
    if report.ok {
        Ok(())
    } else {
        Err(crate::make_err(
            "doctor_fix_partial",
            "one or more doctor --fix actions failed".to_owned(),
            "Check file ownership and retry `axrel doctor --fix`",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(label: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/tmp/cfx-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn fixes_permissions_stale_socket_and_broken_symlink_and_respects_dry_run() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::os::unix::net::UnixListener;

        let base = temp_home("all");
        let paths = AxrelPaths::new(base.join(".axrel-v2"));
        paths.ensure_layout().unwrap();
        fs::set_permissions(paths.run_dir(), fs::Permissions::from_mode(0o755)).unwrap();
        let db = paths.runs_db();
        fs::write(&db, b"db").unwrap();
        fs::set_permissions(&db, fs::Permissions::from_mode(0o644)).unwrap();

        // Create a stale socket by binding and immediately dropping the listener.
        let stale = paths.daemon_sock();
        {
            let _listener = UnixListener::bind(&stale).unwrap();
        }
        assert!(stale.exists());

        // Create a broken Axrel skill symlink under fake ~/.claude/skills.
        let claude_skills = base.join(".claude/skills");
        fs::create_dir_all(&claude_skills).unwrap();
        let dead_link = claude_skills.join("gone-skill");
        symlink(paths.skills_dir().join("gone-skill"), &dead_link).unwrap();

        // Dry run reports fixes without mutating anything.
        let dry = execute_doctor_fix(&paths, &base, true);
        assert!(dry.ok);
        assert!(dry.fixed_count >= 3);
        assert!(stale.exists());
        assert_eq!(
            fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o644
        );

        // Real fix repairs permissions, removes stale socket, and cleans dead symlink.
        let applied = execute_doctor_fix(&paths, &base, false);
        assert!(applied.ok);
        assert!(applied.fixed_count >= 3);
        assert!(!stale.exists());
        assert_eq!(
            fs::metadata(paths.run_dir()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(fs::symlink_metadata(&dead_link).is_err());

        // Live socket MUST NOT be deleted.
        let live_sock = paths.admin_sock();
        let _live = UnixListener::bind(&live_sock).unwrap();
        let live_run = execute_doctor_fix(&paths, &base, false);
        assert!(live_run.ok);
        assert!(live_sock.exists());

        let _ = fs::remove_dir_all(&base);
    }
}
