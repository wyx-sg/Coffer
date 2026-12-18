//! Controlled OS file handoff (default editor / Finder reveal) isolated in infra.

use std::fs;
use std::path::{Component, Path};
use std::process::{Command, Stdio};

const ALLOWED_TEXT_EXTS: &[&str] = &["md", "toml", "json", "txt", "yaml", "yml"];
const ALLOWED_IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpenKind {
    Text,
    Image,
}

fn classify(path: &Path) -> Option<OpenKind> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())?
        .to_ascii_lowercase();
    if ALLOWED_TEXT_EXTS.contains(&ext.as_str()) {
        Some(OpenKind::Text)
    } else if ALLOWED_IMAGE_EXTS.contains(&ext.as_str()) {
        Some(OpenKind::Image)
    } else {
        None
    }
}

fn is_executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Allow only explicit non-executable document/image files for non-reveal opens.
fn validate_openable(path: &Path) -> Result<OpenKind, String> {
    let Some(kind) = classify(path) else {
        return Err("file type is not allowed for opening".to_owned());
    };
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("only regular non-executable files can be opened".to_owned());
    }
    if is_executable(&meta) {
        return Err("executable files cannot be opened".to_owned());
    }
    Ok(kind)
}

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
            cmd.arg("-R").arg("--").arg(path);
        } else {
            match classify(path) {
                Some(OpenKind::Text) => {
                    cmd.args(["-t", "--"]).arg(path);
                }
                _ => {
                    cmd.arg("--").arg(path);
                }
            }
        }
        spawn_detached(&mut cmd)
    }
    #[cfg(not(target_os = "macos"))]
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

/// Validate a canonical vault path before handing it to the OS opener: reject
/// paths outside the vault, `vault/secrets` / `.git`, and non-files on non-reveal.
pub fn check_vault_target(
    canonical_vault: &Path,
    canonical_path: &Path,
    reveal: bool,
) -> Result<(), (&'static str, String)> {
    let Ok(relative) = canonical_path.strip_prefix(canonical_vault) else {
        return Err(("path_outside_vault", "path is outside the vault".to_owned()));
    };
    let in_sensitive = relative.starts_with("secrets")
        || relative
            .components()
            .any(|comp| matches!(comp, Component::Normal(p) if p == ".git"));
    if in_sensitive {
        return Err((
            "path_forbidden",
            "Files under vault/secrets or vault/.git cannot be opened".to_owned(),
        ));
    }
    if !reveal && !canonical_path.is_file() {
        return Err((
            "invalid_open_target",
            "only regular files can be opened".to_owned(),
        ));
    }
    Ok(())
}

/// Open or reveal a file in the host OS. Callers must validate that the path is
/// inside the vault before invoking this helper.
pub fn open_path(path: &Path, reveal: bool) -> Result<(), String> {
    open_path_with_options(path, reveal, None, None)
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
        validate_openable(path)?;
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

    #[test]
    fn open_target_allowlist_rejects_scripts_bundles_dirs_and_executables() {
        let base = std::env::temp_dir().join(format!(
            "coffer-os-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(base.join("Bundle.app")).unwrap();
        let md = base.join("note.md");
        fs::write(&md, "hello").unwrap();
        let png = base.join("pic.png");
        fs::write(&png, b"\x89PNG").unwrap();
        let command = base.join("evil.command");
        fs::write(&command, "#!/bin/sh\n").unwrap();
        let shell = base.join("evil.sh");
        fs::write(&shell, "#!/bin/sh\n").unwrap();
        assert_eq!(validate_openable(&md), Ok(OpenKind::Text));
        assert_eq!(validate_openable(&png), Ok(OpenKind::Image));
        assert!(validate_openable(&command).is_err());
        assert!(validate_openable(&shell).is_err());
        assert!(validate_openable(&base.join("Bundle.app")).is_err());
        assert!(validate_openable(&base).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&md, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(validate_openable(&md).is_err());
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn vault_target_boundary_rejects_secrets_git_outside_and_dirs() {
        let base = std::env::temp_dir().join(format!(
            "coffer-open-boundary-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let vault = base.join("vault");
        fs::create_dir_all(vault.join("knowledge/sub")).unwrap();
        fs::create_dir_all(vault.join("secrets")).unwrap();
        fs::create_dir_all(vault.join(".git")).unwrap();
        fs::write(vault.join("knowledge/doc.md"), "ok").unwrap();
        fs::write(vault.join("secrets/a.enc"), "x").unwrap();
        fs::write(vault.join(".git/config"), "x").unwrap();
        let cv = vault.canonicalize().unwrap();
        let doc = vault.join("knowledge/doc.md").canonicalize().unwrap();
        assert!(check_vault_target(&cv, &doc, false).is_ok());
        let secret = vault.join("secrets/a.enc").canonicalize().unwrap();
        assert!(check_vault_target(&cv, &secret, true).is_err());
        let git = vault.join(".git/config").canonicalize().unwrap();
        assert!(check_vault_target(&cv, &git, false).is_err());
        let dir = vault.join("knowledge/sub").canonicalize().unwrap();
        assert!(check_vault_target(&cv, &dir, false).is_err());
        assert!(check_vault_target(&cv, &dir, true).is_ok());
        let outside = base.join("outside.md");
        fs::write(&outside, "x").unwrap();
        let canonical_outside = outside.canonicalize().unwrap();
        assert!(check_vault_target(&cv, &canonical_outside, false).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
