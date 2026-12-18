//! macOS LaunchAgent generation/install/uninstall with debug/release isolation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use coffer_ipc::ServiceStatusResponse;

use crate::paths::CofferPaths;

pub const RELEASE_LABEL: &str = "dev.coffer.desktop.daemon";
pub const DEBUG_LABEL: &str = "dev.coffer.v2.daemon";
const FALLBACK_PATH: &str = "/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin";

#[derive(Debug, Clone)]
pub struct LaunchAgentSpec {
    pub label: String,
    pub plist_path: PathBuf,
    pub program_args: Vec<String>,
    pub log_path: PathBuf,
    pub launchd_log_path: PathBuf,
}

#[must_use]
pub fn spec(
    paths: &CofferPaths,
    user_home: &Path,
    program_override: Option<&str>,
) -> LaunchAgentSpec {
    let debug = cfg!(debug_assertions);
    let label = if debug { DEBUG_LABEL } else { RELEASE_LABEL }.to_owned();
    let plist_path = user_home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{label}.plist"));
    let logs_dir = paths.home().join("logs");
    let log_path = logs_dir.join("daemon.log");
    let launchd_log_path = logs_dir.join("launchd.log");
    let program_args = if debug {
        let program = program_override
            .map(str::to_owned)
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .map(|p| p.display().to_string())
            })
            .unwrap_or_else(|| "coffer".to_owned());
        vec![program, "daemon".to_owned()]
    } else {
        let app = PathBuf::from("/Applications/Coffer.app/Contents/MacOS/Coffer");
        if app.exists() {
            vec![app.display().to_string(), "--daemon".to_owned()]
        } else {
            let program = std::env::current_exe()
                .ok()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "coffer".to_owned());
            vec![program, "--daemon".to_owned()]
        }
    };
    LaunchAgentSpec {
        label,
        plist_path,
        program_args,
        log_path,
        launchd_log_path,
    }
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Capture the user's login-shell PATH with a 3 second timeout.
pub fn capture_login_path() -> String {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_owned());
    let mut cmd = Command::new(shell);
    cmd.args(["-lc", "printf %s \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = cmd.spawn() else {
        return FALLBACK_PATH.to_owned();
    };
    let stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut stdout) = stdout {
            use std::io::Read;
            let _ = stdout.read_to_end(&mut buf);
        }
        buf
    });
    let started = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(3) {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                timed_out = true;
                break;
            }
        }
    }
    let bytes = reader.join().ok().unwrap_or_default();
    if timed_out {
        return FALLBACK_PATH.to_owned();
    }
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if text.is_empty() {
        FALLBACK_PATH.to_owned()
    } else {
        text
    }
}

#[must_use]
pub fn render_plist(spec: &LaunchAgentSpec, path_env: &str) -> String {
    let args_xml: String = spec
        .program_args
        .iter()
        .map(|arg| format!("        <string>{}</string>", xml_escape(arg)))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
    <key>Label</key>\n\
    <string>{label}</string>\n\
    <key>ProgramArguments</key>\n\
    <array>\n{args_xml}\n    </array>\n\
    <key>RunAtLoad</key>\n\
    <true/>\n\
    <key>KeepAlive</key>\n\
    <dict>\n        <key>SuccessfulExit</key>\n        <false/>\n    </dict>\n\
    <key>LimitLoadToSessionType</key>\n\
    <string>Aqua</string>\n\
    <key>EnvironmentVariables</key>\n\
    <dict>\n        <key>PATH</key>\n        <string>{path}</string>\n    </dict>\n\
    <key>StandardOutPath</key>\n\
    <string>{launch_log}</string>\n\
    <key>StandardErrorPath</key>\n\
    <string>{launch_log}</string>\n\
</dict>\n\
</plist>\n",
        label = xml_escape(&spec.label),
        path = xml_escape(path_env),
        launch_log = xml_escape(&spec.launchd_log_path.display().to_string()),
    )
}

