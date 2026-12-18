//! Controlled OS file handoff (default editor / Finder reveal) isolated in infra.

use std::path::Path;
use std::process::{Command, Stdio};

fn spawn_detached(cmd: &mut Command) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn open_default(path: &Path, reveal: bool, line: Option<u32>) -> Result<(), String> {
    let _ = line;
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg(path);
        spawn_detached(&mut cmd)
    }
    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("xdg-open");
        let target = if reveal {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        cmd.arg(target);
        spawn_detached(&mut cmd)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (path, reveal);
        Err("unsupported platform".to_owned())
    }
}

fn editor_target(path: &Path, line: Option<u32>) -> String {
    let base = path.display().to_string();
    match line {
        Some(number) if number > 0 => format!("{base}:{number}"),
        _ => base,
    }
}

fn try_editor(path: &Path, editor: &str, line: Option<u32>) -> Option<Result<(), String>> {
    let lower = editor.trim().to_ascii_lowercase();
    if lower.is_empty()
        || lower == "system"
        || lower == "system default"
        || lower == "default"
        || lower == "preferred"
    {
        return None;
    }
    let target = editor_target(path, line);
    let (program, args): (&str, Vec<String>) = if lower.contains("code") || lower == "vscode" {
        ("code", vec!["-g".to_owned(), target])
    } else if lower.contains("cursor") {
        ("cursor", vec!["-g".to_owned(), target])
    } else if lower == "zed" {
        ("zed", vec![target])
    } else if lower.contains("sublime") || lower == "subl" {
        ("subl", vec!["-a".to_owned(), target])
    } else {
        return None;
    };
    let mut cmd = Command::new(program);
    cmd.args(args);
    Some(spawn_detached(&mut cmd))
}

/// Open or reveal a file in the host OS. Callers must validate that the path is
/// inside the vault before invoking this helper.
pub fn open_path(path: &Path, reveal: bool) -> Result<(), String> {
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    open_default(path, reveal, None)
}

/// Open a vault file with an optional external editor and line number.
/// Unknown or unavailable editors fall back to the system default opener.
pub fn open_path_with_options(
    path: &Path,
    reveal: bool,
    editor: Option<&str>,
    line: Option<u32>,
) -> Result<(), String> {
    if !path.exists() {
        return Err("path does not exist".to_owned());
    }
    if !reveal {
        if let Some(editor) = editor {
            if let Some(Ok(())) = try_editor(path, editor, line) {
                return Ok(());
            }
        }
    }
    open_default(path, reveal, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_target_appends_line_when_present() {
        let path = Path::new("/tmp/example.md");
        assert_eq!(editor_target(path, Some(12)), "/tmp/example.md:12");
        assert_eq!(editor_target(path, None), "/tmp/example.md");
        assert!(try_editor(path, "system", Some(1)).is_none());
    }
}
