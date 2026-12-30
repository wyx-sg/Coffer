//! macOS LaunchAgent generation/install/uninstall with debug/release isolation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use axrel_ipc::ServiceStatusResponse;

use crate::paths::AxrelPaths;

pub const RELEASE_LABEL: &str = "dev.axrel.desktop.daemon";
pub const DEBUG_LABEL: &str = "dev.axrel.v2.daemon";
const FALLBACK_PATH: &str = "/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin";
const PATH_SENTINEL_BEGIN: &str = "__AXREL_PATH_BEGIN__";
const PATH_SENTINEL_END: &str = "__AXREL_PATH_END__";
const SYSTEM_APP_BINARY: &str = "/Applications/Axrel.app/Contents/MacOS/Axrel";

#[derive(Debug, Clone)]
pub struct LaunchAgentSpec {
    pub label: String,
    pub plist_path: PathBuf,
    pub program_args: Vec<String>,
    pub log_path: PathBuf,
    pub launchd_log_path: PathBuf,
}

fn is_axrel_app_executable(exe: &Path) -> bool {
    let is_app_bin = exe
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "Axrel");
    is_app_bin && axrel_app::install_source::app_bundle_from_executable(exe).is_some()
}

/// Resolve the release `Axrel.app` daemon executable from `/Applications`,
/// `$HOME/Applications`, or the running `Axrel.app` bundle. Refuses standalone
/// zero-Keychain `axrel` CLI executables so LaunchAgent never runs without Keychain access.
pub(crate) fn resolve_release_program(
    user_home: &Path,
    current_exe: Option<&Path>,
) -> Result<PathBuf, String> {
    let system_app = PathBuf::from(SYSTEM_APP_BINARY);
    if system_app.is_file() {
        return Ok(system_app);
    }
    let user_app = user_home.join("Applications/Axrel.app/Contents/MacOS/Axrel");
    if user_app.is_file() {
        return Ok(user_app);
    }
    if let Some(exe) = current_exe
        && is_axrel_app_executable(exe)
    {
        return Ok(exe.to_path_buf());
    }
    Err(
        "Axrel.app was not found in /Applications or ~/Applications. Install Axrel.app before \
         enabling the login service (the standalone `axrel` CLI has no Keychain entitlements)"
            .to_owned(),
    )
}

#[must_use]
pub fn spec(
    paths: &AxrelPaths,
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
            .unwrap_or_else(|| "axrel".to_owned());
        vec![program, "daemon".to_owned()]
    } else {
        let exe = std::env::current_exe().ok();
        let resolved = resolve_release_program(user_home, exe.as_deref())
            .unwrap_or_else(|_| PathBuf::from(SYSTEM_APP_BINARY));
        vec![resolved.display().to_string(), "--daemon".to_owned()]
    };
    LaunchAgentSpec {
        label,
        plist_path,
        program_args,
        log_path,
        launchd_log_path,
    }
}

fn resolve_install_spec(
    paths: &AxrelPaths,
    user_home: &Path,
    program_override: Option<&str>,
) -> Result<LaunchAgentSpec, String> {
    let mut spec = spec(paths, user_home, program_override);
    if !cfg!(debug_assertions) {
        let exe = std::env::current_exe().ok();
        let app_bin = resolve_release_program(user_home, exe.as_deref())?;
        spec.program_args = vec![app_bin.display().to_string(), "--daemon".to_owned()];
    }
    Ok(spec)
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(crate) fn extract_sentinel_path(raw: &str) -> Option<String> {
    let begin_idx = raw.rfind(PATH_SENTINEL_BEGIN)?;
    let after = raw.get(begin_idx + PATH_SENTINEL_BEGIN.len()..)?;
    let end_idx = after.find(PATH_SENTINEL_END)?;
    let extracted = after.get(..end_idx)?.trim();
    if extracted.is_empty() || extracted.contains(['\n', '\r', '\0']) {
        return None;
    }
    Some(extracted.to_owned())
}

/// Select a POSIX-compatible login shell from `getpwuid_r` (`pw_shell`),
/// falling back to `/bin/zsh` for non-POSIX shells (e.g. Nushell, fish, tcsh).
pub(crate) fn select_posix_login_shell(passwd_shell: Option<&str>) -> String {
    if let Some(raw) = passwd_shell.map(str::trim).filter(|s| !s.is_empty()) {
        let path = Path::new(raw);
        let base = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if path.is_absolute()
            && matches!(
                base.as_str(),
                "sh" | "bash" | "zsh" | "dash" | "ksh" | "mksh" | "ash"
            )
        {
            return raw.to_owned();
        }
    }
    "/bin/zsh".to_owned()
}

/// Capture the user's login-shell PATH with a 3 second timeout, isolating it from
/// any banner/MOTD stdout emitted by shell startup scripts via unique sentinels.
pub fn capture_login_path() -> String {
    let passwd_shell = crate::platform_security::hardened_user_shell();
    let shell = select_posix_login_shell(passwd_shell.as_deref());
    let mut cmd = Command::new(shell);
    cmd.args([
        "-lc",
        "printf '__AXREL_PATH_BEGIN__%s__AXREL_PATH_END__' \"$PATH\"",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let Ok(mut child) = cmd.spawn() else {
        return FALLBACK_PATH.to_owned();
    };
    let child_pid = child.id();
    let stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(stdout) = stdout {
            use std::io::Read;
            let _ = stdout.take(1024 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(3) {
                    #[cfg(unix)]
                    if let Ok(pgid) = libc::pid_t::try_from(child_pid)
                        && pgid > 0
                    {
                        // SAFETY: `pgid` is a positive process group ID created by `process_group(0)`.
                        #[allow(unsafe_code)]
                        unsafe {
                            let _ = libc::killpg(pgid, libc::SIGKILL);
                        }
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return FALLBACK_PATH.to_owned();
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return FALLBACK_PATH.to_owned();
            }
        }
    }
    let bytes = reader.join().ok().unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    extract_sentinel_path(&text).unwrap_or_else(|| FALLBACK_PATH.to_owned())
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
    paths: &AxrelPaths,
    user_home: &Path,
    program_override: Option<&str>,
) -> Result<LaunchAgentSpec, String> {
    let spec = resolve_install_spec(paths, user_home, program_override)?;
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

pub fn uninstall(paths: &AxrelPaths, user_home: &Path) -> Result<bool, String> {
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
pub fn status(paths: &AxrelPaths, user_home: &Path) -> ServiceStatusResponse {
    let spec = spec(paths, user_home, None);
    let installed = spec.plist_path.exists();
    #[cfg(all(target_os = "macos", not(debug_assertions)))]
    let loaded = {
        let uid = crate::uds_auth::current_euid();
        let target = format!("gui/{uid}/{}", spec.label);
        Command::new("launchctl")
            .args(["print", &target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    #[cfg(not(all(target_os = "macos", not(debug_assertions))))]
    let loaded = installed;
    ServiceStatusResponse {
        label: spec.label,
        plist_path: spec.plist_path.display().to_string(),
        installed,
        loaded,
        program_args: spec.program_args,
        log_path: spec.log_path.display().to_string(),
    }
}

pub fn restart(paths: &AxrelPaths, user_home: &Path) -> Result<String, String> {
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
pub fn release_job_if_uninstalled(paths: &AxrelPaths, user_home: &Path) {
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
#[path = "launch_agent_tests.rs"]
mod tests;
