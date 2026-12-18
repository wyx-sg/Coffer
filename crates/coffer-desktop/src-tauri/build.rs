use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn target_dir_for(profile: &str, workspace_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(target_dir) = env::var("CARGO_TARGET_DIR") {
        dirs.push(PathBuf::from(target_dir).join(profile));
    }
    dirs.push(workspace_root.join("target").join(profile));
    dirs
}

fn source_is_placeholder(path: &Path) -> bool {
    fs::read(path)
        .map(|bytes| bytes.starts_with(b"#!/bin/sh\nexit 1"))
        .unwrap_or(false)
}

fn stage_sidecar(name: &str) {
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let manifest = PathBuf::from(manifest_dir);
    let Ok(target) = env::var("TARGET") else {
        return;
    };
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_owned());
    let release = profile == "release";
    let Ok(workspace_root) = manifest.join("../../..").canonicalize() else {
        return;
    };
    let mut candidates = target_dir_for(&profile, &workspace_root);
    if !release {
        candidates.push(workspace_root.join("target/debug"));
        candidates.push(workspace_root.join("target/release"));
    }
    let source = candidates
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|path| path.is_file() && !source_is_placeholder(path));
    let out_dir = manifest.join("binaries");
    if fs::create_dir_all(&out_dir).is_err() {
        return;
    }
    let destination = out_dir.join(format!("{name}-{target}"));
    println!("cargo:rerun-if-changed=binaries");
    if let Some(source) = source {
        if fs::copy(&source, &destination).is_ok() {
            set_executable(&destination);
            println!("cargo:rerun-if-changed={}", source.display());
        }
        return;
    }
    if release {
        eprintln!(
            "error: release packaging requires a built `{name}` binary in target/{profile}; \
             build it with `cargo build --release` before bundling Coffer.app"
        );
        std::process::exit(1);
    }
    if destination.exists() {
        return;
    }
    println!(
        "cargo:warning={name} sidecar not built; staging placeholder; run `cargo build -p {pkg}` before bundling",
        pkg = if name == "coffer-proxy" {
            "coffer-proxy"
        } else {
            "coffer-cli"
        }
    );
    let placeholder = b"#!/bin/sh\nexit 1\n";
    if fs::write(&destination, placeholder).is_ok() {
        set_executable(&destination);
    }
}

fn render_entitlements() {
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let manifest = PathBuf::from(manifest_dir);
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_owned());
    let entitlements_dir = manifest.join("..").join("entitlements");
    let template_path = entitlements_dir.join("coffer.entitlements.in");
    let rendered_path = entitlements_dir.join("coffer.entitlements");
    println!("cargo:rerun-if-changed={}", template_path.display());
    println!("cargo:rerun-if-env-changed=APPLE_TEAM_ID");
    println!("cargo:rerun-if-env-changed=COFFER_TEAM_ID");
    let team = env::var("APPLE_TEAM_ID")
        .or_else(|_| env::var("COFFER_TEAM_ID"))
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned());
    let Some(team) = team else {
        if profile == "release" {
            eprintln!(
                "error: release packaging requires APPLE_TEAM_ID (or COFFER_TEAM_ID) to render keychain entitlements"
            );
            std::process::exit(1);
        }
        return;
    };
    let Ok(template) = fs::read_to_string(&template_path) else {
        return;
    };
    let rendered = template.replace("@TEAM_ID@", &team);
    if rendered.contains("@TEAM_ID@") {
        eprintln!("error: entitlements template still contains @TEAM_ID@ after rendering");
        std::process::exit(1);
    }
    if fs::create_dir_all(&entitlements_dir).is_ok() && fs::write(&rendered_path, rendered).is_ok()
    {
        println!("cargo:rerun-if-changed={}", rendered_path.display());
    }
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn main() {
    stage_sidecar("coffer-proxy");
    stage_sidecar("coffer");
    render_entitlements();
    tauri_build::build();
}
