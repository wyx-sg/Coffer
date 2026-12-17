//! Controlled OS file handoff (default editor / Finder reveal) isolated in infra.

use std::path::Path;
use std::process::{Command, Stdio};

/// Open or reveal a file in the host OS. Callers must validate that the path is
/// inside the vault before invoking this helper.
pub fn open_path(path: &Path, reveal: bool) -> Result<(), String> {
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("xdg-open");
        let target = if reveal {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        cmd.arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, reveal);
        Err("unsupported platform".to_owned())
    }
}
