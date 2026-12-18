use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn stage_sidecar() {
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let manifest = PathBuf::from(manifest_dir);
    let Ok(target) = env::var("TARGET") else {
        return;
    };
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_owned());
    let Ok(workspace_root) = manifest.join("../../..").canonicalize() else {
        return;
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(target_dir) = env::var("CARGO_TARGET_DIR") {
        candidates.push(
            PathBuf::from(target_dir)
                .join(&profile)
                .join("coffer-proxy"),
        );
    }
    candidates.push(
        workspace_root
            .join("target")
            .join(&profile)
            .join("coffer-proxy"),
    );
    candidates.push(workspace_root.join("target/debug/coffer-proxy"));
    candidates.push(workspace_root.join("target/release/coffer-proxy"));
    let source = candidates.into_iter().find(|path| path.is_file());
    let out_dir = manifest.join("binaries");
    if fs::create_dir_all(&out_dir).is_err() {
        return;
    }
    let destination = out_dir.join(format!("coffer-proxy-{target}"));
    println!("cargo:rerun-if-changed=binaries");
    if let Some(source) = source {
        if fs::copy(&source, &destination).is_ok() {
            set_executable(&destination);
            println!("cargo:rerun-if-changed={}", source.display());
        }
        return;
    }
    if destination.exists() {
        return;
    }
    println!(
        "cargo:warning=coffer-proxy sidecar not built; staging placeholder; run `cargo build -p coffer-proxy` before bundling"
    );
    let placeholder = b"#!/bin/sh\nexit 1\n";
    if fs::write(&destination, placeholder).is_ok() {
        set_executable(&destination);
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
    stage_sidecar();
    tauri_build::build();
}
