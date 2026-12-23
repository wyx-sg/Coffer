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

#[test]
fn extract_sentinel_path_ignores_shell_banner_and_motd_noise() {
    let noisy = "Welcome to zsh!\n\x1b[32mPowerlevel10k\x1b[0m\n\
                 __COFFER_PATH_BEGIN__/opt/homebrew/bin:/usr/bin:/bin__COFFER_PATH_END__\n\
                 bye\n";
    assert_eq!(
        extract_sentinel_path(noisy).as_deref(),
        Some("/opt/homebrew/bin:/usr/bin:/bin")
    );
    assert_eq!(extract_sentinel_path("just banner noise"), None);
    assert_eq!(
        extract_sentinel_path("__COFFER_PATH_BEGIN__   __COFFER_PATH_END__"),
        None
    );
    assert_eq!(
        extract_sentinel_path("__COFFER_PATH_BEGIN__/a\n/b__COFFER_PATH_END__"),
        None
    );
}

#[test]
fn release_program_finds_user_applications_and_refuses_cli_binary() {
    let base = std::env::temp_dir().join(format!("coffer-la-rel-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let user_app = base.join("Applications/Coffer.app/Contents/MacOS/Coffer");
    fs::create_dir_all(user_app.parent().unwrap()).unwrap();
    fs::write(&user_app, b"bin").unwrap();
    if !Path::new(SYSTEM_APP_BINARY).is_file() {
        assert_eq!(
            resolve_release_program(&base, Some(Path::new("/opt/homebrew/bin/coffer"))).unwrap(),
            user_app
        );
        fs::remove_file(&user_app).unwrap();
        assert!(
            resolve_release_program(&base, Some(Path::new("/opt/homebrew/bin/coffer"))).is_err()
        );
        assert!(
            resolve_release_program(
                &base,
                Some(Path::new("/tmp/Coffer.app/Contents/MacOS/coffer"))
            )
            .is_err()
        );
        assert_eq!(
            resolve_release_program(
                &base,
                Some(Path::new("/tmp/Coffer.app/Contents/MacOS/Coffer"))
            )
            .unwrap(),
            PathBuf::from("/tmp/Coffer.app/Contents/MacOS/Coffer")
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn select_posix_login_shell_falls_back_for_non_posix_shells() {
    assert_eq!(select_posix_login_shell(None), "/bin/zsh");
    assert_eq!(select_posix_login_shell(Some("/bin/zsh")), "/bin/zsh");
    assert_eq!(select_posix_login_shell(Some("/bin/bash")), "/bin/bash");
    assert_eq!(
        select_posix_login_shell(Some("/opt/homebrew/bin/nu")),
        "/bin/zsh"
    );
    assert_eq!(
        select_posix_login_shell(Some("/opt/homebrew/bin/fish")),
        "/bin/zsh"
    );
}
