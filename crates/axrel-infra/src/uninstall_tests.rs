use super::*;

#[test]
fn dry_run_has_no_side_effects_and_preserves_vault_by_default() {
    let base = std::env::temp_dir().join(format!("axrel-uninst-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let paths = AxrelPaths::new(home.join(".axrel-v2"));
    paths.ensure_layout().unwrap();
    fs::write(paths.vault_dir().join("keep.md"), "vault\n").unwrap();
    fs::write(paths.local_dir().join("master.key"), "key").unwrap();
    let opts = UninstallOptions {
        dry_run: true,
        purge_vault: false,
    };
    let report = execute(&paths, &home, &opts).unwrap();
    assert!(!report.actions.is_empty());
    assert!(!report.preserved.is_empty());
    assert!(paths.vault_dir().join("keep.md").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn path_cleanup_only_removes_its_own_marker_pair() {
    let base = std::env::temp_dir().join(format!("axrel-path-clean-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let profile = base.join(".zshrc");
    fs::write(
        &profile,
        "export KEEP_ME=1\n\
         export PATH=\"$HOME/.axrel-v2/bin:$PATH\" # Added by Axrel installer\n\
         export PATH=\"$HOME/.axrel/bin:$PATH\"\n",
    )
    .unwrap();
    assert!(remove_shell_path_lines(&profile));
    let text = fs::read_to_string(&profile).unwrap();
    assert!(text.contains("KEEP_ME=1"));
    assert!(text.contains(".axrel/bin"), "{text}");
    assert!(!text.contains(".axrel-v2/bin"), "{text}");
    assert!(!text.contains(PATH_MARKER), "{text}");
    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn request_daemon_shutdown_rejects_http_403_from_admin_sock() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    let base = std::env::temp_dir().join(format!("axrel-uninst-403-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = AxrelPaths::new(base.clone());
    paths.ensure_layout().unwrap();
    let listener = UnixListener::bind(paths.admin_sock()).unwrap();
    let srv = std::thread::spawn(move || {
        if let Ok((mut conn, _)) = listener.accept() {
            let mut req = [0u8; 256];
            let _ = conn.read(&mut req);
            let _ = conn.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let err = request_daemon_shutdown(&paths).unwrap_err();
    assert!(
        err.contains("403") || err.contains("refused shutdown"),
        "{err}"
    );
    let _ = srv.join();
    let _ = fs::remove_dir_all(&base);
}