#[cfg(all(target_os = "macos", not(debug_assertions)))]
fn launchctl(args: &[&str]) -> bool {
    Command::new("launchctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn install(
    paths: &CofferPaths,
    user_home: &Path,
    program_override: Option<&str>,
) -> Result<LaunchAgentSpec, String> {
    let spec = spec(paths, user_home, program_override);
    if let Some(parent) = spec.plist_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Some(parent) = spec.launchd_log_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let path_env = capture_login_path();
    let rendered = render_plist(&spec, &path_env);
    fs::write(&spec.plist_path, rendered).map_err(|e| e.to_string())?;
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    {
        let uid = crate::uds_auth::current_euid();
        let domain = format!("gui/{uid}");
        let plist_str = spec.plist_path.display().to_string();
        let _ = launchctl(&["bootout", &domain, &spec.label]);
        let _ = launchctl(&["bootstrap", &domain, &plist_str]);
    }
    Ok(spec)
}

pub fn uninstall(paths: &CofferPaths, user_home: &Path) -> Result<bool, String> {
    let spec = spec(paths, user_home, None);
    let existed = spec.plist_path.exists();
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    if existed {
        let uid = crate::uds_auth::current_euid();
        let domain = format!("gui/{uid}");
        let _ = launchctl(&["bootout", &domain, &spec.label]);
    }
    if existed {
        fs::remove_file(&spec.plist_path).map_err(|e| e.to_string())?;
    }
    Ok(existed)
}

#[must_use]
pub fn status(paths: &CofferPaths, user_home: &Path) -> ServiceStatusResponse {
    let spec = spec(paths, user_home, None);
    let installed = spec.plist_path.exists();
    #[allow(unused_mut)]
    let mut loaded = installed;
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    {
        let uid = crate::uds_auth::current_euid();
        let target = format!("gui/{uid}/{}", spec.label);
        loaded = Command::new("launchctl")
            .args(["print", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    }
    ServiceStatusResponse {
        label: spec.label,
        plist_path: spec.plist_path.display().to_string(),
        installed,
        loaded,
        program_args: spec.program_args,
        log_path: spec.log_path.display().to_string(),
    }
}

pub fn restart(paths: &CofferPaths, user_home: &Path) -> Result<String, String> {
    let spec = spec(paths, user_home, None);
    if !spec.plist_path.exists() {
        return Err("launch agent is not installed".to_owned());
    }
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    {
        let uid = crate::uds_auth::current_euid();
        let target = format!("gui/{uid}/{}", spec.label);
        if launchctl(&["kickstart", "-k", &target]) {
            return Ok(format!("restarted {target}"));
        }
        return Err("launchctl kickstart failed".to_owned());
    }
    #[cfg(not(all(target_os = "macos", not(debug_assertions))))]
    {
        Ok(format!(
            "debug build: skipped launchctl kickstart for {}",
            spec.label
        ))
    }
}

/// Release a launchd job after the plist has been uninstalled (called on daemon exit).
pub fn release_job_if_uninstalled(paths: &CofferPaths, user_home: &Path) {
    let spec = spec(paths, user_home, None);
    if !spec.plist_path.exists() {
        #[cfg(all(target_os = "macos", not(debug_assertions)))]
        {
            let uid = crate::uds_auth::current_euid();
            let domain = format!("gui/{uid}");
            let _ = launchctl(&["bootout", &domain, &spec.label]);
        }
        #[cfg(not(all(target_os = "macos", not(debug_assertions))))]
        {
            let _ = spec;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_expected_plist_keys_and_debug_label() {
        let base = std::env::temp_dir().join(format!("coffer-la-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let paths = CofferPaths::new(base.join(".coffer-v2"));
        let spec = spec(&paths, &base, Some("/tmp/fake coffer"));
        let plist = render_plist(&spec, "/usr/bin:/bin");
        assert!(plist.contains("<string>dev.coffer.v2.daemon</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<key>KeepAlive</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>"));
        assert!(plist.contains("<string>Aqua</string>"));
        assert!(plist.contains("<string>/usr/bin:/bin</string>"));
        let _ = fs::remove_dir_all(&base);
    }
}
